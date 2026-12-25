//! 백업. 마이그레이션 직전 백업과 하루 한 번 자동 백업.
//!
//! 자동 백업은 앱을 시작할 때, 그리고 날짜가 바뀐 뒤 처음 저장할 때 만든다.
//! 파일 이름은 `tomato-memo-2026-12-25-183012.db`처럼 만든 시각(이 컴퓨터의 시간)이다.
//! 이 이름의 파일만 세고 지운다. 마이그레이션 직전 백업이나 사용자가 넣은 파일은 건드리지 않는다.
//!
//! 복원하기 직전 상태는 `before-restore-…` 이름으로 따로 둔다. 14개 제한에 넣지 않는다.

use crate::error::{Error, Result};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

/// 자동 백업 파일 이름의 앞부분.
const PREFIX: &str = "tomato-memo-";
/// 복원 직전 백업 파일 이름의 앞부분.
const BEFORE_RESTORE_PREFIX: &str = "before-restore-";
/// 마이그레이션 직전 백업 파일 이름의 앞부분. db::migrate가 만든다.
const BEFORE_MIGRATION_PREFIX: &str = "before-migration-";
const EXTENSION: &str = ".db";
/// 남겨 두는 자동 백업 개수.
pub const KEEP: usize = 14;

/// 열린 DB를 `dest`에 일관된 상태로 복사한다.
/// WAL을 쓰는 DB 파일을 그냥 복사하면 최근 변경이 빠질 수 있어 `VACUUM INTO`를 쓴다.
pub fn vacuum_into(conn: &Connection, dest: &Path) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if dest.exists() {
        return Err(Error::InvalidInput("백업 파일이 이미 있습니다"));
    }
    let dest = dest.to_string_lossy();
    conn.execute("VACUUM INTO ?1", [dest.as_ref()])?;
    Ok(())
}

/// 이 컴퓨터 시간대의 날짜와 시각. 백업 파일 이름과 "하루 한 번"을 정하는 데 쓴다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl LocalTime {
    /// 시간대를 모를 때 쓰는 협정 세계시. `unix_ms`는 1970년부터 센 밀리초다.
    pub fn utc(unix_ms: i64) -> LocalTime {
        let secs = unix_ms.div_euclid(1000);
        let days = secs.div_euclid(86_400);
        let in_day = secs.rem_euclid(86_400);
        // 날 수를 그레고리력 날짜로 바꾼다 (Howard Hinnant의 civil_from_days).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        LocalTime {
            year: year as u16,
            month: month as u8,
            day: day as u8,
            hour: (in_day / 3600) as u8,
            minute: (in_day / 60 % 60) as u8,
            second: (in_day % 60) as u8,
        }
    }

    /// "2026-12-25"
    pub fn day_key(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// "2026-12-25-183012"
    fn stamp(&self) -> String {
        format!("{}-{:02}{:02}{:02}", self.day_key(), self.hour, self.minute, self.second)
    }

    fn file_name(&self) -> String {
        format!("{PREFIX}{}{EXTENSION}", self.stamp())
    }
}

/// 자동 백업 파일 이름이면 그 날짜("2026-12-25")를 돌려준다.
fn backup_day(file_name: &str) -> Option<&str> {
    let stamp = file_name.strip_prefix(PREFIX)?.strip_suffix(EXTENSION)?;
    // "2026-12-25-183012"
    let bytes = stamp.as_bytes();
    let shape_ok = bytes.len() == 17
        && bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 | 10 => *b == b'-',
            _ => b.is_ascii_digit(),
        });
    shape_ok.then(|| &stamp[..10])
}

fn day_of(path: &Path) -> Option<&str> {
    path.file_name().and_then(|n| n.to_str()).and_then(backup_day)
}

/// 자동 백업 파일. 오래된 것부터. 폴더가 없으면 비어 있다.
pub fn list(dir: &Path) -> Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .map(|entry| entry.path())
        .filter(|path| day_of(path).is_some())
        .collect();
    // 이름이 만든 시각이라 이름 순서가 곧 시간 순서다.
    files.sort();
    Ok(files)
}

