use std::fs;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;

use rusqlite::{params, Connection, OpenFlags};
use voice_ambient::text;

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const READONLY_BUSY_TIMEOUT: Duration = Duration::from_millis(250);
const MAX_UTTERANCE_LOAD_CHARS: usize = 8192;

pub(crate) enum ReadOnlyDb {
    Opened(Connection),
    NotFound,
    InMemory,
}

const SCHEMA_SQL: &str = "
CREATE TABLE IF NOT EXISTS sessions (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    started_at TEXT NOT NULL,
    ended_at   TEXT
);
CREATE TABLE IF NOT EXISTS utterances (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id  INTEGER NOT NULL,
    recorded_at TEXT NOT NULL,
    text        TEXT NOT NULL,
    word_count  INTEGER NOT NULL,
    FOREIGN KEY (session_id) REFERENCES sessions(id)
);
CREATE INDEX IF NOT EXISTS idx_utterances_session_id
    ON utterances(session_id);";

pub(crate) fn validate_db_path(path: &str) -> Result<&str, String> {
    text::validate_db_path(path)
}

/// Ensures a new SQLite file is atomically created with owner-only `0o600`
/// permissions and `O_NOFOLLOW` BEFORE `Connection::open()` runs (closing the
/// `0644 → 0600` umask TOCTOU window and blocking symlink/FIFO attacks).
fn prepare_db_file(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| {
                format!("failed to create DB directory '{}': {e}", parent.display())
            })?;
        }
    }

    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            // Existing entry: re-verify regular non-symlink file so a FIFO or
            // symlink cannot hijack Connection::open().
            let meta = fs::symlink_metadata(path)
                .map_err(|err| format!("failed to stat DB '{}': {err}", path.display()))?;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(format!(
                    "refusing to open non-regular DB path '{}'",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(e) => Err(format!("failed to prepare DB '{}': {e}", path.display())),
    }
}

pub(crate) fn open_db(path: &str) -> Result<Connection, String> {
    let path = validate_db_path(path)?;
    if path != ":memory:" {
        prepare_db_file(Path::new(path))?;
    }
    let conn = Connection::open(path).map_err(|e| format!("failed to open DB '{path}': {e}"))?;
    configure_connection(&conn).map_err(|e| format!("failed to configure DB '{path}': {e}"))?;
    init_schema(&conn).map_err(|e| format!("failed to initialize DB schema: {e}"))?;
    Ok(conn)
}

/// Opens an existing SQLite DB strictly read-only without creating files,
/// directories, WAL journals, or running schema DDL.
pub(crate) fn open_db_readonly(path: &str) -> Result<ReadOnlyDb, String> {
    let path = validate_db_path(path)?;
    if path == ":memory:" {
        return Ok(ReadOnlyDb::InMemory);
    }
    let p = Path::new(path);
    match fs::symlink_metadata(p) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(format!(
                    "refusing to open non-regular DB path '{}'",
                    text::sanitize_single_line(path)
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(ReadOnlyDb::NotFound),
        Err(e) => {
            return Err(format!(
                "failed to stat DB '{}': {e}",
                text::sanitize_single_line(path)
            ));
        }
    }

    let conn = Connection::open_with_flags(
        p,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("failed to open DB '{}': {e}", text::sanitize_single_line(path)))?;
    let _ = conn.busy_timeout(READONLY_BUSY_TIMEOUT);
    Ok(ReadOnlyDb::Opened(conn))
}

fn configure_connection(conn: &Connection) -> rusqlite::Result<()> {
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")
}

fn init_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA_SQL)
}

pub(crate) fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339()
}

pub(crate) fn start_session(conn: &Connection, started_at: &str) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO sessions (started_at) VALUES (?1)",
        params![started_at],
    )?;
    Ok(conn.last_insert_rowid())
}

pub(crate) fn record_utterance(
    conn: &Connection,
    session_id: i64,
    recorded_at: &str,
    text: &str,
) -> rusqlite::Result<()> {
    let wc = text.split_whitespace().count() as i64;
    conn.execute(
        "INSERT INTO utterances (session_id, recorded_at, text, word_count) \
         VALUES (?1, ?2, ?3, ?4)",
        params![session_id, recorded_at, text, wc],
    )?;
    Ok(())
}

