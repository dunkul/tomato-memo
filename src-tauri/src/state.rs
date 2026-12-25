//! 앱 전체가 함께 쓰는 상태.

use crate::db::{self, ViewMode};
use crate::geometry::StoredBounds;
use rusqlite::Connection;
use crate::backup;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// 창을 끄는 동안 이벤트가 여러 번 오므로 잠시 모았다가 한 번에 저장한다.
const BOUNDS_SAVE_DELAY: Duration = Duration::from_millis(400);
/// 자동 백업에 실패하면 이만큼 지난 뒤 저장할 때 다시 시도한다.
const BACKUP_RETRY_MS: i64 = 10 * 60 * 1000;

pub struct AppState {
    db: Arc<Mutex<Connection>>,
    bounds: Sender<BoundsMessage>,
    /// 메모 창 라벨별 접힘 상태. 창 이벤트마다 DB를 읽지 않도록 메모리에 둔다.
    collapsed: Mutex<HashSet<String>>,
    /// 준비되면 앞으로 가져올 창.
    focus_on_ready: Mutex<HashSet<String>>,
    /// 저장 확인 요청 번호 → 응답을 받을 곳.
    flush_waiters: Mutex<HashMap<u64, Sender<FlushReply>>>,
    next_request_id: Mutex<u64>,
    /// 종료하는 중. 종료를 한 번에 하나만 하고, 그동안 보기 방식을 바꾸지 않는다.
    pub quitting: Mutex<bool>,
    /// 지금 보기 방식. DB에도 저장한다. 창 이벤트마다 DB를 읽지 않도록 메모리에 둔다.
    view_mode: Mutex<ViewMode>,
    /// 보기 방식을 바꾸는 중. 한 번에 하나만 바꾼다.
    pub switching: Mutex<bool>,
    backup_dir: PathBuf,
    backup_check: Mutex<BackupCheck>,
    /// 백업에서 복원하는 중. 이때는 메모 창과 탭 창을 새로 띄우지 않는다.
    restoring: Mutex<bool>,
}

/// 저장할 때마다 백업 폴더를 읽지 않도록 오늘 백업했는지를 기억한다.
#[derive(Default)]
struct BackupCheck {
    /// 자동 백업이 있는 날("2026-12-25").
    done_day: Option<String>,
    /// 실패한 뒤 다시 시도할 시각.
    retry_at_ms: i64,
}

#[derive(Debug, Clone)]
pub struct FlushReply {
    pub label: String,
    pub ok: bool,
}

enum BoundsMessage {
    Update { note_id: String, bounds: StoredBounds },
    Forget { note_id: String },
    Flush { done: Sender<()> },
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // 다른 스레드가 패닉했어도 DB 연결 자체는 쓸 수 있다.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl AppState {
    pub fn new(conn: Connection, view_mode: ViewMode, backup_dir: PathBuf) -> Self {
        let db = Arc::new(Mutex::new(conn));
        let (tx, rx) = mpsc::channel::<BoundsMessage>();
        let writer_db = db.clone();
        std::thread::Builder::new()
            .name("bounds-writer".into())
            .spawn(move || bounds_writer(writer_db, rx))
            .expect("창 위치 저장 스레드를 만들 수 없습니다");
        AppState {
            db,
            bounds: tx,
            collapsed: Mutex::new(HashSet::new()),
            focus_on_ready: Mutex::new(HashSet::new()),
            flush_waiters: Mutex::new(HashMap::new()),
            next_request_id: Mutex::new(1),
            quitting: Mutex::new(false),
            view_mode: Mutex::new(view_mode),
            switching: Mutex::new(false),
            backup_dir,
            backup_check: Mutex::new(BackupCheck::default()),
            restoring: Mutex::new(false),
        }
    }

    /// 지금 백업한다. 설정 화면의 "지금 백업". 오래된 자동 백업은 14개만 남긴다.
    pub fn backup_now(&self) -> crate::error::Result<()> {
        let now = crate::platform::local_time(crate::windows::now_ms());
        backup::create(&self.db(), &self.backup_dir, now)?;
        lock(&self.backup_check).done_day = Some(now.day_key());
        Ok(())
    }

    pub fn backup_dir(&self) -> &Path {
        &self.backup_dir
    }

    pub fn is_restoring(&self) -> bool {
        *lock(&self.restoring)
    }

    pub fn set_restoring(&self, value: bool) {
        *lock(&self.restoring) = value;
    }

