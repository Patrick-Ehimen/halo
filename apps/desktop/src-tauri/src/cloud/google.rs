//! Google Calendar, read-only: connect in the browser (OAuth with a loopback
//! redirect and PKCE), then import the next week of events as time blocks
//! every few minutes. The token lives in the Keychain. Disconnecting removes
//! every imported event.

use std::io::Read;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{Days, Local};
use halo_cloud::encode::{base64url, percent_encode};
use halo_cloud::google::{self, CallbackError, Event, Token};
use halo_store::time_blocks::{self, EventBlock};
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Manager};
use tauri_specta::Event as _;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::keychain;
use crate::error::{Error, Result};
use crate::state::AppState;
use crate::timer::now_ms;

/// How often events are imported while connected.
const EVERY: Duration = Duration::from_secs(5 * 60);
/// How long to wait for the browser to come back.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

struct Client {
    id: &'static str,
    secret: &'static str,
}

fn client() -> Option<Client> {
    let id = option_env!("HALO_GOOGLE_CLIENT_ID")?;
    let secret = option_env!("HALO_GOOGLE_CLIENT_SECRET")?;
    (!id.is_empty() && !secret.is_empty()).then_some(Client { id, secret })
}

/// What the Google Calendar controls show.
#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct CalendarStatus {
    /// This build has a Google client to connect with.
    pub available: bool,
    pub connected: bool,
    /// Waiting for the browser sign-in.
    pub connecting: bool,
    pub importing: bool,
    pub email: Option<String>,
    /// "Updated at 17:20".
    pub last_import: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct Progress {
    connecting: bool,
    importing: bool,
    last_import_at: Option<i64>,
    error: Option<String>,
}

pub struct Calendar {
    http: reqwest::Client,
    token: Mutex<Option<Token>>,
    progress: Mutex<Progress>,
    kick: tokio::sync::Notify,
}

impl Calendar {
    pub fn new() -> Self {
        Calendar {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .user_agent(concat!("Halo/", env!("CARGO_PKG_VERSION")))
                .build()
                .unwrap_or_default(),
            token: Mutex::new(None),
            progress: Mutex::new(Progress::default()),
            kick: tokio::sync::Notify::new(),
        }
    }

    fn token(&self) -> Option<Token> {
        self.token.lock().ok().and_then(|t| t.clone())
    }

    fn put(&self, token: Option<Token>) {
        if let Ok(mut t) = self.token.lock() {
            *t = token;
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
}

fn now_secs() -> i64 {
    i64::try_from(now_ms() / 1000).unwrap_or(i64::MAX)
}

fn now() -> i64 {
    i64::try_from(now_ms()).unwrap_or(i64::MAX)
}

pub fn status(app: &AppHandle) -> CalendarStatus {
    let cal = app.state::<Calendar>();
    let token = cal.token();
    let p = cal.progress();
    CalendarStatus {
        available: client().is_some(),
        connected: token.is_some(),
        connecting: p.connecting,
        importing: p.importing,
        email: token.and_then(|t| t.email),
        last_import: p.last_import_at.and_then(|ms| {
            use chrono::TimeZone;
            Local
                .timestamp_millis_opt(ms)
                .single()
                .map(|t| format!("Updated at {}", t.format("%H:%M")))
        }),
        error: p.error,
    }
}

fn changed(app: &AppHandle) {
    if let Err(e) = status(app).emit(app) {
        eprintln!("calendar: {e}");
    }
}

/// Reads a saved connection from the Keychain and starts importing.
pub fn restore(app: AppHandle) {
    tauri::async_runtime::spawn_blocking(move || {
        if client().is_none() {
            return;
        }
        if let Some(token) = keychain::load::<Token>(keychain::GOOGLE) {
            app.state::<Calendar>().put(Some(token));
            changed(&app);
            refresh(&app);
        }
    });
}

/// Starts the import loop. It sleeps while disconnected.
pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let cal = app.state::<Calendar>();
            tokio::select! {
                () = cal.kick.notified() => {}
                () = tokio::time::sleep(EVERY) => {}
            }
            if cal.token().is_some() {
                run_import(&app).await;
            }
        }
    });
}

/// Imports now instead of waiting.
pub fn refresh(app: &AppHandle) {
    app.state::<Calendar>().kick.notify_one();
}

