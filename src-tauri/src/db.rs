//! DB 연결, 마이그레이션, 쿼리. DB는 Rust에서만 읽고 쓴다.

use crate::backup;
use crate::error::{Error, Result};
use rusqlite::backup::{Backup, StepResult};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Transaction};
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

/// 복원할 수 있는 백업인지 확인한다. 열 수 있고, 망가지지 않았고, 이 앱이 읽을 수 있는 버전의
/// 토마토메모 DB여야 한다. 파일을 읽기만 한다.
/// WAL 파일의 내용을 DB 파일로 모두 옮기고 WAL 파일을 비운다. 앱을 끝낼 때 부른다.
/// 그러지 않아도 다음에 열 때 SQLite가 합치지만, 사용자가 DB 파일 하나만 복사해도 메모가 빠지지 않게 한다.
/// 다른 연결이 읽고 있어서 다 옮기지 못하면 `false`다. WAL은 그대로 남으므로 잃는 것은 없다.
pub fn checkpoint(conn: &Connection) -> Result<bool> {
    // wal_checkpoint는 (busy, WAL 페이지 수, 옮긴 페이지 수) 한 행을 돌려준다.
    let busy: i64 = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
    Ok(busy == 0)
}

pub fn check_backup(path: &Path) -> Result<()> {
    let src = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let check: String = src.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    if check != "ok" {
        return Err(Error::InvalidInput("백업 파일이 망가졌습니다"));
    }
    let version = schema_version(&src)?;
    let supported = MIGRATIONS.len() as i64;
    if version > supported {
        return Err(Error::DbTooNew { found: version, supported });
    }
    let has_notes: bool = src.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'notes'",
        [],
        |r| r.get(0),
    )?;
    if version == 0 || !has_notes {
        return Err(Error::InvalidInput("토마토메모 백업 파일이 아닙니다"));
    }
    Ok(())
}

/// 지금 DB를 백업 파일의 내용으로 바꾼다. 바꾸기 직전 상태는 `before`에 백업한다.
///
/// SQLite의 백업 기능으로 모든 페이지를 한 번에 옮긴다. 한 트랜잭션이어서 중간에 실패하면
/// 아무것도 바뀌지 않고, WAL 모드도 그대로 남는다. 옛 버전의 백업이면 마이그레이션까지 한다.
pub fn restore_from(
    conn: &mut Connection,
    source: &Path,
    before: &Path,
    backup_dir: &Path,
    now_ms: i64,
) -> Result<()> {
    // 지금 DB를 건드리기 전에 확인한다.
    check_backup(source)?;
    backup::vacuum_into(conn, before)?;
    let src = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    {
        let copy = Backup::new(&src, conn)?;
        // 음수는 "남은 페이지를 모두"다. 끝나지 않고 돌아오면 copy가 사라질 때 모두 취소된다.
        if copy.step(-1)? != StepResult::Done {
            return Err(Error::InvalidInput("백업 파일을 다른 곳에서 쓰고 있어 복원하지 못했습니다"));
        }
    }
    configure(conn)?;
    migrate(conn, MIGRATIONS, backup_dir, now_ms)?;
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
    // 표를 새로 만드는 마이그레이션(새 표 만들기, 옮기기, 옛 표 지우기, 이름 바꾸기)에서
    // 외래 키가 켜져 있으면 옛 표를 지울 때 창 상태처럼 연결된 행까지 함께 지워진다.
    // 마이그레이션 동안은 외래 키를 끄고, 단계마다 연결이 맞는지 확인한 뒤에만 저장한다.
    // 이 설정은 트랜잭션 안에서 바꿀 수 없어서 밖에서 바꾼다.
    let foreign_keys: bool = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
    conn.pragma_update(None, "foreign_keys", false)?;
    let result = apply_migrations(conn, migrations, current);
    conn.pragma_update(None, "foreign_keys", foreign_keys)?;
    result
}

