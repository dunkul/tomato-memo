//! DB 연결, 마이그레이션, 쿼리. DB는 Rust에서만 읽고 쓴다.

use crate::backup;
use crate::error::{Error, Result};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Serialize;
use std::path::Path;

/// 마이그레이션 목록. 순서가 곧 스키마 버전(`PRAGMA user_version`)이다.
/// 배포한 항목은 고치지 않고 뒤에 새로 추가한다.
pub const MIGRATIONS: &[&str] = &[include_str!("../migrations/0001_init.sql")];

pub const COLORS: [&str; 6] = ["yellow", "green", "pink", "purple", "blue", "gray"];
pub const DEFAULT_COLOR: &str = "yellow";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub content: String,
    pub color: String,
    pub revision: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// 이 PC에서만 의미가 있는 창 상태.
/// 위치는 물리 픽셀, 크기는 논리 픽셀이다. `height`는 펼쳤을 때 높이다.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: f64,
    pub height: f64,
    pub is_visible: bool,
    pub is_collapsed: bool,
    pub always_on_top: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HideOutcome {
    Hidden,
    /// 내용이 공백뿐이라 휴지통을 거치지 않고 지웠다.
    Discarded,
}

/// DB 파일을 열고 설정과 마이그레이션을 마친 연결을 돌려준다.
/// 마이그레이션이 필요하고 기존 데이터가 있으면 `backup_dir`에 먼저 백업한다.
pub fn open(path: &Path, backup_dir: &Path, now_ms: i64) -> Result<Connection> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut conn = Connection::open(path)?;
    configure(&conn)?;
    migrate(&mut conn, MIGRATIONS, backup_dir, now_ms)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> Result<()> {
    // journal_mode는 결과 행을 돌려주므로 query_row로 실행한다.
    let mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(Error::InvalidInput("WAL 모드를 켤 수 없습니다"));
    }
    conn.execute_batch(
        "PRAGMA synchronous=FULL;
         PRAGMA foreign_keys=ON;
         PRAGMA busy_timeout=5000;",
    )?;
    Ok(())
}

