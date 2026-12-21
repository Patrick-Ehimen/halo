//! Cloud: signing in to Halo's Supabase project with an emailed code, and
//! keeping that session fresh. Sync builds on this. The app never waits on
//! the network: everything here is called from async commands or background
//! tasks, and Halo works fully offline without it.

pub mod google;
mod keychain;
pub mod sync;

use std::sync::Mutex;
use std::time::Duration;

use halo_cloud::auth::{self, AuthError, Session};
use serde::Serialize;
use serde_json::json;
use specta::Type;
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use crate::error::{Error, Result};
use crate::timer::now_ms;

/// Halo's Supabase project, baked in at build time from `.env.cloud`.
struct Project {
    url: &'static str,
    anon_key: &'static str,
}

fn project() -> Option<Project> {
    let url = option_env!("HALO_SUPABASE_URL")?.trim_end_matches('/');
    let anon_key = option_env!("HALO_SUPABASE_ANON_KEY")?;
    (!url.is_empty() && !anon_key.is_empty()).then_some(Project { url, anon_key })
}

/// What the sign-in and sync UI shows.
#[derive(Debug, Clone, Serialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct CloudStatus {
    /// This build has a Supabase project to sync with.
    pub available: bool,
    pub signed_in: bool,
    pub email: Option<String>,
    pub syncing: bool,
    /// "Synced at 17:20", "Synced Mon 17:20"; None before the first sync.
    pub last_synced: Option<String>,
    /// Why the last sync didn't finish, in words for the user.
    pub error: Option<String>,
}

/// How the last sync went.
#[derive(Debug, Clone, Default)]
struct Progress {
    syncing: bool,
    /// Unix ms.
    last_synced_at: Option<i64>,
    error: Option<String>,
}

pub struct Cloud {
    http: reqwest::Client,
    session: Mutex<Option<Session>>,
    progress: Mutex<Progress>,
    /// Wakes the sync loop early.
    kick: tokio::sync::Notify,
}

impl Cloud {
    pub fn new() -> Self {
        Cloud {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .user_agent(concat!("Halo/", env!("CARGO_PKG_VERSION")))
                .build()
                .unwrap_or_default(),
            session: Mutex::new(None),
            progress: Mutex::new(Progress::default()),
            kick: tokio::sync::Notify::new(),
        }
    }

    fn progress(&self) -> Progress {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }

    fn set_progress(&self, change: impl FnOnce(&mut Progress)) {
        if let Ok(mut p) = self.progress.lock() {
            change(&mut p);
        }
    }

    fn current(&self) -> Option<Session> {
        self.session.lock().ok().and_then(|s| s.clone())
    }

    fn put(&self, session: Option<Session>) {
        if let Ok(mut s) = self.session.lock() {
            *s = session;
        }
    }
}

fn now_secs() -> i64 {
    i64::try_from(now_ms() / 1000).unwrap_or(i64::MAX)
}

pub fn status(app: &AppHandle) -> CloudStatus {
    let cloud = app.state::<Cloud>();
    let session = cloud.current();
    let progress = cloud.progress();
    CloudStatus {
        available: project().is_some(),
        signed_in: session.is_some(),
        email: session.map(|s| s.email),
        syncing: progress.syncing,
        last_synced: progress.last_synced_at.and_then(synced_label),
        error: progress.error,
    }
}

/// "Synced at 17:20" today, "Synced Mon 17:20" before.
fn synced_label(ms: i64) -> Option<String> {
    use chrono::{Local, TimeZone};
    let at = Local.timestamp_millis_opt(ms).single()?;
    Some(if at.date_naive() == Local::now().date_naive() {
        format!("Synced at {}", at.format("%H:%M"))
    } else {
        format!("Synced {}", at.format("%a %H:%M"))
    })
}

fn changed(app: &AppHandle) {
    if let Err(e) = status(app).emit(app) {
        eprintln!("cloud: {e}");
    }
}

/// Reads the saved session from the Keychain, off the main thread.
pub fn restore(app: AppHandle) {
    tauri::async_runtime::spawn_blocking(move || {
        if project().is_none() {
            return;
        }
        if let Some(session) = keychain::load(keychain::SUPABASE) {
            app.state::<Cloud>().put(Some(session));
            changed(&app);
            sync::kick(&app);
        }
    });
}

