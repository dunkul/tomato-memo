//! 모든 메모를 글자 파일로 내보낸다. 메모 하나가 파일 하나이고, 내용은 글자 그대로다.
//!
//! 고른 폴더 안에 `토마토메모 내보내기 2026-12-25 201500` 폴더를 새로 만들고 그 안에 쓴다.
//! 이미 있는 파일을 덮어쓰지 않는다. 파일 이름은 메모 제목이다. 이름에 못 쓰는 글자는 `_`로 바꾸고,
//! 이름이 겹치면 뒤에 ` (2)`, ` (3)`을 붙여서 메모가 하나도 빠지지 않게 한다.

use crate::backup::LocalTime;
use crate::db::{self, Note};
use crate::error::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

/// 내보내는 파일의 확장자.
pub const EXTENSION: &str = "txt";
/// 파일 이름(확장자 빼고)의 최대 글자 수. Windows의 경로 길이 제한에 여유를 둔다.
const MAX_NAME_CHARS: usize = 80;
/// 이름이 없거나 다 지워졌을 때 쓰는 이름. 제목 규칙과 같다.
const FALLBACK_NAME: &str = "새 메모";

/// 내보낸 결과.
#[derive(Debug)]
pub struct Report {
    /// 새로 만든 폴더.
    pub folder: PathBuf,
    /// 내보낸 메모 수.
    pub written: usize,
    /// 쓰지 못한 메모 수.
    pub failed: usize,
}

/// 제목을 Windows에서 쓸 수 있는 파일 이름(확장자 빼고)으로 바꾼다.
pub fn file_stem(title: &str) -> String {
    let replaced: String = title
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let cut: String = replaced.trim().chars().take(MAX_NAME_CHARS).collect();
    // Windows는 이름 끝의 점과 빈칸을 지워 버린다. 미리 지워야 이름이 겹치는지 바르게 센다.
    let trimmed = cut.trim_end_matches(['.', ' ']).trim_start();
    if trimmed.is_empty() {
        return FALLBACK_NAME.to_string();
    }
    // CON, NUL 같은 장치 이름은 확장자가 붙어도 파일로 쓸 수 없다.
    let (head, rest) = trimmed.split_at(trimmed.find('.').unwrap_or(trimmed.len()));
    if is_reserved(head.trim_end()) {
        format!("{head}_{rest}")
    } else {
        trimmed.to_string()
    }
}

fn is_reserved(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && upper.as_bytes()[3].is_ascii_digit()
            && upper.as_bytes()[3] != b'0')
}

/// 제목마다 겹치지 않는 파일 이름을 정한다. Windows는 대소문자를 가리지 않으므로 그렇게 센다.
pub fn file_names(titles: &[String]) -> Vec<String> {
    let mut taken: HashSet<String> = HashSet::new();
    titles
        .iter()
        .map(|title| {
            let stem = file_stem(title);
            let mut name = format!("{stem}.{EXTENSION}");
            let mut n = 2;
            while !taken.insert(name.to_lowercase()) {
                name = format!("{stem} ({n}).{EXTENSION}");
                n += 1;
            }
            name
        })
        .collect()
}