    /// DB를 백업 파일의 내용으로 바꾸고, 메모리에 둔 값을 DB에 맞춘다. 창은 부르는 쪽이 닫고 연다.
    /// 바꾸기 직전 상태는 `before-restore-…` 파일로 백업한다.
    pub fn restore_db(&self, source: &Path) -> crate::error::Result<()> {
        let now_ms = crate::windows::now_ms();
        let before = backup::before_restore_path(&self.backup_dir, crate::platform::local_time(now_ms));
        let mode = {
            let mut conn = self.db();
            db::restore_from(&mut conn, source, &before, &self.backup_dir, now_ms)?;
            db::view_mode(&conn)?
        };
        *lock(&self.view_mode) = mode;
        // 복원한 DB에는 오늘 백업이 없을 수 있다. 다음 저장 때 다시 확인한다.
        *lock(&self.backup_check) = BackupCheck::default();
        Ok(())
    }

    /// 오늘 자동 백업이 없으면 만든다. 앱을 시작할 때와 메모를 저장한 뒤 부른다.
    /// 백업에 실패해도 메모 저장에는 영향이 없다.
    pub fn backup_if_due(&self) {
        let now_ms = crate::windows::now_ms();
        let now = crate::platform::local_time(now_ms);
        let today = now.day_key();
        {
            let check = lock(&self.backup_check);
            if check.done_day.as_deref() == Some(today.as_str()) || now_ms < check.retry_at_ms {
                return;
            }
        }
        let result = backup::daily(&self.db(), &self.backup_dir, now);
        let mut check = lock(&self.backup_check);
        match result {
            Ok(backup::Daily::Created(_)) => {
                eprintln!("자동 백업을 만들었습니다 ({today})");
                check.done_day = Some(today);
            }
            Ok(backup::Daily::AlreadyDone) => check.done_day = Some(today),
            Ok(backup::Daily::NothingToSave) => {}
            Err(e) => {
                eprintln!("자동 백업을 만들지 못했습니다: {e}");
                check.retry_at_ms = now_ms + BACKUP_RETRY_MS;
            }
        }
    }

    pub fn view_mode(&self) -> ViewMode {
        *lock(&self.view_mode)
    }

    /// 보기 방식을 DB에 저장한 뒤 메모리 값을 바꾼다. 저장에 실패하면 바꾸지 않는다.
    pub fn set_view_mode(&self, mode: ViewMode) -> crate::error::Result<()> {
        db::set_view_mode(&self.db(), mode)?;
        *lock(&self.view_mode) = mode;
        Ok(())
    }

    pub fn db(&self) -> MutexGuard<'_, Connection> {
        lock(&self.db)
    }

    pub fn queue_bounds(&self, note_id: &str, bounds: StoredBounds) {
        let _ = self.bounds.send(BoundsMessage::Update { note_id: note_id.to_string(), bounds });
    }

    /// 아직 저장하지 않은 창 위치를 버린다. 메모를 지운 뒤 늦게 도착한 값 때문이다.
    pub fn forget_bounds(&self, note_id: &str) {
        let _ = self.bounds.send(BoundsMessage::Forget { note_id: note_id.to_string() });
    }

    /// 모아둔 창 위치를 지금 저장하고 끝날 때까지 기다린다.
    /// 앱을 끝낼 때 WAL의 내용을 DB 파일로 옮긴다. 실패해도 WAL에 남아 있어 잃는 것은 없다.
    pub fn checkpoint(&self) {
        match crate::db::checkpoint(&self.db()) {
            Ok(true) => {}
            Ok(false) => eprintln!("DB 정리를 다 하지 못했습니다. 다음에 켤 때 마저 합칩니다."),
            Err(e) => eprintln!("DB 정리에 실패했습니다: {e}"),
        }
    }

    pub fn flush_bounds(&self) {
        let (done, wait) = mpsc::channel();
        if self.bounds.send(BoundsMessage::Flush { done }).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(5));
        }
    }

    pub fn is_collapsed(&self, label: &str) -> bool {
        lock(&self.collapsed).contains(label)
    }

    pub fn set_collapsed_flag(&self, label: &str, collapsed: bool) {
        let mut set = lock(&self.collapsed);
        if collapsed {
            set.insert(label.to_string());
        } else {
            set.remove(label);
        }
    }

    pub fn request_focus_on_ready(&self, label: &str) {
        lock(&self.focus_on_ready).insert(label.to_string());
    }

    pub fn take_focus_on_ready(&self, label: &str) -> bool {
        lock(&self.focus_on_ready).remove(label)
    }

    pub fn forget_window(&self, label: &str) {
        lock(&self.collapsed).remove(label);
        lock(&self.focus_on_ready).remove(label);
    }

    pub fn register_flush(&self) -> (u64, mpsc::Receiver<FlushReply>) {
        let id = {
            let mut next = lock(&self.next_request_id);
            let id = *next;
            *next += 1;
            id
        };
        let (tx, rx) = mpsc::channel();
        lock(&self.flush_waiters).insert(id, tx);
        (id, rx)
    }

    pub fn finish_flush(&self, request_id: u64) {
        lock(&self.flush_waiters).remove(&request_id);
    }

    pub fn reply_flush(&self, request_id: u64, reply: FlushReply) {
        if let Some(tx) = lock(&self.flush_waiters).get(&request_id) {
            let _ = tx.send(reply);
        }
    }
}

