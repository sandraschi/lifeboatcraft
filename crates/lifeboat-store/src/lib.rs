#![forbid(unsafe_code)]
//! lifeboat-store: SQLite catalogue of images, tasks, schedules (Tier 0: memory + smoke).

use rusqlite::{Connection, Result as SqlResult};

pub fn open_memory() -> SqlResult<Connection> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch(
        "CREATE TABLE images (id TEXT PRIMARY KEY, kind TEXT NOT NULL, created_utc TEXT NOT NULL);
         CREATE TABLE tasks (id TEXT PRIMARY KEY, state TEXT NOT NULL);",
    )?;
    Ok(conn)
}

pub fn insert_image(conn: &Connection, id: &str, kind: &str) -> SqlResult<()> {
    conn.execute(
        "INSERT INTO images (id, kind, created_utc) VALUES (?1, ?2, datetime('now'))",
        rusqlite::params![id, kind],
    )?;
    Ok(())
}

pub fn count_images(conn: &Connection) -> SqlResult<i64> {
    conn.query_row("SELECT COUNT(*) FROM images", [], |r| r.get(0))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn memory_catalogue_round_trip() {
        let conn = open_memory().unwrap();
        insert_image(&conn, "img-tier0-001", "full").unwrap();
        assert_eq!(count_images(&conn).unwrap(), 1);
    }

    #[test]
    fn empty_catalogue_counts_zero() {
        let conn = open_memory().unwrap();
        assert_eq!(count_images(&conn).unwrap(), 0);
    }
}