/// 내보낼 폴더를 새로 만든다. 같은 이름이 있으면 뒤에 번호를 붙인다.
fn create_folder(parent: &Path, now: LocalTime) -> Result<PathBuf> {
    let base = format!(
        "토마토메모 내보내기 {} {:02}{:02}{:02}",
        now.day_key(),
        now.hour,
        now.minute,
        now.second
    );
    let mut folder = parent.join(&base);
    let mut n = 2;
    loop {
        match std::fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                folder = parent.join(format!("{base} ({n})"));
                n += 1;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// 메모들을 `parent` 안의 새 폴더에 내보낸다.
pub fn export(notes: &[Note], parent: &Path, now: LocalTime) -> Result<Report> {
    let folder = create_folder(parent, now)?;
    let titles: Vec<String> = notes.iter().map(|n| db::title_of(&n.content)).collect();
    let mut report = Report { folder, written: 0, failed: 0 };
    for (note, name) in notes.iter().zip(file_names(&titles)) {
        let path = report.folder.join(&name);
        match write_note(&path, note) {
            Ok(()) => report.written += 1,
            Err(e) => {
                // 로그에 제목(메모 내용)을 남기지 않는다.
                eprintln!("메모 하나를 내보내지 못했습니다 ({}): {e}", note.id);
                report.failed += 1;
            }
        }
    }
    Ok(report)
}

fn write_note(path: &Path, note: &Note) -> Result<()> {
    // 새 폴더라 겹치는 파일이 없지만, 혹시 있어도 덮어쓰지 않는다.
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    std::io::Write::write_all(&mut file, note.content.as_bytes())?;
    // 파일의 수정한 날짜를 메모를 마지막으로 고친 때로 맞춘다. 실패해도 내용은 이미 썼다.
    if let Ok(ms) = u64::try_from(note.updated_at) {
        let _ = file.set_modified(UNIX_EPOCH + Duration::from_millis(ms));
    }
    file.sync_all()?;
    Ok(())
}

/// 파일의 수정한 날짜. 테스트에서 쓴다.
#[cfg(test)]
fn modified_ms(path: &Path) -> u128 {
    std::fs::metadata(path)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: &str, content: &str) -> Note {
        Note {
            id: id.into(),
            content: content.into(),
            color: "yellow".into(),
            revision: 1,
            created_at: 1,
            updated_at: 1_798_191_005_000,
        }
    }

    fn now() -> LocalTime {
        LocalTime { year: 2026, month: 12, day: 25, hour: 20, minute: 15, second: 0 }
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn unusable_characters_become_underscores() {
        assert_eq!(file_stem("회의: 3/4 \"중요\" <초안>?*|\\"), "회의_ 3_4 _중요_ _초안_____");
        assert_eq!(file_stem("탭\t있음"), "탭_있음");
        assert_eq!(file_stem("  끝에 점...  "), "끝에 점");
        assert_eq!(file_stem("..."), FALLBACK_NAME);
        assert_eq!(file_stem(""), FALLBACK_NAME);
    }

    #[test]
    fn device_names_get_an_underscore() {
        assert_eq!(file_stem("con"), "con_");
        assert_eq!(file_stem("NUL.backup"), "NUL_.backup");
        assert_eq!(file_stem("com1"), "com1_");
        assert_eq!(file_stem("LPT9"), "LPT9_");
        assert_eq!(file_stem("com0"), "com0");
        assert_eq!(file_stem("console"), "console");
        assert_eq!(file_stem("auxiliary.txt"), "auxiliary.txt");
    }

    #[test]
    fn long_titles_are_cut() {
        let long = "가".repeat(200);
        assert_eq!(file_stem(&long).chars().count(), MAX_NAME_CHARS);
    }

    #[test]
    fn same_titles_get_numbers_ignoring_case() {
        let titles: Vec<String> =
            ["장보기", "장보기", "장보기 (2)", "Todo", "TODO", "장보기"].iter().map(|s| s.to_string()).collect();
        assert_eq!(
            file_names(&titles),
            vec!["장보기.txt", "장보기 (2).txt", "장보기 (2) (2).txt", "Todo.txt", "TODO (2).txt", "장보기 (3).txt"]
        );
    }

    #[test]
    fn every_note_is_exported_word_for_word() {
        let dir = tempfile::tempdir().unwrap();
        let notes = vec![
            note("a", "장보기\r\n- [ ] 우유\r\n- [x] 달걀"),
            note("b", "장보기\n두 번째"),
            note("c", "# 회의: 3/4\n내용"),
            note("d", ""),
            note("e", "   \n"),
            note("f", "con"),
        ];
        let report = export(&notes, dir.path(), now()).unwrap();
        assert_eq!((report.written, report.failed), (notes.len(), 0));
        assert_eq!(report.folder, dir.path().join("토마토메모 내보내기 2026-12-25 201500"));
        assert_eq!(
            files(&report.folder),
            vec!["con_.txt", "새 메모 (2).txt", "새 메모.txt", "장보기 (2).txt", "장보기.txt", "회의_ 3_4.txt"]
        );
        let read = |name: &str| std::fs::read_to_string(report.folder.join(name)).unwrap();
        assert_eq!(read("장보기.txt"), "장보기\r\n- [ ] 우유\r\n- [x] 달걀");
        assert_eq!(read("장보기 (2).txt"), "장보기\n두 번째");
        assert_eq!(read("회의_ 3_4.txt"), "# 회의: 3/4\n내용");
        assert_eq!(read("새 메모 (2).txt"), "   \n");
        assert_eq!(modified_ms(&report.folder.join("장보기.txt")), 1_798_191_005_000);
    }

    #[test]
    fn exporting_again_makes_a_new_folder() {
        let dir = tempfile::tempdir().unwrap();
        let notes = vec![note("a", "하나")];
        let first = export(&notes, dir.path(), now()).unwrap();
        let second = export(&notes, dir.path(), now()).unwrap();
        assert_ne!(first.folder, second.folder);
        assert_eq!(second.folder, dir.path().join("토마토메모 내보내기 2026-12-25 201500 (2)"));
        assert_eq!(files(&first.folder), vec!["하나.txt"]);
        assert_eq!(files(&second.folder), vec!["하나.txt"]);
    }

    #[test]
    fn missing_parent_folder_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(export(&[note("a", "하나")], &dir.path().join("없는 폴더"), now()).is_err());
    }
}