fn need_project() -> Result<Project> {
    project().ok_or(Error::Invalid("Sync isn't set up in this build of Halo"))
}

/// Sends a request to Supabase Auth and returns the body of a success.
async fn call(
    http: &reqwest::Client,
    p: &Project,
    path: &str,
    bearer: Option<&str>,
    body: serde_json::Value,
) -> std::result::Result<String, AuthError> {
    let mut req = http
        .post(format!("{}/auth/v1/{path}", p.url))
        .header("apikey", p.anon_key)
        .json(&body);
    if let Some(token) = bearer {
        req = req.bearer_auth(token);
    }
    let res = req.send().await.map_err(|_| AuthError::Unavailable)?;
    let status = res.status().as_u16();
    let text = res.text().await.map_err(|_| AuthError::Unavailable)?;
    if (200..300).contains(&status) {
        Ok(text)
    } else {
        Err(auth::auth_error(status, &text))
    }
}

fn user_error(e: AuthError) -> Error {
    Error::Invalid(e.message())
}

/// Emails a sign-in code. New emails get an account.
pub async fn send_code(app: &AppHandle, email: &str) -> Result<()> {
    let p = need_project()?;
    let email = auth::valid_email(email).ok_or(Error::Invalid("Check the email address"))?;
    let http = app.state::<Cloud>().http.clone();
    call(
        &http,
        &p,
        "otp",
        None,
        json!({ "email": email, "create_user": true }),
    )
    .await
    .map(|_| ())
    .map_err(user_error)
}

/// Signs in with the emailed code and keeps the session in the Keychain.
pub async fn verify(app: &AppHandle, email: &str, code: &str) -> Result<CloudStatus> {
    let p = need_project()?;
    let email = auth::valid_email(email).ok_or(Error::Invalid("Check the email address"))?;
    let code =
        auth::valid_code(code).ok_or(Error::Invalid("Type the 6-digit code from the email"))?;
    let http = app.state::<Cloud>().http.clone();
    let body = call(
        &http,
        &p,
        "verify",
        None,
        json!({ "type": "email", "email": email, "token": code }),
    )
    .await
    .map_err(user_error)?;
    let session = auth::session_from_reply(&body, now_secs()).ok_or(Error::Invalid(
        "Sync sent back something unexpected. Try again.",
    ))?;
    keychain::save(keychain::SUPABASE, &session)?;
    app.state::<Cloud>().put(Some(session));
    changed(app);
    sync::kick(app);
    Ok(status(app))
}

/// A session that's good to use now, refreshed first when it's about to run
/// out. None when signed out. Signs out if the refresh token stopped working.
pub async fn fresh_session(app: &AppHandle) -> Result<Option<Session>> {
    let cloud = app.state::<Cloud>();
    let Some(session) = cloud.current() else {
        return Ok(None);
    };
    if !session.needs_refresh(now_secs()) {
        return Ok(Some(session));
    }
    let p = need_project()?;
    let http = cloud.http.clone();
    match call(
        &http,
        &p,
        "token?grant_type=refresh_token",
        None,
        json!({ "refresh_token": session.refresh_token }),
    )
    .await
    {
        Ok(body) => {
            let next = auth::session_from_reply(&body, now_secs()).ok_or(Error::Invalid(
                "Sync sent back something unexpected. Try again.",
            ))?;
            keychain::save(keychain::SUPABASE, &next)?;
            app.state::<Cloud>().put(Some(next.clone()));
            Ok(Some(next))
        }
        Err(AuthError::SignedOut) => {
            forget(app)?;
            Err(user_error(AuthError::SignedOut))
        }
        Err(e) => Err(user_error(e)),
    }
}

fn forget(app: &AppHandle) -> Result<()> {
    keychain::clear(keychain::SUPABASE)?;
    let cloud = app.state::<Cloud>();
    cloud.put(None);
    cloud.set_progress(|p| *p = Progress::default());
    changed(app);
    Ok(())
}

/// Signs out here. Local data stays; it just stops syncing. Telling Supabase
/// is best effort, so signing out works offline too.
pub async fn sign_out(app: &AppHandle) -> Result<CloudStatus> {
    if let (Some(p), Some(session)) = (project(), app.state::<Cloud>().current()) {
        let http = app.state::<Cloud>().http.clone();
        let _ = call(&http, &p, "logout", Some(&session.access_token), json!({})).await;
    }
    forget(app)?;
    Ok(status(app))
}