fn apply_migrations(conn: &mut Connection, migrations: &[&str], from: i64) -> Result<()> {
    for (index, sql) in migrations.iter().enumerate().skip(from as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        // 저장하지 않고 돌아가면 tx가 사라지면서 이 단계가 모두 취소된다.
        if tx.prepare("PRAGMA foreign_key_check")?.exists([])? {
            return Err(Error::InvalidInput("마이그레이션 뒤 메모와 창 상태의 연결이 맞지 않습니다"));
        }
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

/// 새 메모의 색. 가장 최근에 만든 메모의 다음 색이다. 처음 만드는 메모는 노랑이다.
fn next_color(tx: &Transaction<'_>) -> Result<&'static str> {
    let last: Option<String> = tx
        .query_row(
            "SELECT color FROM notes ORDER BY created_at DESC, rowid DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(match last.and_then(|c| COLORS.iter().position(|&known| known == c)) {
        Some(i) => COLORS[(i + 1) % COLORS.len()],
        None => DEFAULT_COLOR,
    })
}

/// 새 메모를 만든다. 색은 순서대로 돌아간다(노랑, 초록, 분홍, 보라, 파랑, 회색).
pub fn create_note(conn: &mut Connection, id: &str, now_ms: i64, win: &WindowState) -> Result<Note> {
    let tx = conn.transaction()?;
    let color = next_color(&tx)?;
    tx.execute(
        "INSERT INTO notes (id, content, color, revision, created_at, updated_at)
         VALUES (?1, '', ?2, 1, ?3, ?3)",
        params![id, color, now_ms],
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

/// 휴지통에 없는 모든 메모. 만든 순서다. 내보낼 때 쓴다.
pub fn all_notes(conn: &Connection) -> Result<Vec<Note>> {
    let mut stmt = conn.prepare("SELECT * FROM notes WHERE deleted_at IS NULL ORDER BY created_at, rowid")?;
    let rows = stmt.query_map([], read_note)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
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
    let shown: Vec<(String, WindowState)> = {
        let mut stmt = tx.prepare(
            "SELECT w.* FROM note_windows w JOIN notes n ON n.id = w.note_id
             WHERE n.deleted_at IS NULL AND w.is_visible = 0
             ORDER BY n.created_at",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>("note_id")?, WindowState { is_visible: true, ..read_window(row)? }))
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    tx.execute(
        "UPDATE note_windows SET is_visible = 1
         WHERE is_visible = 0 AND note_id IN (SELECT id FROM notes WHERE deleted_at IS NULL)",
        [],
    )?;
    tx.commit()?;
    Ok(shown)
}

/// 휴지통에 들어간 지 이만큼 지난 메모는 앱을 시작할 때 영구 삭제한다.
pub const TRASH_RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// 목록에서 제목과 미리보기를 만들 때 읽는 앞부분의 길이(글자).
const SUMMARY_SOURCE_CHARS: i64 = 2000;
const PREVIEW_CHARS: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrashOutcome {
    Trashed,
    /// 내용이 공백뿐이라 휴지통을 거치지 않고 지웠다.
    Discarded,
}

/// 목록 창에 보여줄 메모 요약. 내용 전체는 보내지 않는다.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteSummary {
    pub id: String,
    pub color: String,
    pub title: String,
    pub preview: String,
    pub updated_at: i64,
    pub deleted_at: Option<i64>,
    pub is_visible: bool,
}

/// 줄 앞의 꾸밈 표시(`# `, `- `, `- [ ] `)를 뺀 글자. 화면의 `plainLine`과 같은 규칙이다.
pub fn plain_line(line: &str) -> &str {
    let line = line.trim();
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    let after_hashes = &line[hashes..];
    if (1..=3).contains(&hashes) && (after_hashes.is_empty() || after_hashes.starts_with([' ', '\t'])) {
        return after_hashes.trim_start();
    }
    if line == "-" || line == "*" {
        return "";
    }
    let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) else {
        return line;
    };
    let rest = rest.trim_start();
    for mark in ["[ ]", "[x]", "[X]"] {
        if let Some(text) = rest.strip_prefix(mark) {
            if text.is_empty() || text.starts_with([' ', '\t']) {
                return text.trim_start();
            }
        }
    }
    rest
}

/// 표시를 빼고도 글자가 남는 첫 줄이 제목이다. 없으면 "새 메모". 화면의 `titleOf`와 같은 규칙이다.
pub fn title_of(content: &str) -> String {
    content
        .split('\n')
        .map(plain_line)
        .find(|line| !line.is_empty())
        .unwrap_or("새 메모")
        .to_string()
}

/// 제목 줄 다음 내용을 한 줄로 줄인 미리보기. 줄 앞의 표시는 뺀다.
pub fn preview_of(content: &str) -> String {
    let mut lines = content.split('\n').map(plain_line).skip_while(|line| line.is_empty());
    lines.next(); // 제목 줄
    let mut preview = String::new();
    for word in lines.flat_map(str::split_whitespace) {
        if !preview.is_empty() {
            preview.push(' ');
        }
        preview.push_str(word);
        if preview.chars().count() >= PREVIEW_CHARS {
            break;
        }
    }
    preview.chars().take(PREVIEW_CHARS).collect()
}

/// LIKE 패턴에서 와일드카드로 쓰이는 글자를 그대로 찾도록 바꾼다.
fn like_pattern(query: &str) -> String {
    let mut escaped = String::with_capacity(query.len() + 2);
    escaped.push('%');
    for c in query.chars() {
        if matches!(c, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped.push('%');
    escaped
}

/// 목록. `trash`면 휴지통을 삭제일 최신순으로, 아니면 메모를 수정일 최신순으로 돌려준다.
/// `query`는 제목과 본문에서 찾는다. 영문 대소문자는 구분하지 않는다(SQLite LIKE).
pub fn list_notes(conn: &Connection, query: &str, trash: bool) -> Result<Vec<NoteSummary>> {
    let query = query.trim();
    let sql = format!(
        "SELECT n.id, n.color, substr(n.content, 1, {SUMMARY_SOURCE_CHARS}) AS head,
                n.updated_at, n.deleted_at, COALESCE(w.is_visible, 0) AS is_visible
         FROM notes n LEFT JOIN note_windows w ON w.note_id = n.id
         WHERE n.deleted_at IS {} NULL
           AND (?1 = '' OR n.content LIKE ?2 ESCAPE '\\')
         ORDER BY {} DESC, n.id DESC",
        if trash { "NOT" } else { "" },
        if trash { "n.deleted_at" } else { "n.updated_at" },
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(params![query, like_pattern(query)], |row| {
        let head: String = row.get("head")?;
        Ok(NoteSummary {
            id: row.get("id")?,
            color: row.get("color")?,
            title: title_of(&head),
            preview: preview_of(&head),
            updated_at: row.get("updated_at")?,
            deleted_at: row.get("deleted_at")?,
            is_visible: row.get("is_visible")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// 메모를 휴지통으로 보낸다. 내용이 공백뿐이면 휴지통을 거치지 않고 지운다.
/// 창 상태는 남겨서 복원할 때 같은 자리에 띄운다.
pub fn trash_note(conn: &mut Connection, id: &str, now_ms: i64) -> Result<TrashOutcome> {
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
        TrashOutcome::Discarded
    } else {
        tx.execute("UPDATE notes SET deleted_at = ?2 WHERE id = ?1", params![id, now_ms])?;
        TrashOutcome::Trashed
    };
    tx.commit()?;
    Ok(outcome)
}

/// 휴지통의 메모를 되살린다. 내용, 색, 창 상태는 그대로다.
/// 휴지통에 넣기 전에 보이던 메모면 창 상태를 돌려준다.
pub fn restore_note(conn: &Connection, id: &str) -> Result<Option<WindowState>> {
    let changed = conn.execute(
        "UPDATE notes SET deleted_at = NULL WHERE id = ?1 AND deleted_at IS NOT NULL",
        [id],
    )?;
    if changed == 0 {
        return Err(Error::NoteNotFound);
    }
    Ok(get_window(conn, id)?.filter(|w| w.is_visible))
}

/// 휴지통의 메모를 영구 삭제한다. 휴지통에 없는 메모는 지우지 않는다.
pub fn purge_note(conn: &Connection, id: &str) -> Result<()> {
    let changed = conn.execute(
        "DELETE FROM notes WHERE id = ?1 AND deleted_at IS NOT NULL",
        [id],
    )?;
    if changed == 0 {
        return Err(Error::NoteNotFound);
    }
    Ok(())
}

/// 휴지통에 있는 메모의 제목. 영구 삭제 확인 창에 쓴다.
pub fn trashed_title(conn: &Connection, id: &str) -> Result<Option<String>> {
    let content: Option<String> = conn
        .query_row(
            "SELECT substr(content, 1, ?2) FROM notes WHERE id = ?1 AND deleted_at IS NOT NULL",
            params![id, SUMMARY_SOURCE_CHARS],
            |r| r.get(0),
        )
        .optional()?;
    Ok(content.map(|c| title_of(&c)))
}

/// 휴지통에 들어간 지 30일이 지난 메모를 영구 삭제하고 지운 개수를 돌려준다.
pub fn purge_expired(conn: &Connection, now_ms: i64) -> Result<usize> {
    Ok(conn.execute(
        "DELETE FROM notes WHERE deleted_at IS NOT NULL AND deleted_at <= ?1",
        [now_ms - TRASH_RETENTION_MS],
    )?)
}

/// 숨긴 메모를 보이게 표시하고 창 상태를 돌려준다.
pub fn show_note(conn: &Connection, id: &str) -> Result<WindowState> {
    if get_note(conn, id)?.is_none() {
        return Err(Error::NoteNotFound);
    }
    conn.execute("UPDATE note_windows SET is_visible = 1 WHERE note_id = ?1", [id])?;
    get_window(conn, id)?.ok_or(Error::NoteNotFound)
}

/// 메모를 보는 방식. 포스트잇과 탭 창은 함께 열리지 않는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Sticky,
    Tabs,
}

const SETTING_VIEW_MODE: &str = "view_mode";
pub const SETTING_TABS_SELECTED: &str = "tabs_selected";
pub const SETTING_TABS_BOUNDS: &str = "tabs_bounds";

/// 저장된 보기 방식. 값이 없거나 알 수 없으면 포스트잇이다.
pub fn view_mode(conn: &Connection) -> Result<ViewMode> {
    Ok(match get_setting(conn, SETTING_VIEW_MODE)?.as_deref() {
        Some("tabs") => ViewMode::Tabs,
        _ => ViewMode::Sticky,
    })
}

pub fn set_view_mode(conn: &Connection, mode: ViewMode) -> Result<()> {
    let value = match mode {
        ViewMode::Sticky => "sticky",
        ViewMode::Tabs => "tabs",
    };
    set_setting(conn, SETTING_VIEW_MODE, value)
}

/// 탭 창의 탭 하나.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabSummary {
    pub id: String,
    pub color: String,
    pub title: String,
}

/// 탭 창의 탭들. 휴지통을 뺀 모든 메모를 만든 순서대로 돌려준다.
pub fn list_tabs(conn: &Connection) -> Result<Vec<TabSummary>> {
    let sql = format!(
        "SELECT id, color, substr(content, 1, {SUMMARY_SOURCE_CHARS}) AS head FROM notes
         WHERE deleted_at IS NULL ORDER BY created_at ASC, rowid ASC"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map([], |row| {
        let head: String = row.get("head")?;
        Ok(TabSummary { id: row.get("id")?, color: row.get("color")?, title: title_of(&head) })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// 휴지통 밖에서 내용이 공백뿐인 메모를 지우고 그 id를 돌려준다.
/// 탭 창을 닫거나 포스트잇으로 바꿀 때 쓴다. 공백 판단은 `hide_note`와 같다.
pub fn discard_blank_notes(conn: &mut Connection) -> Result<Vec<String>> {
    let tx = conn.transaction()?;
    let blank: Vec<String> = {
        let mut stmt = tx.prepare("SELECT id, content FROM notes WHERE deleted_at IS NULL")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut blank = vec![];
        for row in rows {
            let (id, content) = row?;
            if content.trim().is_empty() {
                blank.push(id);
            }
        }
        blank
    };
    for id in &blank {
        tx.execute("DELETE FROM notes WHERE id = ?1", [id])?;
    }
    tx.commit()?;
    Ok(blank)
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

    /// 외래 키를 켠 연결에서, 부모 표를 새로 만드는 마이그레이션.
    const FK_BASE: &str = "CREATE TABLE p (id TEXT PRIMARY KEY);
         CREATE TABLE c (pid TEXT NOT NULL REFERENCES p(id) ON DELETE CASCADE);
         INSERT INTO p VALUES ('a');
         INSERT INTO c VALUES ('a');";

    fn fk_conn() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = Connection::open(dir.path().join("fk.db")).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        migrate(&mut conn, &[FK_BASE], &dir.path().join("backups"), 1).unwrap();
        (dir, conn)
    }

    #[test]
    fn rebuilding_a_parent_table_keeps_linked_rows() {
        let (dir, mut conn) = fk_conn();
        let rebuild = "CREATE TABLE p_new (id TEXT PRIMARY KEY, extra TEXT);
             INSERT INTO p_new (id) SELECT id FROM p;
             DROP TABLE p;
             ALTER TABLE p_new RENAME TO p;";
        migrate(&mut conn, &[FK_BASE, rebuild], &dir.path().join("backups"), 2).unwrap();
        let linked: i64 = conn.query_row("SELECT count(*) FROM c", [], |r| r.get(0)).unwrap();
        assert_eq!(linked, 1, "옛 표를 지울 때 연결된 행이 함께 지워지면 안 된다");
        let on: bool = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
        assert!(on, "끝나면 외래 키를 다시 켠다");
    }

    #[test]
    fn migration_that_breaks_links_is_rolled_back() {
        let (dir, mut conn) = fk_conn();
        assert!(migrate(&mut conn, &[FK_BASE, "DELETE FROM p;"], &dir.path().join("backups"), 2).is_err());
        assert_eq!(schema_version(&conn).unwrap(), 1);
        let parents: i64 = conn.query_row("SELECT count(*) FROM p", [], |r| r.get(0)).unwrap();
        assert_eq!(parents, 1);
        let on: bool = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
        assert!(on, "실패해도 외래 키를 다시 켠다");
    }

    /// 메모 "a"와 설정 하나가 있는 DB를 백업한 파일.
    fn backup_with_note(db: &mut TestDb) -> PathBuf {
        create_note(&mut db.conn, "a", 10, &win()).unwrap();
        save_content(&db.conn, "a", "백업한 내용
- [ ] 우유", 20).unwrap();
        set_view_mode(&db.conn, ViewMode::Tabs).unwrap();
        let path = db.dir.path().join("backups").join("tomato-memo-2026-12-25-093005.db");
        backup::vacuum_into(&db.conn, &path).unwrap();
        path
    }

    fn contents(conn: &Connection) -> Vec<(String, String)> {
        let mut stmt = conn.prepare("SELECT id, content FROM notes ORDER BY id").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect()
    }

    #[test]
    fn restore_brings_back_everything_and_keeps_the_state_before() {
        let mut db = TestDb::new();
        let source = backup_with_note(&mut db);
        // 백업한 뒤에 바뀐 것들.
        save_content(&db.conn, "a", "나중에 고친 내용", 30).unwrap();
        create_note(&mut db.conn, "b", 40, &win()).unwrap();
        hide_note(&mut db.conn, "a").unwrap();
        set_view_mode(&db.conn, ViewMode::Sticky).unwrap();
        let after_changes = contents(&db.conn);

        let before = db.dir.path().join("backups").join("before-restore-1.db");
        restore_from(&mut db.conn, &source, &before, &db.dir.path().join("backups"), 50).unwrap();

        assert_eq!(contents(&db.conn), vec![("a".to_string(), "백업한 내용
- [ ] 우유".to_string())]);
        assert!(get_window(&db.conn, "a").unwrap().unwrap().is_visible, "창 상태도 그때로 돌아온다");
        assert_eq!(view_mode(&db.conn).unwrap(), ViewMode::Tabs, "설정도 그때로 돌아온다");
        let mode: String = db.conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        let on: bool = db.conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
        assert!(on);

        // 다른 연결에서도 복원한 내용이 보인다.
        let other = Connection::open(db.dir.path().join("memo.db")).unwrap();
        assert_eq!(contents(&other), contents(&db.conn));

        // 복원 직전 상태로 다시 되돌릴 수 있다.
        let before_again = db.dir.path().join("backups").join("before-restore-2.db");
        restore_from(&mut db.conn, &before, &before_again, &db.dir.path().join("backups"), 60).unwrap();
        assert_eq!(contents(&db.conn), after_changes);
        assert_eq!(view_mode(&db.conn).unwrap(), ViewMode::Sticky);
    }

    #[test]
    fn checkpoint_leaves_everything_in_the_db_file() {
        let mut db = TestDb::new();
        create_note(&mut db.conn, "a", 10, &win()).unwrap();
        save_content(&db.conn, "a", "끄기 직전에 쓴 글", 20).unwrap();
        let wal = db.dir.path().join("memo.db-wal");
        assert!(std::fs::metadata(&wal).unwrap().len() > 0);

        assert!(checkpoint(&db.conn).unwrap());
        assert_eq!(std::fs::metadata(&wal).unwrap().len(), 0);

        // DB 파일 하나만 다른 곳에 복사해도 방금 쓴 글이 들어 있다.
        let copy = db.dir.path().join("copy.db");
        std::fs::copy(db.dir.path().join("memo.db"), &copy).unwrap();
        let other = Connection::open(&copy).unwrap();
        let content: String = other.query_row("SELECT content FROM notes WHERE id = 'a'", [], |r| r.get(0)).unwrap();
        assert_eq!(content, "끄기 직전에 쓴 글");

        // 끝낸 뒤에도 연결은 그대로 쓸 수 있다.
        save_content(&db.conn, "a", "다시 고침", 30).unwrap();
        assert_eq!(get_note(&db.conn, "a").unwrap().unwrap().content, "다시 고침");
    }

    #[test]
    fn restored_db_keeps_working() {
        let mut db = TestDb::new();
        let source = backup_with_note(&mut db);
        let before = db.dir.path().join("backups").join("before-restore-1.db");
        restore_from(&mut db.conn, &source, &before, &db.dir.path().join("backups"), 50).unwrap();
        save_content(&db.conn, "a", "복원한 뒤 고침", 60).unwrap();
        create_note(&mut db.conn, "c", 70, &win()).unwrap();
        save_content(&db.conn, "c", "버릴 메모", 75).unwrap();
        trash_note(&mut db.conn, "c", 80).unwrap();
        assert_eq!(get_note(&db.conn, "a").unwrap().unwrap().content, "복원한 뒤 고침");
        // 외래 키가 켜져 있어서 영구 삭제하면 창 상태도 함께 지워진다.
        purge_note(&db.conn, "c").unwrap();
        assert!(get_window(&db.conn, "c").unwrap().is_none());
    }

    #[test]
    fn bad_backups_are_refused_without_touching_anything() {
        let mut db = TestDb::new();
        create_note(&mut db.conn, "a", 10, &win()).unwrap();
        save_content(&db.conn, "a", "지금 내용", 20).unwrap();
        let backups = db.dir.path().join("backups");
        std::fs::create_dir_all(&backups).unwrap();

        let not_db = backups.join("tomato-memo-2026-12-25-000001.db");
        std::fs::write(&not_db, "이건 DB가 아니다".repeat(300)).unwrap();
        let other_app = backups.join("tomato-memo-2026-12-25-000002.db");
        Connection::open(&other_app).unwrap().execute_batch("CREATE TABLE t(v); PRAGMA user_version = 1;").unwrap();
        let too_new = backups.join("tomato-memo-2026-12-25-000003.db");
        backup::vacuum_into(&db.conn, &too_new).unwrap();
        Connection::open(&too_new).unwrap().pragma_update(None, "user_version", 99).unwrap();
        let empty = backups.join("tomato-memo-2026-12-25-000004.db");
        Connection::open(&empty).unwrap().execute_batch("CREATE TABLE t(v);").unwrap();

        for bad in [&not_db, &other_app, &too_new, &empty, &backups.join("없는 파일.db")] {
            let before = backups.join("before-restore-x.db");
            assert!(restore_from(&mut db.conn, bad, &before, &backups, 30).is_err(), "{}", bad.display());
            assert!(!before.exists(), "거부하면 복원 직전 백업도 만들지 않는다");
            assert_eq!(get_note(&db.conn, "a").unwrap().unwrap().content, "지금 내용");
        }
        assert!(matches!(check_backup(&too_new), Err(Error::DbTooNew { found: 99, .. })));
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
    fn view_mode_defaults_to_sticky_and_round_trips() {
        let db = TestDb::new();
        assert_eq!(view_mode(&db.conn).unwrap(), ViewMode::Sticky);
        set_view_mode(&db.conn, ViewMode::Tabs).unwrap();
        assert_eq!(view_mode(&db.conn).unwrap(), ViewMode::Tabs);
        set_setting(&db.conn, SETTING_VIEW_MODE, "unknown").unwrap();
        assert_eq!(view_mode(&db.conn).unwrap(), ViewMode::Sticky);
    }

    #[test]
    fn tabs_are_in_creation_order_without_trash() {
        let mut db = TestDb::new();
        create_note(&mut db.conn, "b", 20, &win()).unwrap();
        create_note(&mut db.conn, "a", 10, &win()).unwrap();
        create_note(&mut db.conn, "c", 30, &win()).unwrap();
        save_content(&db.conn, "a", "\n  첫 메모\n본문", 40).unwrap();
        save_content(&db.conn, "c", "버릴 메모", 41).unwrap();
        trash_note(&mut db.conn, "c", 42).unwrap();
        let tabs = list_tabs(&db.conn).unwrap();
        let ids: Vec<&str> = tabs.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(tabs[0].title, "첫 메모");
        assert_eq!(tabs[1].title, "새 메모");
    }

    #[test]
    fn discard_blank_notes_keeps_notes_with_content_and_trash() {
        let mut db = TestDb::new();
        for id in ["empty", "spaces", "kept", "trashed"] {
            create_note(&mut db.conn, id, 1, &win()).unwrap();
        }
        save_content(&db.conn, "spaces", " \n\t\u{3000} ", 2).unwrap();
        save_content(&db.conn, "kept", "  내용  ", 2).unwrap();
        save_content(&db.conn, "trashed", "지운 메모", 2).unwrap();
        trash_note(&mut db.conn, "trashed", 3).unwrap();

        let mut discarded = discard_blank_notes(&mut db.conn).unwrap();
        discarded.sort();
        assert_eq!(discarded, ["empty", "spaces"]);
        assert!(get_note(&db.conn, "kept").unwrap().is_some());
        assert!(get_window(&db.conn, "empty").unwrap().is_none());
        assert_eq!(list_notes(&db.conn, "", true).unwrap().len(), 1);
    }

    #[test]
    fn new_notes_cycle_through_colors() {
        let mut db = TestDb::new();
        let colors: Vec<String> = (0..8)
            .map(|i| create_note(&mut db.conn, &format!("n{i}"), 100 + i, &win()).unwrap().color)
            .collect();
        assert_eq!(
            colors,
            ["yellow", "green", "pink", "purple", "blue", "gray", "yellow", "green"]
        );
    }

    #[test]
    fn next_color_follows_last_created_even_if_recolored_or_trashed() {
        let mut db = TestDb::new();
        create_note(&mut db.conn, "a", 1, &win()).unwrap();
        set_color(&db.conn, "a", "blue", 2).unwrap();
        save_content(&db.conn, "a", "내용", 3).unwrap();
        trash_note(&mut db.conn, "a", 4).unwrap();
        assert_eq!(create_note(&mut db.conn, "b", 5, &win()).unwrap().color, "gray");
    }

    #[test]
    fn create_note_keeps_always_on_top_from_window_state() {
        let mut db = TestDb::new();
        let pinned = WindowState { always_on_top: true, ..win() };
        create_note(&mut db.conn, "a", 1, &pinned).unwrap();
        assert!(get_window(&db.conn, "a").unwrap().unwrap().always_on_top);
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

    fn note_with(db: &mut TestDb, id: &str, content: &str, updated_at: i64) {
        create_note(&mut db.conn, id, 1, &win()).unwrap();
        save_content(&db.conn, id, content, updated_at).unwrap();
    }

    fn ids(list: &[NoteSummary]) -> Vec<&str> {
        list.iter().map(|n| n.id.as_str()).collect()
    }

    #[test]
    fn title_and_preview() {
        assert_eq!(title_of(""), "새 메모");
        assert_eq!(title_of(" \n\t\n"), "새 메모");
        assert_eq!(title_of("\n  장보기  \r\n우유"), "장보기");
        assert_eq!(preview_of("\n장보기\r\n우유,  달걀\n\n  빵 "), "우유, 달걀 빵");
        assert_eq!(preview_of("제목만"), "");
        let long = format!("제목\n{}", "가".repeat(500));
        assert_eq!(preview_of(&long).chars().count(), PREVIEW_CHARS);
    }

    #[test]
    fn title_and_preview_drop_line_markers() {
        assert_eq!(title_of("# 오늘 할 일\n- [ ] 우유"), "오늘 할 일");
        assert_eq!(title_of("- [ ]\n- [x] 은행 가기"), "은행 가기");
        assert_eq!(title_of("  * 점 목록"), "점 목록");
        assert_eq!(title_of("#\n#해시태그"), "#해시태그");
        assert_eq!(title_of("#### 네 개"), "#### 네 개");
        assert_eq!(title_of("-붙여 쓴 줄"), "-붙여 쓴 줄");
        assert_eq!(title_of("- [y] 아님"), "[y] 아님");
        assert_eq!(title_of("- [x]붙음"), "[x]붙음");
        assert_eq!(title_of("- \n- [ ] "), "새 메모");
        assert_eq!(preview_of("# 할 일\n- [ ] 우유\r\n  - [x] 달걀\n* 빵"), "우유 달걀 빵");
    }

    #[test]
    fn list_orders_by_updated_at_and_excludes_trash() {
        let mut db = TestDb::new();
        note_with(&mut db, "old", "오래된", 100);
        note_with(&mut db, "new", "새로운", 300);
        note_with(&mut db, "mid", "중간", 200);
        note_with(&mut db, "gone", "지운", 400);
        trash_note(&mut db.conn, "gone", 500).unwrap();

        let list = list_notes(&db.conn, "", false).unwrap();
        assert_eq!(ids(&list), ["new", "mid", "old"]);
        assert_eq!(list[0].title, "새로운");
        assert!(list[0].is_visible);
        assert_eq!(ids(&list_notes(&db.conn, "", true).unwrap()), ["gone"]);
    }

    #[test]
    fn search_matches_title_and_body_ignoring_english_case() {
        let mut db = TestDb::new();
        note_with(&mut db, "a", "Shopping\n우유와 Milk", 1);
        note_with(&mut db, "b", "회의록\n다음 주 월요일", 2);
        note_with(&mut db, "c", "100% 완료_보고", 3);

        assert_eq!(ids(&list_notes(&db.conn, "milk", false).unwrap()), ["a"]);
        assert_eq!(ids(&list_notes(&db.conn, "SHOP", false).unwrap()), ["a"]);
        assert_eq!(ids(&list_notes(&db.conn, "월요일", false).unwrap()), ["b"]);
        assert_eq!(ids(&list_notes(&db.conn, "  회의  ", false).unwrap()), ["b"]);
        assert_eq!(ids(&list_notes(&db.conn, "%", false).unwrap()), ["c"], "%는 글자로 찾는다");
        assert_eq!(ids(&list_notes(&db.conn, "_", false).unwrap()), ["c"], "_는 글자로 찾는다");
        assert!(list_notes(&db.conn, "없는말", false).unwrap().is_empty());
    }

    #[test]
    fn search_finds_text_beyond_summary_head() {
        let mut db = TestDb::new();
        let content = format!("제목\n{}끝에있는말", "가".repeat(5000));
        note_with(&mut db, "a", &content, 1);
        assert_eq!(ids(&list_notes(&db.conn, "끝에있는말", false).unwrap()), ["a"]);
    }

    #[test]
    fn search_in_trash_only_returns_trash() {
        let mut db = TestDb::new();
        note_with(&mut db, "a", "사과", 1);
        note_with(&mut db, "b", "사과 파이", 2);
        trash_note(&mut db.conn, "b", 3).unwrap();
        assert_eq!(ids(&list_notes(&db.conn, "사과", true).unwrap()), ["b"]);
        assert_eq!(ids(&list_notes(&db.conn, "사과", false).unwrap()), ["a"]);
    }

    #[test]
    fn trash_and_restore_keep_content_color_and_position() {
        let mut db = TestDb::new();
        note_with(&mut db, "a", "지켜야 할 내용", 10);
        set_color(&db.conn, "a", "purple", 20).unwrap();
        update_bounds(&db.conn, "a", -300, 450, 333.0, Some(222.0)).unwrap();
        let before_note = get_note(&db.conn, "a").unwrap().unwrap();
        let before_win = get_window(&db.conn, "a").unwrap().unwrap();

        assert_eq!(trash_note(&mut db.conn, "a", 1000).unwrap(), TrashOutcome::Trashed);
        assert!(get_note(&db.conn, "a").unwrap().is_none());
        assert!(list_visible(&db.conn).unwrap().is_empty(), "휴지통 메모는 시작할 때 띄우지 않는다");
        let trashed = &list_notes(&db.conn, "", true).unwrap()[0];
        assert_eq!(trashed.deleted_at, Some(1000));

        let reopened = restore_note(&db.conn, "a").unwrap();
        assert_eq!(reopened, Some(before_win), "보이던 메모는 같은 자리에 다시 띄운다");
        assert_eq!(get_note(&db.conn, "a").unwrap().unwrap(), before_note);
        assert_eq!(get_window(&db.conn, "a").unwrap().unwrap(), before_win);
    }

    #[test]
    fn restoring_hidden_note_does_not_reopen_it() {
        let mut db = TestDb::new();
        note_with(&mut db, "a", "숨긴 메모", 1);
        hide_note(&mut db.conn, "a").unwrap();
        trash_note(&mut db.conn, "a", 2).unwrap();
        assert_eq!(restore_note(&db.conn, "a").unwrap(), None);
        assert!(get_note(&db.conn, "a").unwrap().is_some());
    }

    #[test]
    fn all_notes_leaves_out_the_trash() {
        let mut db = TestDb::new();
        create_note(&mut db.conn, "a", 1, &win()).unwrap();
        create_note(&mut db.conn, "b", 2, &win()).unwrap();
        create_note(&mut db.conn, "c", 3, &win()).unwrap();
        save_content(&db.conn, "b", "버릴 것", 4).unwrap();
        trash_note(&mut db.conn, "b", 5).unwrap();
        let ids: Vec<String> = all_notes(&db.conn).unwrap().into_iter().map(|n| n.id).collect();
        assert_eq!(ids, vec!["a", "c"]);
    }

    #[test]
    fn trash_discards_blank_note() {
        let mut db = TestDb::new();
        note_with(&mut db, "a", " \n ", 1);
        assert_eq!(trash_note(&mut db.conn, "a", 2).unwrap(), TrashOutcome::Discarded);
        assert!(list_notes(&db.conn, "", true).unwrap().is_empty());
        assert!(get_window(&db.conn, "a").unwrap().is_none());
    }

    #[test]
    fn restore_and_purge_only_touch_trash() {
        let mut db = TestDb::new();
        note_with(&mut db, "live", "살아있는 메모", 1);
        assert!(matches!(restore_note(&db.conn, "live"), Err(Error::NoteNotFound)));
        assert!(matches!(purge_note(&db.conn, "live"), Err(Error::NoteNotFound)));
        assert!(get_note(&db.conn, "live").unwrap().is_some(), "휴지통에 없는 메모는 영구 삭제하지 않는다");
    }

    #[test]
    fn purge_removes_note_and_window() {
        let mut db = TestDb::new();
        note_with(&mut db, "a", "지울 메모", 1);
        trash_note(&mut db.conn, "a", 2).unwrap();
        purge_note(&db.conn, "a").unwrap();
        assert!(list_notes(&db.conn, "", true).unwrap().is_empty());
        assert!(get_window(&db.conn, "a").unwrap().is_none());
    }

    #[test]
    fn purge_expired_keeps_recent_trash_and_live_notes() {
        let mut db = TestDb::new();
        let now = 100 * TRASH_RETENTION_MS;
        note_with(&mut db, "live", "오래됐지만 휴지통 아님", 1);
        note_with(&mut db, "old", "31일 전", 1);
        note_with(&mut db, "edge", "딱 30일 전", 1);
        note_with(&mut db, "recent", "29일 전", 1);
        let day = 24 * 60 * 60 * 1000;
        trash_note(&mut db.conn, "old", now - 31 * day).unwrap();
        trash_note(&mut db.conn, "edge", now - 30 * day).unwrap();
        trash_note(&mut db.conn, "recent", now - 29 * day).unwrap();

        assert_eq!(purge_expired(&db.conn, now).unwrap(), 2);
        assert_eq!(ids(&list_notes(&db.conn, "", true).unwrap()), ["recent"]);
        assert_eq!(ids(&list_notes(&db.conn, "", false).unwrap()), ["live"]);
    }

    #[test]
    fn show_note_marks_hidden_note_visible() {
        let mut db = TestDb::new();
        note_with(&mut db, "a", "다시 띄울 메모", 1);
        hide_note(&mut db.conn, "a").unwrap();
        assert!(show_note(&db.conn, "a").unwrap().is_visible);
        assert_eq!(list_visible(&db.conn).unwrap().len(), 1);
        trash_note(&mut db.conn, "a", 2).unwrap();
        assert!(show_note(&db.conn, "a").is_err(), "휴지통 메모는 띄우지 않는다");
    }

    #[test]
    fn search_over_1000_notes_is_fast() {
        let mut db = TestDb::new();
        for i in 0..1000 {
            let body = format!("메모 {i}\n{}", "장보기 우유 달걀 회의록 ".repeat(40));
            note_with(&mut db, &format!("n{i:04}"), &body, i);
        }
        let started = std::time::Instant::now();
        for query in ["", "우유", "메모 99", "없는말", "MILK"] {
            list_notes(&db.conn, query, false).unwrap();
        }
        let per_query = started.elapsed() / 5;
        // 디버그 빌드 기준. 입력할 때마다 부르므로 한 번에 50ms를 넘지 않아야 한다.
        assert!(per_query.as_millis() < 50, "검색 1회 {per_query:?}");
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
