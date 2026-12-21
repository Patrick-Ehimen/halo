//! The local half of cloud sync: which rows are waiting to upload, marking
//! them uploaded, and applying rows pulled from the cloud.
//!
//! Rules (see `supabase/README.md`):
//! - A row waits to upload while its `synced_at` is NULL.
//! - The newest `updated_at` wins. A pulled row only replaces a local one
//!   that is older, or the same age and already uploaded.
//! - Deletes are soft (`deleted_at`), so they travel like any other change.
//!
//! Rows cross the network as JSON objects keyed by column name, with the
//! same columns as the Supabase tables minus `user_id`.

use rusqlite::types::{Value as Sql, ValueRef};
use rusqlite::{Connection, params_from_iter};
use serde_json::{Map, Value};

use crate::Result;

/// A row as JSON, keyed by column.
pub type Row = Map<String, Value>;

/// How a column's SQLite value maps to its Postgres type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The same on both sides: integer, text, NULL.
    Plain,
    /// SQLite 0/1, Postgres boolean.
    Bool,
    /// SQLite JSON text, Postgres jsonb.
    Json,
}

/// One synced table.
#[derive(Debug)]
pub struct Table {
    pub name: &'static str,
    /// The column rows are matched on (`id`, or `key` for settings).
    pub key: &'static str,
    pub columns: &'static [(&'static str, Kind)],
}

use Kind::{Bool, Json, Plain};

/// Every synced table, parents before children, so uploads and pulls never
/// point at a row that isn't there yet. Chart activity stays on the device.
pub const TABLES: &[Table] = &[
    Table {
        name: "goals",
        key: "id",
        columns: &[
            ("id", Plain),
            ("title", Plain),
            ("why", Plain),
            ("target_sessions", Plain),
            ("due_on", Plain),
            ("color", Plain),
            ("status", Plain),
            ("position", Plain),
            ("created_at", Plain),
            ("updated_at", Plain),
            ("deleted_at", Plain),
        ],
    },
    Table {
        name: "milestones",
        key: "id",
        columns: &[
            ("id", Plain),
            ("goal_id", Plain),
            ("title", Plain),
            ("due_on", Plain),
            ("done_at", Plain),
            ("position", Plain),
            ("updated_at", Plain),
            ("deleted_at", Plain),
        ],
    },
    Table {
        name: "projects",
        key: "id",
        columns: &[
            ("id", Plain),
            ("goal_id", Plain),
            ("name", Plain),
            ("color", Plain),
            ("archived_at", Plain),
            ("position", Plain),
            ("updated_at", Plain),
            ("deleted_at", Plain),
            ("description", Plain),
        ],
    },
    Table {
        name: "tasks",
        key: "id",
        columns: &[
            ("id", Plain),
            ("project_id", Plain),
            ("milestone_id", Plain),
            ("parent_id", Plain),
            ("title", Plain),
            ("estimate_sessions", Plain),
            ("planned_on", Plain),
            ("due_at", Plain),
            ("recurrence", Plain),
            ("completed_at", Plain),
            ("position", Plain),
            ("created_at", Plain),
            ("updated_at", Plain),
            ("deleted_at", Plain),
            ("description", Plain),
            ("ends_at", Plain),
        ],
    },
    Table {
        name: "time_blocks",
        key: "id",
        columns: &[
            ("id", Plain),
            ("task_id", Plain),
            ("title", Plain),
            ("starts_at", Plain),
            ("ends_at", Plain),
            ("kind", Plain),
            ("updated_at", Plain),
            ("deleted_at", Plain),
        ],
    },
    Table {
        name: "sessions",
        key: "id",
        columns: &[
            ("id", Plain),
            ("kind", Plain),
            ("source", Plain),
            ("planned_secs", Plain),
            ("started_at", Plain),
            ("ended_at", Plain),
            ("focused_secs", Plain),
            ("overflow_secs", Plain),
            ("pauses", Plain),
            ("intention", Plain),
            ("project_id", Plain),
            ("task_id", Plain),
            ("goal_id", Plain),
            ("strict", Bool),
            ("rating", Plain),
            ("distractions", Plain),
            ("notes", Plain),
            ("updated_at", Plain),
            ("deleted_at", Plain),
        ],
    },
    Table {
        name: "check_ins",
        key: "id",
        columns: &[
            ("id", Plain),
            ("session_id", Plain),
            ("at", Plain),
            ("response", Plain),
            ("updated_at", Plain),
            ("deleted_at", Plain),
        ],
    },
    Table {
        name: "checklist_items",
        key: "id",
        columns: &[
            ("id", Plain),
            ("label", Plain),
            ("hint", Plain),
            ("position", Plain),
            ("created_at", Plain),
            ("updated_at", Plain),
            ("deleted_at", Plain),
        ],
    },
    Table {
        name: "checklist_runs",
        key: "id",
        columns: &[
            ("id", Plain),
            ("item_id", Plain),
            ("date", Plain),
            ("checked_at", Plain),
            ("updated_at", Plain),
            ("deleted_at", Plain),
        ],
    },
    Table {
        name: "head_checks",
        key: "id",
        columns: &[
            ("id", Plain),
            ("date", Plain),
            ("at", Plain),
            ("score", Plain),
            ("factors", Json),
            ("updated_at", Plain),
            ("deleted_at", Plain),
        ],
    },
    Table {
        name: "settings",
        key: "key",
        columns: &[("key", Plain), ("value", Json), ("updated_at", Plain)],
    },
];