fn bounds_writer(db: Arc<Mutex<Connection>>, rx: mpsc::Receiver<BoundsMessage>) {
    let mut pending: HashMap<String, StoredBounds> = HashMap::new();
    let write = |pending: &mut HashMap<String, StoredBounds>| {
        if pending.is_empty() {
            return;
        }
        // 한 트랜잭션으로 저장한다. 창마다 따로 저장하면 창 수만큼 디스크에 기록을 기다린다.
        let mut conn = lock(&db);
        let saved = (|| -> crate::error::Result<()> {
            let tx = conn.transaction()?;
            for (id, b) in pending.drain() {
                if let Err(e) = db::update_bounds(&tx, &id, b.x, b.y, b.width, b.height) {
                    eprintln!("창 위치 저장 실패 ({id}): {e}");
                }
            }
            tx.commit()?;
            Ok(())
        })();
        if let Err(e) = saved {
            pending.clear();
            eprintln!("창 위치 저장 실패: {e}");
        }
    };
    loop {
        let message = if pending.is_empty() {
            match rx.recv() {
                Ok(m) => m,
                Err(_) => return,
            }
        } else {
            match rx.recv_timeout(BOUNDS_SAVE_DELAY) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => {
                    write(&mut pending);
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    write(&mut pending);
                    return;
                }
            }
        };
        match message {
            BoundsMessage::Update { note_id, bounds } => {
                let merged = match pending.get(&note_id) {
                    // 이번 값에 높이가 없으면(접힌 창) 앞서 받은 높이를 유지한다.
                    Some(prev) => StoredBounds { height: bounds.height.or(prev.height), ..bounds },
                    None => bounds,
                };
                pending.insert(note_id, merged);
            }
            BoundsMessage::Forget { note_id } => {
                pending.remove(&note_id);
            }
            BoundsMessage::Flush { done } => {
                write(&mut pending);
                let _ = done.send(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::WindowState;

    fn state_with_note() -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = db::open(&dir.path().join("m.db"), &dir.path().join("b"), 1).unwrap();
        let win = WindowState {
            x: 0,
            y: 0,
            width: 260.0,
            height: 240.0,
            is_visible: true,
            is_collapsed: false,
            always_on_top: false,
        };
        db::create_note(&mut conn, "a", 1, &win).unwrap();
        let backups = dir.path().join("b");
        (dir, AppState::new(conn, ViewMode::Sticky, backups))
    }

    fn bounds(x: i32, height: Option<f64>) -> StoredBounds {
        StoredBounds { x, y: 5, width: 300.0, height }
    }

    #[test]
    fn coalesces_and_writes_latest_bounds_on_flush() {
        let (_dir, state) = state_with_note();
        state.queue_bounds("a", bounds(1, Some(300.0)));
        state.queue_bounds("a", bounds(2, None));
        state.queue_bounds("a", bounds(3, None));
        state.flush_bounds();
        let w = db::get_window(&state.db(), "a").unwrap().unwrap();
        assert_eq!((w.x, w.y, w.width, w.height), (3, 5, 300.0, 300.0));
    }

    #[test]
    fn writes_after_quiet_period_without_flush() {
        let (_dir, state) = state_with_note();
        state.queue_bounds("a", bounds(9, Some(250.0)));
        std::thread::sleep(BOUNDS_SAVE_DELAY * 3);
        let w = db::get_window(&state.db(), "a").unwrap().unwrap();
        assert_eq!((w.x, w.height), (9, 250.0));
    }

    #[test]
    fn backs_up_once_and_remembers_it() {
        let (dir, state) = state_with_note();
        state.backup_if_due();
        assert_eq!(backup::list(&dir.path().join("b")).unwrap().len(), 1);
        // 오늘 것은 기억하므로 폴더를 다시 읽지 않고, 지워도 다시 만들지 않는다.
        std::fs::remove_file(&backup::list(&dir.path().join("b")).unwrap()[0]).unwrap();
        state.backup_if_due();
        assert!(backup::list(&dir.path().join("b")).unwrap().is_empty());
    }

    #[test]
    fn forget_drops_pending_bounds() {
        let (_dir, state) = state_with_note();
        state.queue_bounds("a", bounds(7, None));
        state.forget_bounds("a");
        state.flush_bounds();
        assert_eq!(db::get_window(&state.db(), "a").unwrap().unwrap().x, 0);
    }
}
