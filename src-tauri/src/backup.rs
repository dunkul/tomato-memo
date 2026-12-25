//! 백업. 1·2단계에는 마이그레이션 직전 백업만 쓴다. 자동 백업과 복원은 6단계에서 더한다.

use crate::error::Result;
use rusqlite::Connection;
use std::path::Path;

/// 열린 DB를 `dest`에 일관된 상태로 복사한다.
/// WAL을 쓰는 DB 파일을 그냥 복사하면 최근 변경이 빠질 수 있어 `VACUUM INTO`를 쓴다.
pub fn vacuum_into(conn: &Connection, dest: &Path) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if dest.exists() {
        return Err(crate::error::Error::InvalidInput("백업 파일이 이미 있습니다"));
    }
    let dest = dest.to_string_lossy();
    conn.execute("VACUUM INTO ?1", [dest.as_ref()])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