/// 백업을 만들고 오래된 자동 백업을 지운다. 만든 파일의 경로를 돌려준다.
pub fn create(conn: &Connection, dir: &Path, now: LocalTime) -> Result<PathBuf> {
    let dest = dir.join(now.file_name());
    if dest.exists() {
        // 같은 초에 이미 만들었다.
        return Ok(dest);
    }
    // 다 쓴 뒤에 이름을 바꾼다. 쓰다가 꺼져도 반쯤 쓴 파일이 백업으로 보이지 않는다.
    let partial = dir.join(format!("{}.partial", now.file_name()));
    if partial.exists() {
        std::fs::remove_file(&partial)?;
    }
    vacuum_into(conn, &partial)?;
    if let Err(e) = std::fs::rename(&partial, &dest) {
        let _ = std::fs::remove_file(&partial);
        return Err(e.into());
    }
    prune(dir, KEEP);
    Ok(dest)
}

/// 자동 백업을 `keep`개만 남기고 오래된 것부터 지운다.
fn prune(dir: &Path, keep: usize) {
    let files = match list(dir) {
        Ok(files) => files,
        Err(e) => {
            eprintln!("오래된 백업을 정리하지 못했습니다: {e}");
            return;
        }
    };
    let extra = files.len().saturating_sub(keep);
    for old in &files[..extra] {
        if let Err(e) = std::fs::remove_file(old) {
            eprintln!("오래된 백업을 지우지 못했습니다 ({}): {e}", old.display());
        }
    }
}

/// 복원하기 직전 상태를 둘 파일. 같은 초에 이미 있으면 뒤에 번호를 붙인다.
pub fn before_restore_path(dir: &Path, now: LocalTime) -> PathBuf {
    let stamp = now.stamp();
    let mut path = dir.join(format!("{BEFORE_RESTORE_PREFIX}{stamp}{EXTENSION}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{BEFORE_RESTORE_PREFIX}{stamp}-{n}{EXTENSION}"));
        n += 1;
    }
    path
}

/// 백업의 종류.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// 하루 한 번 자동 백업.
    Daily,
    /// 복원하기 직전 상태.
    BeforeRestore,
    /// 마이그레이션하기 직전 상태.
    BeforeMigration,
}

fn kind_of(file_name: &str) -> Option<Kind> {
    if backup_day(file_name).is_some() {
        Some(Kind::Daily)
    } else if !file_name.ends_with(EXTENSION) {
        None
    } else if file_name.starts_with(BEFORE_RESTORE_PREFIX) {
        Some(Kind::BeforeRestore)
    } else if file_name.starts_with(BEFORE_MIGRATION_PREFIX) {
        Some(Kind::BeforeMigration)
    } else {
        None
    }
}

/// 복원할 수 있는 백업 파일 하나.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFile {
    pub name: String,
    pub kind: Kind,
    /// 파일을 만든 때(밀리초).
    pub created_at: i64,
    pub size: u64,
}

/// 복원할 수 있는 백업. 최근 것부터. 폴더가 없으면 비어 있다.
pub fn restorable(dir: &Path) -> Result<Vec<BackupFile>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    let mut files: Vec<BackupFile> = entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_string();
            let kind = kind_of(&name)?;
            let meta = entry.metadata().ok().filter(|m| m.is_file())?;
            // 만든 때를 알 수 없으면 고친 때를 쓴다. 백업 파일은 만든 뒤 고치지 않는다.
            let time = meta.created().or_else(|_| meta.modified()).ok()?;
            let created_at = time.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
            Some(BackupFile { name, kind, created_at, size: meta.len() })
        })
        .collect();
    files.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.name.cmp(&a.name)));
    Ok(files)
}

/// 화면에서 고른 백업 이름을 백업 폴더 안의 경로로 바꾼다. 백업 폴더 밖이나 백업이 아닌 파일은 거부한다.
pub fn resolve(dir: &Path, name: &str) -> Result<PathBuf> {
    let plain = !name.is_empty() && !name.contains(['/', '\\', ':']) && name != "." && name != "..";
    if !plain || kind_of(name).is_none() {
        return Err(Error::InvalidInput("백업 파일 이름이 아닙니다"));
    }
    let path = dir.join(name);
    if !path.is_file() {
        return Err(Error::InvalidInput("백업 파일이 없습니다"));
    }
    Ok(path)
}

