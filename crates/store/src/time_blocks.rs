//! Time blocks on the day's timeline.

use rusqlite::{Connection, params};

use crate::Result;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockInput<'a> {
    pub task_id: Option<&'a str>,
    pub title: &'a str,
    pub starts_at: i64,
    pub ends_at: i64,
    /// `focus`, `event` or `break`.
    pub kind: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeBlock {
    pub id: String,
    pub task_id: Option<String>,
    pub title: String,
    pub starts_at: i64,
    pub ends_at: i64,
    pub kind: String,
}

pub fn create(conn: &Connection, b: &BlockInput<'_>, now: i64) -> Result<String> {
    Ok(conn.query_row(
        "INSERT INTO time_blocks (task_id, title, starts_at, ends_at, kind, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) RETURNING id",
        params![b.task_id, b.title, b.starts_at, b.ends_at, b.kind, now],
        |r| r.get(0),
    )?)
}

/// Moves or resizes a block.
pub fn reschedule(
    conn: &Connection,
    id: &str,
    starts_at: i64,
    ends_at: i64,
    now: i64,
) -> Result<()> {
    conn.execute(
        "UPDATE time_blocks SET starts_at = ?2, ends_at = ?3, updated_at = ?4, synced_at = NULL
         WHERE id = ?1",
        params![id, starts_at, ends_at, now],
    )?;
    Ok(())
}

pub fn delete(conn: &Connection, id: &str, now: i64) -> Result<()> {
    crate::soft_or_hard_delete(conn, "time_blocks", id, now)
}