pub fn schema_version(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

pub fn migrate(
    conn: &mut Connection,
    migrations: &[&str],
    backup_dir: &Path,
    now_ms: i64,
) -> Result<()> {
    let current = schema_version(conn)?;
    let latest = migrations.len() as i64;
    if current > latest {
        return Err(Error::DbTooNew { found: current, supported: latest });
    }
    if current == latest {
        return Ok(());
    }
    if current > 0 {
        let name = format!("before-migration-v{current}-to-v{latest}-{now_ms}.db");
        backup::vacuum_into(conn, &backup_dir.join(name))?;
    }
    for (index, sql) in migrations.iter().enumerate().skip(current as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (index + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

fn read_note(row: &rusqlite::Row<'_>) -> rusqlite::Result<Note> {
    Ok(Note {
        id: row.get("id")?,
        content: row.get("content")?,
        color: row.get("color")?,
        revision: row.get("revision")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn read_window(row: &rusqlite::Row<'_>) -> rusqlite::Result<WindowState> {
    Ok(WindowState {
        x: row.get("x")?,
        y: row.get("y")?,
        width: row.get("width")?,
        height: row.get("height")?,
        is_visible: row.get("is_visible")?,
        is_collapsed: row.get("is_collapsed")?,
        always_on_top: row.get("always_on_top")?,
    })
}

pub fn create_note(conn: &mut Connection, id: &str, now_ms: i64, win: &WindowState) -> Result<Note> {
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO notes (id, content, color, revision, created_at, updated_at)
         VALUES (?1, '', ?2, 1, ?3, ?3)",
        params![id, DEFAULT_COLOR, now_ms],
    )?;
    insert_window(&tx, id, win)?;
    tx.commit()?;
    get_note(conn, id)?.ok_or(Error::NoteNotFound)
}

fn insert_window(tx: &Transaction<'_>, id: &str, win: &WindowState) -> Result<()> {
    tx.execute(
        "INSERT INTO note_windows
           (note_id, x, y, width, height, is_visible, is_collapsed, always_on_top)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            win.x,
            win.y,
            win.width,
            win.height,
            win.is_visible,
            win.is_collapsed,
            win.always_on_top
        ],
    )?;
    Ok(())
}

/// 휴지통에 없는 메모를 찾는다.
pub fn get_note(conn: &Connection, id: &str) -> Result<Option<Note>> {
    Ok(conn
        .query_row(
            "SELECT * FROM notes WHERE id = ?1 AND deleted_at IS NULL",
            [id],
            read_note,
        )
        .optional()?)
}

pub fn get_window(conn: &Connection, id: &str) -> Result<Option<WindowState>> {
    Ok(conn
        .query_row("SELECT * FROM note_windows WHERE note_id = ?1", [id], read_window)
        .optional()?)
}

/// 휴지통에 없고 숨기지 않은 메모와 창 상태.
pub fn list_visible(conn: &Connection) -> Result<Vec<(String, WindowState)>> {
    let mut stmt = conn.prepare(
        "SELECT w.* FROM note_windows w JOIN notes n ON n.id = w.note_id
         WHERE n.deleted_at IS NULL AND w.is_visible = 1
         ORDER BY n.created_at",
    )?;
    let rows = stmt.query_map([], |row| Ok((row.get::<_, String>("note_id")?, read_window(row)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// 내용을 저장하고 새 revision을 돌려준다. 내용이 같으면 아무것도 바꾸지 않는다.
pub fn save_content(conn: &Connection, id: &str, content: &str, now_ms: i64) -> Result<i64> {
    conn.execute(
        "UPDATE notes SET content = ?2, revision = revision + 1, updated_at = ?3
         WHERE id = ?1 AND deleted_at IS NULL AND content IS NOT ?2",
        params![id, content, now_ms],
    )?;
    current_revision(conn, id)
}

pub fn set_color(conn: &Connection, id: &str, color: &str, now_ms: i64) -> Result<i64> {
    if !COLORS.contains(&color) {
        return Err(Error::InvalidInput("색"));
    }
    conn.execute(
        "UPDATE notes SET color = ?2, revision = revision + 1, updated_at = ?3
         WHERE id = ?1 AND deleted_at IS NULL AND color IS NOT ?2",
        params![id, color, now_ms],
    )?;
    current_revision(conn, id)
}

fn current_revision(conn: &Connection, id: &str) -> Result<i64> {
    conn.query_row(
        "SELECT revision FROM notes WHERE id = ?1 AND deleted_at IS NULL",
        [id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or(Error::NoteNotFound)
}

/// 창 위치와 크기를 저장한다. `height`가 `None`이면 높이는 그대로 둔다(접힌 창).
/// 메모 수정이 아니므로 `updated_at`을 바꾸지 않는다.
pub fn update_bounds(
    conn: &Connection,
    id: &str,
    x: i32,
    y: i32,
    width: f64,
    height: Option<f64>,
) -> Result<()> {
    conn.execute(
        "UPDATE note_windows SET x = ?2, y = ?3, width = ?4, height = COALESCE(?5, height)
         WHERE note_id = ?1",
        params![id, x, y, width, height],
    )?;
    Ok(())
}

fn update_window_flag(conn: &Connection, id: &str, column: &str, value: bool) -> Result<()> {
    // column은 이 파일 안의 상수만 받는다.
    let sql = format!("UPDATE note_windows SET {column} = ?2 WHERE note_id = ?1");
    let changed = conn.execute(&sql, params![id, value])?;
    if changed == 0 {
        return Err(Error::NoteNotFound);
    }
    Ok(())
}

pub fn set_collapsed(conn: &Connection, id: &str, value: bool) -> Result<()> {
    update_window_flag(conn, id, "is_collapsed", value)
}

pub fn set_always_on_top(conn: &Connection, id: &str, value: bool) -> Result<()> {
    update_window_flag(conn, id, "always_on_top", value)
}

/// 메모를 숨긴다. 내용이 공백뿐이면 휴지통을 거치지 않고 지운다.
pub fn hide_note(conn: &mut Connection, id: &str) -> Result<HideOutcome> {
    let tx = conn.transaction()?;
    let content: String = tx
        .query_row(
            "SELECT content FROM notes WHERE id = ?1 AND deleted_at IS NULL",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(Error::NoteNotFound)?;
    let outcome = if content.trim().is_empty() {
        tx.execute("DELETE FROM notes WHERE id = ?1", [id])?;
        HideOutcome::Discarded
    } else {
        tx.execute("UPDATE note_windows SET is_visible = 0 WHERE note_id = ?1", [id])?;
        HideOutcome::Hidden
    };
    tx.commit()?;
    Ok(outcome)
}

/// 숨긴 메모를 모두 보이게 하고, 새로 보이게 된 메모의 id와 창 상태를 돌려준다.
pub fn show_all(conn: &mut Connection) -> Result<Vec<(String, WindowState)>> {
    let tx = conn.transaction()?;
    let ids: Vec<String> = {
        let mut stmt = tx.prepare(
            "SELECT w.note_id FROM note_windows w JOIN notes n ON n.id = w.note_id
             WHERE n.deleted_at IS NULL AND w.is_visible = 0",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for id in &ids {
        tx.execute("UPDATE note_windows SET is_visible = 1 WHERE note_id = ?1", [id])?;
    }
    tx.commit()?;
    let mut result = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(win) = get_window(conn, &id)? {
            result.push((id, win));
        }
    }
    Ok(result)
}

pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct TestDb {
        dir: tempfile::TempDir,
        conn: Connection,
    }

    impl TestDb {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let conn = open(&dir.path().join("memo.db"), &dir.path().join("backups"), 1).unwrap();
            TestDb { dir, conn }
        }
        fn backups(&self) -> Vec<PathBuf> {
            match std::fs::read_dir(self.dir.path().join("backups")) {
                Ok(rd) => rd.map(|e| e.unwrap().path()).collect(),
                Err(_) => vec![],
            }
        }
    }

    fn win() -> WindowState {
        WindowState {
            x: 100,
            y: 200,
            width: 260.0,
            height: 240.0,
            is_visible: true,
            is_collapsed: false,
            always_on_top: false,
        }
    }

    #[test]
    fn open_sets_pragmas_and_schema() {
        let db = TestDb::new();
        assert_eq!(schema_version(&db.conn).unwrap(), MIGRATIONS.len() as i64);
        let mode: String = db.conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        let sync: i64 = db.conn.query_row("PRAGMA synchronous", [], |r| r.get(0)).unwrap();
        assert_eq!(sync, 2, "synchronous=FULL");
        let fk: i64 = db.conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
        assert_eq!(fk, 1);
    }

    #[test]
    fn fresh_db_is_not_backed_up() {
        let db = TestDb::new();
        assert!(db.backups().is_empty());
    }

    #[test]
    fn reopening_keeps_data_and_does_not_migrate_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("memo.db");
        let backups = dir.path().join("backups");
        {
            let mut conn = open(&path, &backups, 1).unwrap();
            create_note(&mut conn, "a", 10, &win()).unwrap();
            save_content(&conn, "a", "장보기\n우유", 20).unwrap();
        }
        let conn = open(&path, &backups, 2).unwrap();
        assert_eq!(get_note(&conn, "a").unwrap().unwrap().content, "장보기\n우유");
        assert!(!backups.exists(), "마이그레이션이 없으면 백업도 없다");
    }

    #[test]
    fn refuses_db_from_newer_app() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("memo.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "user_version", 99).unwrap();
        }
        let err = open(&path, &dir.path().join("backups"), 1).unwrap_err();
        assert!(matches!(err, Error::DbTooNew { found: 99, .. }));
    }

    #[test]
    fn backs_up_existing_data_before_new_migration() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("memo.db");
        let backups = dir.path().join("backups");
        {
            let mut conn = open(&path, &backups, 1).unwrap();
            create_note(&mut conn, "a", 10, &win()).unwrap();
            save_content(&conn, "a", "지키기", 20).unwrap();
        }
        let mut conn = Connection::open(&path).unwrap();
        let mut next: Vec<&str> = MIGRATIONS.to_vec();
        next.push("ALTER TABLE notes ADD COLUMN extra TEXT;");
        migrate(&mut conn, &next, &backups, 777).unwrap();

        assert_eq!(schema_version(&conn).unwrap(), next.len() as i64);
        let files: Vec<_> = std::fs::read_dir(&backups).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(files.len(), 1);
        let backup = Connection::open(&files[0]).unwrap();
        let content: String = backup
            .query_row("SELECT content FROM notes WHERE id = 'a'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(content, "지키기");
        assert_eq!(schema_version(&backup).unwrap(), MIGRATIONS.len() as i64);
    }

    #[test]
    fn failed_migration_rolls_back_and_keeps_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("memo.db");
        let backups = dir.path().join("backups");
        {
            let mut conn = open(&path, &backups, 1).unwrap();
            create_note(&mut conn, "a", 10, &win()).unwrap();
        }
        let mut conn = Connection::open(&path).unwrap();
        let mut next: Vec<&str> = MIGRATIONS.to_vec();
        next.push("ALTER TABLE notes ADD COLUMN extra TEXT; THIS IS NOT SQL;");
        assert!(migrate(&mut conn, &next, &backups, 1).is_err());
        assert_eq!(schema_version(&conn).unwrap(), MIGRATIONS.len() as i64);
        assert!(get_note(&conn, "a").unwrap().is_some());
    }

    #[test]
    fn create_note_defaults() {
        let mut db = TestDb::new();
        let note = create_note(&mut db.conn, "a", 1000, &win()).unwrap();
        assert_eq!(note.content, "");
        assert_eq!(note.color, "yellow");
        assert_eq!(note.revision, 1);
        assert_eq!(note.created_at, 1000);
        assert_eq!(note.updated_at, 1000);
        assert_eq!(get_window(&db.conn, "a").unwrap().unwrap(), win());
    }

    #[test]
    fn save_content_bumps_revision_only_on_change() {
        let mut db = TestDb::new();
        create_note(&mut db.conn, "a", 1000, &win()).unwrap();

        assert_eq!(save_content(&db.conn, "a", "가", 2000).unwrap(), 2);
        assert_eq!(save_content(&db.conn, "a", "가", 3000).unwrap(), 2);
        let note = get_note(&db.conn, "a").unwrap().unwrap();
        assert_eq!(note.updated_at, 2000);

        assert_eq!(save_content(&db.conn, "a", "가나", 4000).unwrap(), 3);
        assert_eq!(get_note(&db.conn, "a").unwrap().unwrap().updated_at, 4000);
    }

    #[test]
    fn save_content_keeps_text_exactly() {
        let mut db = TestDb::new();
        create_note(&mut db.conn, "a", 1, &win()).unwrap();
        let text = "  첫 줄 \r\n\t둘째 줄 😀\n\n";
        save_content(&db.conn, "a", text, 2).unwrap();
        assert_eq!(get_note(&db.conn, "a").unwrap().unwrap().content, text);
    }

    #[test]
    fn save_content_on_missing_note_fails() {
        let db = TestDb::new();
        assert!(matches!(save_content(&db.conn, "none", "x", 1), Err(Error::NoteNotFound)));
    }

    #[test]
    fn set_color_validates_and_bumps_revision() {
        let mut db = TestDb::new();
        create_note(&mut db.conn, "a", 1, &win()).unwrap();
        assert_eq!(set_color(&db.conn, "a", "blue", 5).unwrap(), 2);
        assert_eq!(set_color(&db.conn, "a", "blue", 6).unwrap(), 2);
        assert!(set_color(&db.conn, "a", "red; DROP TABLE notes", 7).is_err());
        let note = get_note(&db.conn, "a").unwrap().unwrap();
        assert_eq!(note.color, "blue");
        assert_eq!(note.updated_at, 5);
    }

    #[test]
    fn moving_window_does_not_touch_updated_at() {
        let mut db = TestDb::new();
        create_note(&mut db.conn, "a", 1000, &win()).unwrap();
        update_bounds(&db.conn, "a", -50, 30, 300.5, Some(400.25)).unwrap();
        set_always_on_top(&db.conn, "a", true).unwrap();
        set_collapsed(&db.conn, "a", true).unwrap();

        let note = get_note(&db.conn, "a").unwrap().unwrap();
        assert_eq!((note.updated_at, note.revision), (1000, 1));
        let w = get_window(&db.conn, "a").unwrap().unwrap();
        assert_eq!((w.x, w.y, w.width, w.height), (-50, 30, 300.5, 400.25));
        assert!(w.always_on_top && w.is_collapsed);
    }

    #[test]
    fn update_bounds_without_height_keeps_expanded_height() {
        let mut db = TestDb::new();
        create_note(&mut db.conn, "a", 1, &win()).unwrap();
        update_bounds(&db.conn, "a", 1, 2, 300.0, None).unwrap();
        let w = get_window(&db.conn, "a").unwrap().unwrap();
        assert_eq!((w.x, w.y, w.width, w.height), (1, 2, 300.0, 240.0));
    }

    #[test]
    fn hide_keeps_note_with_content() {
        let mut db = TestDb::new();
        create_note(&mut db.conn, "a", 1, &win()).unwrap();
        save_content(&db.conn, "a", "남길 내용", 2).unwrap();

        assert_eq!(hide_note(&mut db.conn, "a").unwrap(), HideOutcome::Hidden);
        let note = get_note(&db.conn, "a").unwrap().unwrap();
        assert_eq!(note.content, "남길 내용");
        assert!(!get_window(&db.conn, "a").unwrap().unwrap().is_visible);
        assert!(list_visible(&db.conn).unwrap().is_empty());
    }

    #[test]
    fn hide_discards_blank_note_including_full_width_space() {
        let mut db = TestDb::new();
        for (id, text) in [("a", ""), ("b", " \n\t "), ("c", "\u{3000}")] {
            create_note(&mut db.conn, id, 1, &win()).unwrap();
            save_content(&db.conn, id, text, 2).unwrap();
            assert_eq!(hide_note(&mut db.conn, id).unwrap(), HideOutcome::Discarded, "{id}");
            assert!(get_note(&db.conn, id).unwrap().is_none());
            assert!(get_window(&db.conn, id).unwrap().is_none(), "창 상태도 함께 지운다");
        }
    }

    #[test]
    fn show_all_returns_only_hidden_notes() {
        let mut db = TestDb::new();
        for id in ["a", "b", "c"] {
            create_note(&mut db.conn, id, 1, &win()).unwrap();
            save_content(&db.conn, id, "내용", 2).unwrap();
        }
        hide_note(&mut db.conn, "a").unwrap();
        hide_note(&mut db.conn, "c").unwrap();

        let mut shown: Vec<String> = show_all(&mut db.conn).unwrap().into_iter().map(|(id, _)| id).collect();
        shown.sort();
        assert_eq!(shown, ["a", "c"]);
        assert_eq!(list_visible(&db.conn).unwrap().len(), 3);
        assert!(show_all(&mut db.conn).unwrap().is_empty());
    }

    #[test]
    fn trashed_notes_are_not_listed_or_shown() {
        let mut db = TestDb::new();
        create_note(&mut db.conn, "a", 1, &win()).unwrap();
        db.conn.execute("UPDATE notes SET deleted_at = 5 WHERE id = 'a'", []).unwrap();
        assert!(list_visible(&db.conn).unwrap().is_empty());
        assert!(get_note(&db.conn, "a").unwrap().is_none());
        assert!(save_content(&db.conn, "a", "x", 6).is_err());
    }

    #[test]
    fn settings_round_trip() {
        let db = TestDb::new();
        assert_eq!(get_setting(&db.conn, "k").unwrap(), None);
        set_setting(&db.conn, "k", "1").unwrap();
        set_setting(&db.conn, "k", "2").unwrap();
        assert_eq!(get_setting(&db.conn, "k").unwrap().as_deref(), Some("2"));
    }
}
