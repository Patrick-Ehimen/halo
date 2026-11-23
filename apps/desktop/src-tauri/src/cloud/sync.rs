//! Background sync with Supabase, while signed in: pull what changed
//! elsewhere, then push what changed here. Runs every half minute and right
//! after signing in. Never blocks the app: the database is only held for
//! short local steps, never across a network call.

use std::time::Duration;

use halo_store::sync::{self, Row, TABLES, Table};
use serde_json::Value;
use tauri::{AppHandle, Manager};

use super::{Cloud, Project, fresh_session, project};
use crate::error::{Error, Result};
use crate::state::AppState;
use crate::timer::now_ms;

const EVERY: Duration = Duration::from_secs(30);
/// Rows per request, both ways.
const PAGE: usize = 500;

fn now() -> i64 {
    i64::try_from(now_ms()).unwrap_or(i64::MAX)
}

/// Starts the loop. It sleeps while signed out.
pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let cloud = app.state::<Cloud>();
            tokio::select! {
                () = cloud.kick.notified() => {}
                () = tokio::time::sleep(EVERY) => {}
            }
            if cloud.current().is_some() {
                run(&app).await;
            }
        }
    });
}

/// Asks for a sync now (after signing in, or from "Sync now").
pub fn kick(app: &AppHandle) {
    app.state::<Cloud>().kick.notify_one();
}

/// One sync, with its outcome shown in the status.
async fn run(app: &AppHandle) {
    let cloud = app.state::<Cloud>();
    cloud.set_progress(|p| p.syncing = true);
    super::changed(app);
    let outcome = once(app).await;
    cloud.set_progress(|p| {
        p.syncing = false;
        match &outcome {
            Ok(()) => {
                p.last_synced_at = Some(now());
                p.error = None;
            }
            Err(e) => p.error = Some(e.to_string()),
        }
    });
    super::changed(app);
}

async fn once(app: &AppHandle) -> Result<()> {
    let Some(p) = project() else { return Ok(()) };
    let Some(session) = fresh_session(app).await? else {
        return Ok(());
    };
    let http = app.state::<Cloud>().http.clone();
    {
        let state = app.state::<AppState>();
        let conn = state.db()?;
        sync::begin_for_user(&conn, &session.user_id, now())?;
    }

    // Pull everything new first, then apply it in one go.
    let mut pulled: Vec<(&'static Table, Vec<Row>)> = Vec::new();
    let mut cursors: Vec<(&'static Table, (i64, String))> = Vec::new();
    for table in TABLES {
        let mut after = {
            let state = app.state::<AppState>();
            let conn = state.db()?;
            sync::cursor(&conn, table)?
        };
        let mut rows = Vec::new();
        loop {
            let page = pull_page(&http, &p, &session.access_token, table, after.as_ref()).await?;
            let full = page.len() == PAGE;
            if let Some(last) = page.last() {
                after = cursor_of(table, last);
            }
            rows.extend(page);
            if !full {
                break;
            }
        }
        if let Some(c) = after {
            cursors.push((table, c));
        }
        if !rows.is_empty() {
            pulled.push((table, rows));
        }
    }
    let changed = {
        let state = app.state::<AppState>();
        let mut conn = state.db()?;
        let stamp = now();
        let changed = sync::apply_pulled(&mut conn, &pulled, stamp)?;
        for (table, (at, key)) in &cursors {
            sync::set_cursor(&conn, table, (*at, key), stamp)?;
        }
        changed
    };
    announce(app, &changed);

    // Then push what changed here.
    {
        let state = app.state::<AppState>();
        let conn = state.db()?;
        sync::repair_references(&conn)?;
    }
    for table in TABLES {
        loop {
            let rows = {
                let state = app.state::<AppState>();
                let conn = state.db()?;
                sync::pending(&conn, table, PAGE)?
            };
            if rows.is_empty() {
                break;
            }
            push(&http, &p, &session.access_token, table, &rows).await?;
            {
                let state = app.state::<AppState>();
                let conn = state.db()?;
                sync::mark_synced(&conn, table, &rows, now())?;
            }
            if rows.len() < PAGE {
                break;
            }
        }
    }
    Ok(())
}

/// Tells windows about pulled changes so they redraw.
fn announce(app: &AppHandle, changed: &[&str]) {
    let any = |names: &[&str]| changed.iter().any(|c| names.contains(c));
    if any(&[
        "goals",
        "milestones",
        "projects",
        "tasks",
        "time_blocks",
        "sessions",
    ]) {
        crate::plan::changed(app);
    }
    if any(&["checklist_items", "checklist_runs", "head_checks"]) {
        crate::trading::changed(app);
    }
}

fn cursor_of(table: &Table, row: &Row) -> Option<(i64, String)> {
    let at = row.get("updated_at")?.as_i64()?;
    let key = row.get(table.key)?.as_str()?.to_owned();
    Some((at, key))
}

fn unreachable_error() -> Error {
    Error::Invalid("Couldn't reach sync. It will try again shortly.")
}

/// One page of rows changed after `after`, oldest first.
async fn pull_page(
    http: &reqwest::Client,
    p: &Project,
    token: &str,
    table: &Table,
    after: Option<&(i64, String)>,
) -> Result<Vec<Row>> {
    let mut query = vec![
        ("select", "*".to_owned()),
        ("order", format!("updated_at.asc,{}.asc", table.key)),
        ("limit", PAGE.to_string()),
    ];
    if let Some((at, key)) = after {
        let key = key.replace('"', "");
        query.push((
            "or",
            format!(
                "(updated_at.gt.{at},and(updated_at.eq.{at},{k}.gt.\"{key}\"))",
                k = table.key
            ),
        ));
    }
    let res = http
        .get(format!("{}/rest/v1/{}", p.url, table.name))
        .query(&query)
        .header("apikey", p.anon_key)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| unreachable_error())?;
    if !res.status().is_success() {
        return Err(rest_error(res.status().as_u16(), table));
    }
    let rows: Vec<Row> = res.json().await.map_err(|_| unreachable_error())?;
    Ok(rows
        .into_iter()
        .map(|mut r| {
            r.remove("user_id");
            r
        })
        .collect())
}

/// Upserts rows by their key; the server keeps the newest of each.
async fn push(
    http: &reqwest::Client,
    p: &Project,
    token: &str,
    table: &Table,
    rows: &[Row],
) -> Result<()> {
    let conflict = if table.key == "id" {
        "id"
    } else {
        "user_id,key"
    };
    let body: Vec<Value> = rows.iter().cloned().map(Value::Object).collect();
    let res = http
        .post(format!("{}/rest/v1/{}", p.url, table.name))
        .query(&[("on_conflict", conflict)])
        .header("apikey", p.anon_key)
        .header("Prefer", "resolution=merge-duplicates,return=minimal")
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .map_err(|_| unreachable_error())?;
    if res.status().is_success() {
        Ok(())
    } else {
        let status = res.status().as_u16();
        eprintln!(
            "sync {}: {status} {}",
            table.name,
            res.text().await.unwrap_or_default()
        );
        Err(rest_error(status, table))
    }
}

fn rest_error(status: u16, table: &Table) -> Error {
    eprintln!("sync {}: HTTP {status}", table.name);
    match status {
        401 | 403 => Error::Invalid("Sync was refused. Sign out and in again."),
        404 => {
            Error::Invalid("The sync database is missing a table. Apply the Supabase migrations.")
        }
        _ => unreachable_error(),
    }
}
