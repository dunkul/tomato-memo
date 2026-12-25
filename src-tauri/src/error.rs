use std::fmt;

/// 앱 전체에서 쓰는 오류. 메시지에 메모 내용을 넣지 않는다.
#[derive(Debug)]
pub enum Error {
    Sql(rusqlite::Error),
    Io(std::io::Error),
    Tauri(tauri::Error),
    /// 이 버전보다 새 버전의 앱이 만든 DB. 열면 데이터가 망가질 수 있어 거부한다.
    DbTooNew { found: i64, supported: i64 },
    NoteNotFound,
    InvalidInput(&'static str),
    NotANoteWindow,
    NotATabsWindow,
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Sql(e) => write!(f, "DB 오류: {e}"),
            Error::Io(e) => write!(f, "파일 오류: {e}"),
            Error::Tauri(e) => write!(f, "창 오류: {e}"),
            Error::DbTooNew { found, supported } => write!(
                f,
                "더 새 버전의 토마토메모가 만든 데이터입니다 (DB 버전 {found}, 지원 버전 {supported})"
            ),
            Error::NoteNotFound => write!(f, "메모를 찾을 수 없습니다"),
            Error::InvalidInput(what) => write!(f, "잘못된 값: {what}"),
            Error::NotANoteWindow => write!(f, "메모 창이 아닙니다"),
            Error::NotATabsWindow => write!(f, "탭 창이 아닙니다"),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Sql(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<tauri::Error> for Error {
    fn from(e: tauri::Error) -> Self {
        Error::Tauri(e)
    }
}

// 명령의 오류는 화면에 문자열로 보낸다.
impl serde::Serialize for Error {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}