pub(crate) fn end_session(
    conn: &Connection,
    session_id: i64,
    ended_at: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE sessions SET ended_at = ?1 WHERE id = ?2",
        params![ended_at, session_id],
    )?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionSummary {
    pub(crate) id: i64,
    pub(crate) started_at: String,
    pub(crate) ended_at: Option<String>,
    pub(crate) utterance_count: i64,
    pub(crate) word_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HistoryUtterance {
    pub(crate) recorded_at: String,
    pub(crate) text: String,
}

pub(crate) fn list_sessions(conn: &Connection, limit: usize) -> rusqlite::Result<Vec<SessionSummary>> {
    let mut stmt = conn.prepare(
        "SELECT s.id, s.started_at, s.ended_at, \
                COUNT(u.id) AS utt_count, \
                COALESCE(SUM(u.word_count), 0) AS total_words \
         FROM sessions s \
         LEFT JOIN utterances u ON u.session_id = s.id \
         GROUP BY s.id \
         ORDER BY s.id DESC \
         LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit as i64], |row| {
        Ok(SessionSummary {
            id: row.get(0)?,
            started_at: row.get(1)?,
            ended_at: row.get(2)?,
            utterance_count: row.get(3)?,
            word_count: row.get(4)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub(crate) fn load_session_utterances(
    conn: &Connection,
    session_id: i64,
    limit: usize,
) -> rusqlite::Result<Vec<HistoryUtterance>> {
    let mut stmt = conn.prepare(
        "SELECT recorded_at, SUBSTR(text, 1, ?3) \
         FROM utterances \
         WHERE session_id = ?1 \
         ORDER BY id ASC \
         LIMIT ?2",
    )?;
    let rows = stmt.query_map(
        params![session_id, limit as i64, MAX_UTTERANCE_LOAD_CHARS as i64],
        |row| {
            Ok(HistoryUtterance {
                recorded_at: row.get(0)?,
                text: row.get(1)?,
            })
        },
    )?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn sqlite_session_and_utterance_lifecycle() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();

        let sid = start_session(&conn, "2026-05-01T10:00:00Z").unwrap();
        assert!(sid > 0);

        record_utterance(&conn, sid, "2026-05-01T10:00:05Z", "hello world café").unwrap();
        end_session(&conn, sid, "2026-05-01T10:05:00Z").unwrap();

        let (text, wc): (String, i64) = conn
            .query_row(
                "SELECT text, word_count FROM utterances WHERE session_id = ?1",
                params![sid],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(text, "hello world café");
        assert_eq!(wc, 3);

        let ended: Option<String> = conn
            .query_row(
                "SELECT ended_at FROM sessions WHERE id = ?1",
                params![sid],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(ended.as_deref(), Some("2026-05-01T10:05:00Z"));

        let sessions = list_sessions(&conn, 10).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, sid);
        assert_eq!(sessions[0].utterance_count, 1);
        assert_eq!(sessions[0].word_count, 3);

        let utts = load_session_utterances(&conn, sid, 10).unwrap();
        assert_eq!(utts.len(), 1);
        assert_eq!(utts[0].text, "hello world café");
    }

    #[test]
    fn open_db_rejects_empty_nul_dir_symlink_and_fifo() {
        assert!(open_db("").is_err());
        assert!(open_db("   ").is_err());
        assert!(open_db("/tmp/bad\0.db").is_err());
        assert!(open_db("/tmp").is_err());

        let base = std::env::temp_dir().join(format!(
            "voice-ambient-db-sec-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let fifo = base.join("db.fifo");
        let c_fifo = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(open_db(&fifo.to_string_lossy()).is_err());

        let link = base.join("dangling.db");
        symlink(base.join("target.db"), &link).unwrap();
        assert!(open_db(&link.to_string_lossy()).is_err());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn open_db_creates_parent_dirs_sets_0600_enables_wal_fk_and_index() {
        let base = std::env::temp_dir().join(format!(
            "voice-ambient-db-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let db_file = base.join("nested/sub/sessions.db");

        let conn = open_db(&db_file.to_string_lossy()).expect("open_db should create parent dirs");

        let perms = fs::metadata(&db_file).unwrap().permissions().mode() & 0o777;
        assert_eq!(perms, 0o600, "new DB should be owner-only (0600)");

        let mode: String = conn
            .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");

        let idx_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_utterances_session_id'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(idx_count, 1);

        assert!(record_utterance(&conn, 0, "2026-05-01T10:00:00Z", "orphan").is_err());

        let sid = start_session(&conn, "2026-05-01T10:00:00Z").unwrap();
        let conn2 = open_db(&db_file.to_string_lossy()).unwrap();
        record_utterance(&conn, sid, "2026-05-01T10:00:01Z", "from conn1").unwrap();
        let count: i64 = conn2
            .query_row("SELECT COUNT(*) FROM utterances", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);

        drop(conn2);
        drop(conn);

        // open_db_readonly reads existing DB without modifying it and returns NotFound for missing files
        let missing = base.join("does-not-exist.db");
        assert!(matches!(
            open_db_readonly(&missing.to_string_lossy()).unwrap(),
            ReadOnlyDb::NotFound
        ));
        assert!(!missing.exists(), "readonly open must never create a DB file");
        assert!(matches!(
            open_db_readonly(":memory:").unwrap(),
            ReadOnlyDb::InMemory
        ));
        match open_db_readonly(&db_file.to_string_lossy()).unwrap() {
            ReadOnlyDb::Opened(ro) => {
                assert_eq!(list_sessions(&ro, 10).unwrap().len(), 1);
            }
            _ => panic!("expected Opened for existing DB"),
        }

        let _ = fs::remove_dir_all(&base);
    }
}