/// Random bytes from the system, for the PKCE verifier and state.
fn random(len: usize) -> Result<Vec<u8>> {
    let mut bytes = vec![0u8; len];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Connects Google Calendar: opens the browser, waits for Google to send it
/// back to Halo, and keeps the token. Then imports straight away.
pub async fn connect(app: &AppHandle) -> Result<CalendarStatus> {
    let c = client().ok_or(Error::Invalid(
        "Google Calendar isn't set up in this build of Halo",
    ))?;
    let cal = app.state::<Calendar>();
    if cal.progress().connecting {
        return Err(Error::Invalid(
            "Finish signing in to Google in your browser",
        ));
    }
    cal.set_progress(|p| {
        p.connecting = true;
        p.error = None;
    });
    changed(app);
    let outcome = sign_in(app, &c).await;
    cal.set_progress(|p| {
        p.connecting = false;
        if let Err(e) = &outcome {
            p.error = Some(e.to_string());
        }
    });
    changed(app);
    let token = outcome?;
    keychain::save(keychain::GOOGLE, &token)?;
    cal.put(Some(token));
    changed(app);
    refresh(app);
    Ok(status(app))
}

async fn sign_in(app: &AppHandle, c: &Client) -> Result<Token> {
    let verifier = base64url(&random(32)?);
    let state = base64url(&random(16)?);
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let redirect = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
    let url = google::auth_url(c.id, &redirect, &verifier, &state);
    std::process::Command::new("/usr/bin/open")
        .arg(&url)
        .spawn()?;

    let code = tokio::time::timeout(SIGN_IN_TIMEOUT, wait_for_code(&listener, &state))
        .await
        .map_err(|_| Error::Invalid("Google sign-in timed out. Try connecting again."))??;

    let http = app.state::<Calendar>().http.clone();
    let res = http
        .post(google::TOKEN_URL)
        .form(&[
            ("code", code.as_str()),
            ("client_id", c.id),
            ("client_secret", c.secret),
            ("redirect_uri", redirect.as_str()),
            ("grant_type", "authorization_code"),
            ("code_verifier", verifier.as_str()),
        ])
        .send()
        .await
        .map_err(|_| unreachable())?;
    let ok = res.status().is_success();
    let body = res.text().await.map_err(|_| unreachable())?;
    if !ok {
        eprintln!("calendar token: {body}");
        return Err(Error::Invalid(
            "Google didn't accept the sign-in. Try connecting again.",
        ));
    }
    google::token_from_reply(&body, now_secs(), None).ok_or(Error::Invalid(
        "Google sent back something unexpected. Try connecting again.",
    ))
}

/// Waits for the browser's redirect and answers it with a short page.
/// Other requests (a favicon) get a 404 and the wait goes on.
async fn wait_for_code(listener: &TcpListener, state: &str) -> Result<String> {
    loop {
        let (mut stream, _) = listener.accept().await?;
        let mut buf = vec![0u8; 8192];
        let n = stream.read(&mut buf).await.unwrap_or(0);
        let request = String::from_utf8_lossy(&buf[..n]);
        let line = request.lines().next().unwrap_or_default();
        let result = google::code_from_redirect(line, state);
        let (status, title, note) = match &result {
            Ok(_) => (
                "200 OK",
                "Google Calendar is connected",
                "You can close this tab and go back to Halo.",
            ),
            Err(CallbackError::NoCode) => ("404 Not Found", "Not found", ""),
            Err(e) => (
                "400 Bad Request",
                "Google Calendar isn't connected",
                e.message(),
            ),
        };
        let page = format!(
            "<!doctype html><meta charset=utf-8><title>Halo</title>\
             <body style=\"font:15px -apple-system,system-ui;background:#0B0C10;color:#F2F2F5;\
             display:grid;place-items:center;height:100vh;margin:0;text-align:center\">\
             <div><h1 style=\"font-weight:600;font-size:20px\">{title}</h1>\
             <p style=\"color:#A9ACBA\">{note}</p></div>"
        );
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let _ = stream.write_all(reply.as_bytes()).await;
        let _ = stream.shutdown().await;
        match result {
            Ok(code) => return Ok(code),
            Err(CallbackError::NoCode) => continue,
            Err(e) => return Err(Error::Invalid(e.message())),
        }
    }
}

fn unreachable() -> Error {
    Error::Invalid("Couldn't reach Google. It will try again shortly.")
}

/// One import, with its outcome shown in the status.
async fn run_import(app: &AppHandle) {
    let cal = app.state::<Calendar>();
    cal.set_progress(|p| p.importing = true);
    changed(app);
    let outcome = import(app).await;
    cal.set_progress(|p| {
        p.importing = false;
        match &outcome {
            Ok(()) => {
                p.last_import_at = Some(now());
                p.error = None;
            }
            Err(e) => p.error = Some(e.to_string()),
        }
    });
    changed(app);
}

/// A token good to use now, refreshed first when it's about to run out.
/// When Google says the connection was revoked, it's forgotten here.
async fn fresh_token(app: &AppHandle) -> Result<Option<Token>> {
    let Some(c) = client() else { return Ok(None) };
    let cal = app.state::<Calendar>();
    let Some(token) = cal.token() else {
        return Ok(None);
    };
    if !token.needs_refresh(now_secs()) {
        return Ok(Some(token));
    }
    let res = cal
        .http
        .post(google::TOKEN_URL)
        .form(&[
            ("client_id", c.id),
            ("client_secret", c.secret),
            ("refresh_token", token.refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await
        .map_err(|_| unreachable())?;
    let status = res.status().as_u16();
    let body = res.text().await.map_err(|_| unreachable())?;
    if google::token_revoked(status, &body) {
        keychain::clear(keychain::GOOGLE)?;
        cal.put(None);
        return Err(Error::Invalid(
            "Google Calendar was disconnected. Connect it again to keep your events up to date.",
        ));
    }
    let next = google::token_from_reply(&body, now_secs(), Some(&token)).ok_or_else(unreachable)?;
    keychain::save(keychain::GOOGLE, &next)?;
    cal.put(Some(next.clone()));
    Ok(Some(next))
}

async fn get(
    http: &reqwest::Client,
    token: &str,
    url: &str,
    query: &[(&str, String)],
) -> Result<String> {
    let res = http
        .get(url)
        .query(query)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| unreachable())?;
    let status = res.status();
    let body = res.text().await.map_err(|_| unreachable())?;
    if status.is_success() {
        Ok(body)
    } else {
        eprintln!("calendar {url}: {status} {body}");
        Err(match status.as_u16() {
            401 | 403 => Error::Invalid(
                "Google refused access to your calendar. Disconnect and connect it again.",
            ),
            _ => unreachable(),
        })
    }
}

/// Imports the next week of events from every shown calendar. Only when all
/// of them came back does it touch the timeline, so a failed request never
/// deletes events.
async fn import(app: &AppHandle) -> Result<()> {
    let Some(token) = fresh_token(app).await? else {
        return Ok(());
    };
    let http = app.state::<Calendar>().http.clone();
    let list = get(
        &http,
        &token.access_token,
        &format!("{}/users/me/calendarList", google::API),
        &[("minAccessRole", "reader".to_owned())],
    )
    .await?;
    let (calendars, email) = google::calendars_from_reply(&list).ok_or_else(unreachable)?;
    if email.is_some() && email != token.email {
        let with_email = Token {
            email: email.clone(),
            ..token.clone()
        };
        keychain::save(keychain::GOOGLE, &with_email)?;
        app.state::<Calendar>().put(Some(with_email));
    }

    let today = Local::now().date_naive();
    let (from, _) = halo_plan::day_bounds(&Local, today);
    let last = today
        .checked_add_days(Days::new(u64::try_from(google::DAYS).unwrap_or(7)))
        .unwrap_or(today);
    let (to, _) = halo_plan::day_bounds(&Local, last);

    let mut events: Vec<Event> = Vec::new();
    for calendar in &calendars {
        let mut page: Option<String> = None;
        loop {
            let mut query = vec![
                ("timeMin", google::rfc3339(from)),
                ("timeMax", google::rfc3339(to)),
                ("singleEvents", "true".to_owned()),
                ("orderBy", "startTime".to_owned()),
                ("maxResults", "250".to_owned()),
            ];
            if let Some(p) = &page {
                query.push(("pageToken", p.clone()));
            }
            let body = get(
                &http,
                &token.access_token,
                &format!(
                    "{}/calendars/{}/events",
                    google::API,
                    percent_encode(calendar)
                ),
                &query,
            )
            .await?;
            let (found, next) =
                google::events_from_reply(&body, calendar).ok_or_else(unreachable)?;
            events.extend(found);
            match next {
                Some(n) => page = Some(n),
                None => break,
            }
        }
    }

    let blocks: Vec<EventBlock<'_>> = events
        .iter()
        .map(|e| EventBlock {
            id: &e.block_id,
            title: &e.title,
            starts_at: e.starts_at,
            ends_at: e.ends_at,
        })
        .collect();
    let changed_any = {
        let state = app.state::<AppState>();
        let conn = state.db()?;
        time_blocks::replace_events(&conn, from, to, &blocks, now())?
    };
    if changed_any {
        crate::plan::changed(app);
        super::sync::kick(app);
    }
    Ok(())
}

/// Disconnects: tells Google (best effort), forgets the token, and removes
/// every imported event from the timeline, on every Mac once it syncs.
pub async fn disconnect(app: &AppHandle) -> Result<CalendarStatus> {
    let cal = app.state::<Calendar>();
    if let Some(token) = cal.token() {
        let _ = cal
            .http
            .post(google::REVOKE_URL)
            .form(&[("token", token.refresh_token.as_str())])
            .send()
            .await;
    }
    keychain::clear(keychain::GOOGLE)?;
    cal.put(None);
    cal.set_progress(|p| *p = Progress::default());
    {
        let state = app.state::<AppState>();
        let conn = state.db()?;
        time_blocks::delete_events(&conn, now())?;
    }
    crate::plan::changed(app);
    super::sync::kick(app);
    changed(app);
    Ok(status(app))
}