/// Settings that belong to this Mac and never sync, besides `local.*` keys.
const DEVICE_SETTINGS: &[&str] = &["mini"];
/// Prefix for this Mac's own bookkeeping (sync cursors and the like).
const LOCAL_PREFIX: &str = "local.";

fn device_only(table: &Table, key: &str) -> bool {
    table.name == "settings" && (key.starts_with(LOCAL_PREFIX) || DEVICE_SETTINGS.contains(&key))
}

/// Keeps device-only settings out of an upload.
fn device_filter(table: &Table) -> String {
    if table.name != "settings" {
        return String::new();
    }
    let keys = DEVICE_SETTINGS
        .iter()
        .map(|k| format!("'{k}'"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(" AND key NOT LIKE '{LOCAL_PREFIX}%' AND key NOT IN ({keys})")
}

fn to_json(kind: Kind, v: ValueRef<'_>) -> Value {
    match (kind, v) {
        (_, ValueRef::Null) => Value::Null,
        (Bool, ValueRef::Integer(i)) => Value::Bool(i != 0),
        (Json, ValueRef::Text(t)) => {
            let text = String::from_utf8_lossy(t);
            serde_json::from_str(&text).unwrap_or(Value::String(text.into_owned()))
        }
        (_, ValueRef::Integer(i)) => Value::from(i),
        (_, ValueRef::Real(f)) => Value::from(f),
        (_, ValueRef::Text(t)) => Value::String(String::from_utf8_lossy(t).into_owned()),
        (_, ValueRef::Blob(_)) => Value::Null,
    }
}

fn to_sql(kind: Kind, v: Option<&Value>) -> Sql {
    match (kind, v) {
        (_, None | Some(Value::Null)) => Sql::Null,
        (Bool, Some(Value::Bool(b))) => Sql::Integer(i64::from(*b)),
        (Json, Some(v)) => Sql::Text(v.to_string()),
        (_, Some(Value::Bool(b))) => Sql::Integer(i64::from(*b)),
        (_, Some(Value::Number(n))) => n
            .as_i64()
            .map(Sql::Integer)
            .or_else(|| n.as_f64().map(Sql::Real))
            .unwrap_or(Sql::Null),
        (_, Some(Value::String(s))) => Sql::Text(s.clone()),
        (_, Some(other)) => Sql::Text(other.to_string()),
    }
}

fn column_list(table: &Table) -> String {
    table
        .columns
        .iter()
        .map(|(c, _)| *c)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Up to `limit` rows waiting to upload. Subtasks come after their parents.
pub fn pending(conn: &Connection, table: &Table, limit: usize) -> Result<Vec<Row>> {
    let order = if table.name == "tasks" {
        "parent_id IS NOT NULL, updated_at"
    } else {
        "updated_at"
    };
    let sql = format!(
        "SELECT {} FROM {} WHERE synced_at IS NULL{} ORDER BY {order} LIMIT {limit}",
        column_list(table),
        table.name,
        device_filter(table),
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |r| {
        let mut row = Row::new();
        for (i, (col, kind)) in table.columns.iter().enumerate() {
            row.insert((*col).to_owned(), to_json(*kind, r.get_ref(i)?));
        }
        Ok(row)
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Clears references to rows that no longer exist here before uploading.
/// Sessions point at their task and project without a foreign key, so a task
/// deleted before it ever synced leaves sessions pointing at an id the cloud
/// has never seen, and the cloud's foreign key would refuse them.
pub fn repair_references(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "UPDATE sessions SET task_id = NULL
           WHERE task_id IS NOT NULL AND task_id NOT IN (SELECT id FROM tasks);
         UPDATE sessions SET project_id = NULL
           WHERE project_id IS NOT NULL AND project_id NOT IN (SELECT id FROM projects);",
    )?;
    Ok(())
}

/// Marks uploaded rows as synced, unless they changed since they were read
/// (then they wait for the next upload).
pub fn mark_synced(conn: &Connection, table: &Table, rows: &[Row], now: i64) -> Result<()> {
    let sql = format!(
        "UPDATE {} SET synced_at = ?1 WHERE {} = ?2 AND updated_at = ?3",
        table.name, table.key
    );
    let mut stmt = conn.prepare(&sql)?;
    for row in rows {
        stmt.execute(rusqlite::params![
            now,
            to_sql(Plain, row.get(table.key)),
            to_sql(Plain, row.get("updated_at")),
        ])?;
    }
    Ok(())
}

/// Applies rows pulled from the cloud to one table. Returns how many changed
/// something here. Run inside [`apply_pulled`] so foreign keys are checked
/// once at the end.
fn apply_rows(conn: &Connection, table: &Table, rows: &[Row], now: i64) -> Result<usize> {
    let cols = column_list(table);
    let marks = (1..=table.columns.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let updates = table
        .columns
        .iter()
        .filter(|(c, _)| *c != table.key)
        .map(|(c, _)| format!("{c} = excluded.{c}"))
        .collect::<Vec<_>>()
        .join(", ");
    let synced_mark = table.columns.len() + 1;
    let sql = format!(
        "INSERT INTO {t} ({cols}, synced_at) VALUES ({marks}, ?{synced_mark})
         ON CONFLICT ({key}) DO UPDATE SET {updates}, synced_at = excluded.synced_at
         WHERE excluded.updated_at > {t}.updated_at
            OR (excluded.updated_at = {t}.updated_at AND {t}.synced_at IS NOT NULL)",
        t = table.name,
        key = table.key,
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut changed = 0;
    for row in rows {
        if let Some(Value::String(key)) = row.get(table.key)
            && device_only(table, key)
        {
            continue;
        }
        let mut values: Vec<Sql> = table
            .columns
            .iter()
            .map(|(c, kind)| to_sql(*kind, row.get(*c)))
            .collect();
        values.push(Sql::Integer(now));
        changed += stmt.execute(params_from_iter(values))?;
    }
    Ok(changed)
}

/// Applies a whole pull in one transaction. Rows can arrive before the rows
/// they point at (a subtask before its parent), so foreign keys are checked
/// at commit. Returns the tables that changed.
pub fn apply_pulled(
    conn: &mut Connection,
    pulled: &[(&Table, Vec<Row>)],
    now: i64,
) -> Result<Vec<&'static str>> {
    let tx = conn.transaction()?;
    tx.pragma_update(None, "defer_foreign_keys", true)?;
    let mut changed = Vec::new();
    for (table, rows) in pulled {
        if apply_rows(&tx, table, rows, now)? > 0 {
            changed.push(table.name);
        }
    }
    tx.commit()?;
    Ok(changed)
}

fn cursor_key(table: &Table) -> String {
    format!("{LOCAL_PREFIX}sync.cursor.{}", table.name)
}

/// Where the last pull of a table stopped: the newest `updated_at` seen and
/// that row's key, so the next pull starts just after it.
pub fn cursor(conn: &Connection, table: &Table) -> Result<Option<(i64, String)>> {
    Ok(crate::settings::get(conn, &cursor_key(table))?
        .and_then(|json| serde_json::from_str(&json).ok()))
}

pub fn set_cursor(conn: &Connection, table: &Table, at: (i64, &str), now: i64) -> Result<()> {
    let json = serde_json::json!([at.0, at.1]).to_string();
    crate::settings::set(conn, &cursor_key(table), &json, now)
}

const SYNCED_USER: &str = "local.sync.user";

/// The account this Mac last synced with.
pub fn synced_user(conn: &Connection) -> Result<Option<String>> {
    crate::settings::get(conn, SYNCED_USER)
}

/// Starts syncing with an account: when it's not the one this Mac synced
/// with before, everything here uploads to it again and pulls start over.
pub fn begin_for_user(conn: &Connection, user_id: &str, now: i64) -> Result<bool> {
    let json = serde_json::to_string(user_id).unwrap_or_default();
    if synced_user(conn)?.as_deref() == Some(json.as_str()) {
        return Ok(false);
    }
    for table in TABLES {
        conn.execute(&format!("UPDATE {} SET synced_at = NULL", table.name), [])?;
        conn.execute("DELETE FROM settings WHERE key = ?1", [cursor_key(table)])?;
    }
    crate::settings::set(conn, SYNCED_USER, &json, now)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::test_db;

    fn table(name: &str) -> &'static Table {
        TABLES.iter().find(|t| t.name == name).unwrap()
    }

    fn row(v: Value) -> Row {
        v.as_object().unwrap().clone()
    }

    fn goal(id: &str, title: &str, updated: i64) -> Row {
        row(json!({
            "id": id, "title": title, "why": "", "target_sessions": 10, "due_on": null,
            "color": "#F2B544", "status": "active", "position": 1, "created_at": 1,
            "updated_at": updated, "deleted_at": null
        }))
    }

    fn title(conn: &Connection, id: &str) -> String {
        conn.query_row("SELECT title FROM goals WHERE id = ?1", [id], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn tables_list_every_local_column_but_synced_at() {
        let conn = test_db();
        for t in TABLES {
            let mut stmt = conn
                .prepare(&format!("SELECT name FROM pragma_table_info('{}')", t.name))
                .unwrap();
            let mut local: Vec<String> = stmt
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(|r| r.unwrap())
                .filter(|c: &String| c != "synced_at")
                .collect();
            let mut listed: Vec<String> = t.columns.iter().map(|(c, _)| (*c).to_owned()).collect();
            local.sort();
            listed.sort();
            assert_eq!(local, listed, "{}", t.name);
        }
    }

    #[test]
    fn new_and_changed_rows_wait_and_marking_clears_them() {
        let conn = test_db();
        let goals = table("goals");
        let mut c = test_db();
        apply_pulled(&mut c, &[(goals, vec![goal("g1", "Remote", 5)])], 9).unwrap();
        assert!(
            pending(&c, goals, 10).unwrap().is_empty(),
            "pulled rows don't re-upload"
        );

        conn.execute(
            "INSERT INTO goals (id, title, target_sessions, color, created_at, updated_at)
             VALUES ('g2', 'Local', 3, '#fff', 1, 2)",
            [],
        )
        .unwrap();
        let waiting = pending(&conn, goals, 10).unwrap();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0]["title"], "Local");
        mark_synced(&conn, goals, &waiting, 3).unwrap();
        assert!(pending(&conn, goals, 10).unwrap().is_empty());
    }

    #[test]
    fn a_row_edited_mid_upload_waits_for_the_next_one() {
        let conn = test_db();
        let goals = table("goals");
        conn.execute(
            "INSERT INTO goals (id, title, target_sessions, color, created_at, updated_at)
             VALUES ('g1', 'A', 3, '#fff', 1, 2)",
            [],
        )
        .unwrap();
        let read = pending(&conn, goals, 10).unwrap();
        conn.execute("UPDATE goals SET title = 'B', updated_at = 3", [])
            .unwrap();
        mark_synced(&conn, goals, &read, 4).unwrap();
        assert_eq!(pending(&conn, goals, 10).unwrap()[0]["title"], "B");
    }

    #[test]
    fn the_newest_change_wins() {
        let mut conn = test_db();
        let goals = table("goals");
        apply_pulled(&mut conn, &[(goals, vec![goal("g1", "First", 10)])], 11).unwrap();

        // Older remote: ignored.
        apply_pulled(&mut conn, &[(goals, vec![goal("g1", "Stale", 5)])], 12).unwrap();
        assert_eq!(title(&conn, "g1"), "First");

        // Newer remote: replaces it.
        let changed =
            apply_pulled(&mut conn, &[(goals, vec![goal("g1", "Newer", 20)])], 21).unwrap();
        assert_eq!(changed, ["goals"]);
        assert_eq!(title(&conn, "g1"), "Newer");

        // A newer local edit that hasn't uploaded beats an older remote one.
        conn.execute(
            "UPDATE goals SET title = 'Mine', updated_at = 30, synced_at = NULL",
            [],
        )
        .unwrap();
        apply_pulled(&mut conn, &[(goals, vec![goal("g1", "Theirs", 25)])], 31).unwrap();
        assert_eq!(title(&conn, "g1"), "Mine");
        assert_eq!(pending(&conn, goals, 10).unwrap().len(), 1);
    }

    #[test]
    fn children_can_arrive_before_parents() {
        let mut conn = test_db();
        let tasks = table("tasks");
        let task = |id: &str, parent: Value| {
            row(json!({
                "id": id, "project_id": null, "milestone_id": null, "parent_id": parent,
                "title": id, "estimate_sessions": 1, "planned_on": null, "due_at": null,
                "recurrence": null, "completed_at": null, "position": 1, "created_at": 1,
                "updated_at": 2, "deleted_at": null, "description": "", "ends_at": null
            }))
        };
        apply_pulled(
            &mut conn,
            &[(
                tasks,
                vec![task("child", json!("parent")), task("parent", Value::Null)],
            )],
            3,
        )
        .unwrap();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM tasks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 2);
    }

    #[test]
    fn booleans_and_json_cross_both_ways() {
        let mut conn = test_db();
        let heads = table("head_checks");
        let pulled = row(json!({
            "id": "h1", "date": "2026-11-23", "at": 5, "score": 4,
            "factors": ["slept", "calm"], "updated_at": 6, "deleted_at": null
        }));
        apply_pulled(&mut conn, &[(heads, vec![pulled])], 7).unwrap();
        let text: String = conn
            .query_row("SELECT factors FROM head_checks WHERE id = 'h1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(text, r#"["slept","calm"]"#);
        conn.execute("UPDATE head_checks SET synced_at = NULL", [])
            .unwrap();
        assert_eq!(
            pending(&conn, heads, 1).unwrap()[0]["factors"],
            json!(["slept", "calm"])
        );

        let sessions = table("sessions");
        conn.execute(
            "INSERT INTO sessions (id, kind, planned_secs, started_at, strict, updated_at)
             VALUES ('s1', 'deep', 3000, 1, 1, 2)",
            [],
        )
        .unwrap();
        assert_eq!(
            pending(&conn, sessions, 1).unwrap()[0]["strict"],
            json!(true)
        );
    }

    #[test]
    fn device_settings_stay_here() {
        let mut conn = test_db();
        let settings = table("settings");
        crate::settings::set(&conn, "timer", r#"{"overflow":true}"#, 1).unwrap();
        crate::settings::set(&conn, "mini", r#"{"x":10}"#, 1).unwrap();
        crate::settings::set(&conn, "local.sync.cursor.goals", "[1,\"a\"]", 1).unwrap();
        let waiting = pending(&conn, settings, 10).unwrap();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0]["key"], "timer");
        assert_eq!(waiting[0]["value"], json!({ "overflow": true }));

        let from_cloud = vec![
            row(json!({ "key": "mini", "value": { "x": 999 }, "updated_at": 50 })),
            row(json!({ "key": "prefs", "value": { "reflect": false }, "updated_at": 50 })),
        ];
        apply_pulled(&mut conn, &[(settings, from_cloud)], 51).unwrap();
        assert_eq!(
            crate::settings::get(&conn, "mini").unwrap().as_deref(),
            Some(r#"{"x":10}"#)
        );
        assert_eq!(
            crate::settings::get(&conn, "prefs").unwrap().as_deref(),
            Some(r#"{"reflect":false}"#)
        );
    }

    #[test]
    fn sessions_drop_links_to_rows_that_are_gone() {
        let conn = test_db();
        conn.execute(
            "INSERT INTO sessions (id, kind, planned_secs, started_at, task_id, project_id, updated_at)
             VALUES ('s1', 'deep', 3000, 1, 'gone-task', 'gone-project', 2)",
            [],
        )
        .unwrap();
        repair_references(&conn).unwrap();
        let (task, project): (Option<String>, Option<String>) = conn
            .query_row("SELECT task_id, project_id FROM sessions", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((task, project), (None, None));
    }

    #[test]
    fn cursors_round_trip_and_stay_local() {
        let conn = test_db();
        let goals = table("goals");
        assert_eq!(cursor(&conn, goals).unwrap(), None);
        set_cursor(&conn, goals, (42, "g9"), 1).unwrap();
        assert_eq!(cursor(&conn, goals).unwrap(), Some((42, "g9".into())));
        assert!(pending(&conn, table("settings"), 10).unwrap().is_empty());
    }

    #[test]
    fn a_new_account_gets_everything_again() {
        let mut conn = test_db();
        let goals = table("goals");
        assert!(begin_for_user(&conn, "u1", 1).unwrap());
        apply_pulled(&mut conn, &[(goals, vec![goal("g1", "A", 5)])], 6).unwrap();
        set_cursor(&conn, goals, (5, "g1"), 6).unwrap();

        // Same account: nothing resets.
        assert!(!begin_for_user(&conn, "u1", 7).unwrap());
        assert!(pending(&conn, goals, 10).unwrap().is_empty());

        // Another account: everything uploads again and pulls start over.
        assert!(begin_for_user(&conn, "u2", 8).unwrap());
        assert_eq!(pending(&conn, goals, 10).unwrap().len(), 1);
        assert_eq!(cursor(&conn, goals).unwrap(), None);
    }
}