/// 자동 백업을 했는지.
#[derive(Debug, PartialEq, Eq)]
pub enum Daily {
    /// 새로 만들었다.
    Created(PathBuf),
    /// 오늘 것이 이미 있다.
    AlreadyDone,
    /// 메모가 하나도 없어서 만들지 않았다. 메모가 생기면 다시 확인한다.
    NothingToSave,
}

/// 오늘 자동 백업이 없으면 만든다.
pub fn daily(conn: &Connection, dir: &Path, now: LocalTime) -> Result<Daily> {
    let today = now.day_key();
    if list(dir)?.iter().any(|p| day_of(p) == Some(today.as_str())) {
        return Ok(Daily::AlreadyDone);
    }
    let notes: i64 = conn.query_row("SELECT count(*) FROM notes", [], |r| r.get(0))?;
    if notes == 0 {
        return Ok(Daily::NothingToSave);
    }
    Ok(Daily::Created(create(conn, dir, now)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u8, hour: u8) -> LocalTime {
        LocalTime { year: 2026, month: 12, day, hour, minute: 30, second: 5 }
    }

    /// 메모 하나가 있는 DB.
    fn note_db(dir: &Path) -> Connection {
        let conn = Connection::open(dir.join("memo.db")).unwrap();
        conn.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(())).unwrap();
        conn.execute_batch("CREATE TABLE notes(id TEXT, content TEXT); INSERT INTO notes VALUES ('a', '장보기');")
            .unwrap();
        conn
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn vacuum_into_copies_committed_data() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("a.db")).unwrap();
        conn.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(())).unwrap();
        conn.execute_batch("CREATE TABLE t(v TEXT); INSERT INTO t VALUES ('안녕');")
            .unwrap();

        let dest = dir.path().join("backups").join("b.db");
        vacuum_into(&conn, &dest).unwrap();

        let copy = Connection::open(&dest).unwrap();
        let v: String = copy.query_row("SELECT v FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(v, "안녕");
    }

    #[test]
    fn vacuum_into_refuses_to_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("a.db")).unwrap();
        conn.execute_batch("CREATE TABLE t(v TEXT);").unwrap();
        let dest = dir.path().join("b.db");
        std::fs::write(&dest, b"keep").unwrap();

        assert!(vacuum_into(&conn, &dest).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"keep");
    }

    #[test]
    fn utc_dates() {
        assert_eq!(LocalTime::utc(0), LocalTime { year: 1970, month: 1, day: 1, hour: 0, minute: 0, second: 0 });
        // 2026-12-25 09:30:05 UTC
        assert_eq!(LocalTime::utc(1_798_191_005_000), at(25, 9));
        // 윤년의 2월 29일 23:59:59
        assert_eq!(
            LocalTime::utc(1_709_251_199_000),
            LocalTime { year: 2024, month: 2, day: 29, hour: 23, minute: 59, second: 59 }
        );
    }

    #[test]
    fn only_backup_names_are_recognized() {
        assert_eq!(backup_day("tomato-memo-2026-12-25-093005.db"), Some("2026-12-25"));
        assert_eq!(backup_day(&at(25, 9).file_name()), Some("2026-12-25"));
        for other in [
            "before-migration-v1-to-v2-777.db",
            "tomato-memo-2026-12-25-093005.db.partial",
            "tomato-memo-2026-12-25.db",
            "tomato-memo-2026-12-25-0930xx.db",
            "tomato-memo.db",
            "내 백업.db",
        ] {
            assert_eq!(backup_day(other), None, "{other}");
        }
    }

    #[test]
    fn daily_backup_once_a_day_with_the_data() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("backups");
        let conn = note_db(dir.path());

        let Daily::Created(first) = daily(&conn, &backups, at(25, 9)).unwrap() else {
            panic!("오늘 백업이 없으면 만들어야 한다")
        };
        assert_eq!(daily(&conn, &backups, at(25, 18)).unwrap(), Daily::AlreadyDone);
        assert!(matches!(daily(&conn, &backups, at(26, 0)).unwrap(), Daily::Created(_)));
        assert_eq!(list(&backups).unwrap().len(), 2);

        let copy = Connection::open(&first).unwrap();
        let content: String = copy.query_row("SELECT content FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(content, "장보기");
        assert!(!names(&backups).iter().any(|n| n.ends_with(".partial")), "임시 파일을 남기지 않는다");
    }

    #[test]
    fn no_backup_without_notes() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("memo.db")).unwrap();
        conn.execute_batch("CREATE TABLE notes(id TEXT, content TEXT);").unwrap();
        assert_eq!(daily(&conn, &dir.path().join("backups"), at(25, 9)).unwrap(), Daily::NothingToSave);
        assert!(!dir.path().join("backups").exists());
    }

    #[test]
    fn keeps_the_newest_backups_and_leaves_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("backups");
        std::fs::create_dir_all(&backups).unwrap();
        std::fs::write(backups.join("before-migration-v1-to-v2-777.db"), b"migration").unwrap();
        std::fs::write(backups.join("내 백업.db"), b"mine").unwrap();
        let conn = note_db(dir.path());

        for day in 1..=(KEEP as u8 + 3) {
            daily(&conn, &backups, at(day, 9)).unwrap();
        }
        let kept = list(&backups).unwrap();
        assert_eq!(kept.len(), KEEP);
        let oldest_kept = kept[0].file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(oldest_kept, at(4, 9).file_name(), "가장 오래된 3개를 지운다");
        let all = names(&backups);
        assert!(all.contains(&"before-migration-v1-to-v2-777.db".to_string()));
        assert!(all.contains(&"내 백업.db".to_string()));
    }

    #[test]
    fn lists_restorable_backups_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("backups");
        let conn = note_db(dir.path());
        create(&conn, &backups, at(24, 9)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let before = before_restore_path(&backups, at(25, 9));
        vacuum_into(&conn, &before).unwrap();
        std::fs::write(backups.join("before-migration-v1-to-v2-777.db"), b"x").unwrap();
        std::fs::write(backups.join("내 백업.db"), b"x").unwrap();
        std::fs::write(backups.join("tomato-memo-2026-12-25-093005.db.partial"), b"x").unwrap();

        let kinds: Vec<(String, Kind)> = restorable(&backups).unwrap().into_iter().map(|b| (b.name, b.kind)).collect();
        assert_eq!(kinds.len(), 3, "{kinds:?}");
        assert!(kinds.contains(&("before-migration-v1-to-v2-777.db".into(), Kind::BeforeMigration)));
        let daily = kinds.iter().position(|(_, k)| *k == Kind::Daily).unwrap();
        let restore = kinds.iter().position(|(_, k)| *k == Kind::BeforeRestore).unwrap();
        assert!(restore < daily, "나중에 만든 것이 앞에 온다: {kinds:?}");
    }

    #[test]
    fn before_restore_names_do_not_collide_and_are_not_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("backups");
        let conn = note_db(dir.path());
        let first = before_restore_path(&backups, at(25, 9));
        vacuum_into(&conn, &first).unwrap();
        let second = before_restore_path(&backups, at(25, 9));
        assert_ne!(first, second);
        assert_eq!(second.file_name().unwrap(), "before-restore-2026-12-25-093005-2.db");
        for day in 1..=(KEEP as u8 + 2) {
            daily(&conn, &backups, at(day, 10)).unwrap();
        }
        assert!(first.exists(), "자동 백업을 정리할 때 지우지 않는다");
    }

    #[test]
    fn resolve_only_accepts_backup_names_inside_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("backups");
        let conn = note_db(dir.path());
        let made = create(&conn, &backups, at(25, 9)).unwrap();
        let name = made.file_name().unwrap().to_str().unwrap();
        assert_eq!(resolve(&backups, name).unwrap(), made);
        for bad in ["", "..", "../memo.db", "..\\memo.db", "C:\\memo.db", "memo.db", "tomato-memo-2026-12-26-093005.db"] {
            assert!(resolve(&backups, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn leftover_partial_file_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("backups");
        std::fs::create_dir_all(&backups).unwrap();
        let now = at(25, 9);
        std::fs::write(backups.join(format!("{}.partial", now.file_name())), b"half").unwrap();
        let conn = note_db(dir.path());

        let made = create(&conn, &backups, now).unwrap();
        assert_eq!(names(&backups), vec![now.file_name()]);
        let copy = Connection::open(made).unwrap();
        let n: i64 = copy.query_row("SELECT count(*) FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }
}