/// A task's blocks starting in `[from, to)`, in time order.
pub fn list_for_task(
    conn: &Connection,
    task_id: &str,
    from: i64,
    to: i64,
) -> Result<Vec<TimeBlock>> {
    let mut stmt = conn.prepare(
        "SELECT id, task_id, title, starts_at, ends_at, kind FROM time_blocks
         WHERE deleted_at IS NULL AND task_id = ?1 AND starts_at >= ?2 AND starts_at < ?3
         ORDER BY starts_at",
    )?;
    let rows = stmt.query_map(params![task_id, from, to], |r| {
        Ok(TimeBlock {
            id: r.get(0)?,
            task_id: r.get(1)?,
            title: r.get(2)?,
            starts_at: r.get(3)?,
            ends_at: r.get(4)?,
            kind: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Blocks overlapping `[from, to)`, in time order.
pub fn list_between(conn: &Connection, from: i64, to: i64) -> Result<Vec<TimeBlock>> {
    let mut stmt = conn.prepare(
        "SELECT id, task_id, title, starts_at, ends_at, kind FROM time_blocks
         WHERE deleted_at IS NULL AND starts_at < ?2 AND ends_at > ?1
         ORDER BY starts_at",
    )?;
    let rows = stmt.query_map(params![from, to], |r| {
        Ok(TimeBlock {
            id: r.get(0)?,
            task_id: r.get(1)?,
            title: r.get(2)?,
            starts_at: r.get(3)?,
            ends_at: r.get(4)?,
            kind: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// A calendar event to show as a block. Its id is fixed by the calendar, so
/// importing again finds the same row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventBlock<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub starts_at: i64,
    pub ends_at: i64,
}

/// Makes the `event` blocks starting in `[from, to)` match `events`: adds new
/// ones, updates moved or renamed ones, and deletes ones no longer there.
/// Rows that didn't change are left alone, so they don't sync again, and an
/// event the user deleted from the timeline stays deleted.
/// Returns whether anything changed.
pub fn replace_events(
    conn: &Connection,
    from: i64,
    to: i64,
    events: &[EventBlock<'_>],
    now: i64,
) -> Result<bool> {
    let mut changed = 0;
    {
        let mut upsert = conn.prepare(
            "INSERT INTO time_blocks (id, task_id, title, starts_at, ends_at, kind, updated_at)
             VALUES (?1, NULL, ?2, ?3, ?4, 'event', ?5)
             ON CONFLICT (id) DO UPDATE SET
               title = excluded.title, starts_at = excluded.starts_at, ends_at = excluded.ends_at,
               updated_at = excluded.updated_at, synced_at = NULL
             WHERE time_blocks.deleted_at IS NULL
               AND (time_blocks.title IS NOT excluded.title
                 OR time_blocks.starts_at IS NOT excluded.starts_at
                 OR time_blocks.ends_at IS NOT excluded.ends_at)",
        )?;
        for e in events {
            changed += upsert.execute(params![e.id, e.title, e.starts_at, e.ends_at, now])?;
        }
    }
    let gone: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT id FROM time_blocks
             WHERE kind = 'event' AND deleted_at IS NULL AND starts_at >= ?1 AND starts_at < ?2",
        )?;
        let rows = stmt.query_map(params![from, to], |r| r.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .filter(|id| !events.iter().any(|e| e.id == id))
            .collect()
    };
    for id in &gone {
        delete(conn, id, now)?;
    }
    Ok(changed + gone.len() > 0)
}

/// Removes every calendar event block (disconnecting the calendar).
pub fn delete_events(conn: &Connection, now: i64) -> Result<usize> {
    let ids: Vec<String> = {
        let mut stmt =
            conn.prepare("SELECT id FROM time_blocks WHERE kind = 'event' AND deleted_at IS NULL")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for id in &ids {
        delete(conn, id, now)?;
    }
    Ok(ids.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_db;

    fn block(title: &str, starts_at: i64, ends_at: i64) -> BlockInput<'_> {
        BlockInput {
            task_id: None,
            title,
            starts_at,
            ends_at,
            kind: "focus",
        }
    }

    #[test]
    fn lists_blocks_overlapping_the_range() {
        let conn = test_db();
        create(&conn, &block("before", 0, 100), 1).unwrap();
        create(&conn, &block("spans in", 50, 150), 1).unwrap();
        let inside = create(&conn, &block("inside", 120, 180), 1).unwrap();
        create(&conn, &block("after", 200, 300), 1).unwrap();
        let titles: Vec<String> = list_between(&conn, 100, 200)
            .unwrap()
            .into_iter()
            .map(|b| b.title)
            .collect();
        assert_eq!(titles, ["spans in", "inside"]);

        reschedule(&conn, &inside, 250, 280, 2).unwrap();
        assert_eq!(list_between(&conn, 100, 200).unwrap().len(), 1);
        delete(&conn, &inside, 3).unwrap();
        assert_eq!(list_between(&conn, 0, 1000).unwrap().len(), 3);
    }

    #[test]
    fn rejects_an_empty_block() {
        let conn = test_db();
        assert!(create(&conn, &block("x", 10, 10), 1).is_err());
    }

    fn event(id: &'static str, title: &'static str, starts_at: i64) -> EventBlock<'static> {
        EventBlock {
            id,
            title,
            starts_at,
            ends_at: starts_at + 30,
        }
    }

    fn live_events(conn: &Connection) -> Vec<(String, String, i64)> {
        let mut stmt = conn
            .prepare(
                "SELECT id, title, starts_at FROM time_blocks
                 WHERE kind = 'event' AND deleted_at IS NULL ORDER BY starts_at",
            )
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    }

    #[test]
    fn importing_again_adds_nothing_and_changes_nothing() {
        let conn = test_db();
        let events = [event("e1", "Standup", 100), event("e2", "Review", 200)];
        assert!(replace_events(&conn, 0, 1000, &events, 1).unwrap());
        conn.execute("UPDATE time_blocks SET synced_at = 2", [])
            .unwrap();

        assert!(!replace_events(&conn, 0, 1000, &events, 3).unwrap());
        assert_eq!(live_events(&conn).len(), 2);
        let unsynced: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM time_blocks WHERE synced_at IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(unsynced, 0, "unchanged events don't sync again");
    }

    #[test]
    fn moved_renamed_and_removed_events_follow_the_calendar() {
        let conn = test_db();
        replace_events(
            &conn,
            0,
            1000,
            &[event("e1", "Standup", 100), event("e2", "Review", 200)],
            1,
        )
        .unwrap();
        let focus = create(&conn, &block("My focus block", 300, 400), 1).unwrap();
        // e1 moved and renamed, e2 removed, e3 added, outside the window untouched.
        replace_events(
            &conn,
            0,
            1000,
            &[event("e1", "Standup (moved)", 150), event("e3", "1:1", 500)],
            2,
        )
        .unwrap();
        assert_eq!(
            live_events(&conn),
            [
                ("e1".to_owned(), "Standup (moved)".to_owned(), 150),
                ("e3".to_owned(), "1:1".to_owned(), 500),
            ]
        );
        // Focus blocks aren't the calendar's to remove.
        assert_eq!(list_between(&conn, 300, 400).unwrap()[0].id, focus);
    }

    #[test]
    fn an_event_deleted_from_the_timeline_stays_deleted() {
        let conn = test_db();
        replace_events(&conn, 0, 1000, &[event("e1", "Standup", 100)], 1).unwrap();
        conn.execute("UPDATE time_blocks SET synced_at = 2", [])
            .unwrap();
        delete(&conn, "e1", 3).unwrap();
        assert!(!replace_events(&conn, 0, 1000, &[event("e1", "Standup", 100)], 4).unwrap());
        assert!(live_events(&conn).is_empty());
    }

    #[test]
    fn disconnecting_removes_every_event_but_keeps_focus_blocks() {
        let conn = test_db();
        replace_events(&conn, 0, 1000, &[event("e1", "Standup", 100)], 1).unwrap();
        create(&conn, &block("Deep work", 300, 400), 1).unwrap();
        assert_eq!(delete_events(&conn, 2).unwrap(), 1);
        assert!(live_events(&conn).is_empty());
        assert_eq!(list_between(&conn, 0, 1000).unwrap().len(), 1);
    }
}
