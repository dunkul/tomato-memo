//! Windows의 자석 정렬.
//! 시스템이 창을 끄는 동안 보내는 WM_MOVING에서 새 위치를 고쳐, 끄는 중에 바로 붙게 한다.
//! 커서에서 멀어지면 시스템이 다시 계산한 위치가 오므로 자연스럽게 떨어진다.

use crate::geometry::{self, Rect};
use std::sync::Mutex;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsIconic, IsWindowVisible, WM_MOVING, WM_NCDESTROY,
};

const SUBCLASS_ID: usize = 0x746f_6d61; // "toma"

/// 자석을 붙인 메모 창들. 끄는 창이 붙을 대상을 찾을 때 쓴다.
static NOTE_WINDOWS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

fn note_windows() -> std::sync::MutexGuard<'static, Vec<isize>> {
    NOTE_WINDOWS.lock().unwrap_or_else(|e| e.into_inner())
}

fn hwnd_of(raw: isize) -> HWND {
    HWND(raw as *mut core::ffi::c_void)
}

pub fn attach_magnet(raw: isize) {
    let hwnd = hwnd_of(raw);
    let attached = unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0) };
    if attached.as_bool() {
        note_windows().push(raw);
    }
}

fn to_rect(r: &RECT) -> Rect {
    Rect { x: r.left, y: r.top, width: r.right - r.left, height: r.bottom - r.top }
}

fn window_rect(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r) }.ok().map(|_| r)
}

/// 화면에 보이는 테두리. 테두리 없는 창도 크기 조절용으로 보이지 않는 여백이 있어 창 영역보다 작다.
fn visible_rect(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut RECT as *mut core::ffi::c_void,
            std::mem::size_of::<RECT>() as u32,
        )
    };
    ok.ok().map(|_| r).or_else(|| window_rect(hwnd))
}

/// 시스템이 제안한 창 영역을 다른 메모에 붙도록 고친다.
fn snap(hwnd: HWND, proposed: &mut RECT) {
    let (Some(current), Some(current_visible)) = (window_rect(hwnd), visible_rect(hwnd)) else {
        return;
    };
    // 보이지 않는 여백은 끄는 동안 그대로이므로 지금의 차이를 제안된 영역에 적용한다.
    let moving = Rect {
        x: proposed.left + (current_visible.left - current.left),
        y: proposed.top + (current_visible.top - current.top),
        width: current_visible.right - current_visible.left,
        height: current_visible.bottom - current_visible.top,
    };
    let others: Vec<Rect> = note_windows()
        .iter()
        .map(|&raw| hwnd_of(raw))
        .filter(|&other| other != hwnd)
        .filter(|&other| unsafe { IsWindowVisible(other).as_bool() && !IsIconic(other).as_bool() })
        .filter_map(visible_rect)
        .map(|r| to_rect(&r))
        .collect();
    if others.is_empty() {
        return;
    }
    let scale = unsafe { GetDpiForWindow(hwnd) } as f64 / 96.0;
    let threshold = geometry::snap_threshold(if scale > 0.0 { scale } else { 1.0 });
    let (dx, dy) = geometry::snap_offset(&moving, &others, threshold);
    proposed.left += dx;
    proposed.right += dx;
    proposed.top += dy;
    proposed.bottom += dy;
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_MOVING => {
            let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            if lparam.0 != 0 {
                let proposed = unsafe { &mut *(lparam.0 as *mut RECT) };
                snap(hwnd, proposed);
            }
            let _ = result;
            LRESULT(1)
        }
        WM_NCDESTROY => {
            note_windows().retain(|&raw| raw != hwnd.0 as isize);
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID);
                DefSubclassProc(hwnd, msg, wparam, lparam)
            }
        }
        _ => unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) },
    }
}

/// 오류 알림 창. 앱 창을 만들기 전에도 띄울 수 있다.
pub fn show_error_box(title: &str, message: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (text, caption) = (wide(message), wide(title));
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(caption.as_ptr()), MB_OK | MB_ICONERROR);
    }
}

/// 이 컴퓨터 시간대의 시각. 서머타임도 따른다.
pub fn local_time(unix_ms: i64) -> Option<crate::backup::LocalTime> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // FILETIME은 1601년부터 센 100나노초다.
    let ticks = u64::try_from(unix_ms).ok()?.checked_mul(10_000)?.checked_add(116_444_736_000_000_000)?;
    let file_time = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    unsafe {
        FileTimeToSystemTime(&file_time, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    Some(crate::backup::LocalTime {
        year: local.wYear,
        month: local.wMonth as u8,
        day: local.wDay as u8,
        hour: local.wHour as u8,
        minute: local.wMinute as u8,
        second: local.wSecond as u8,
    })
}

/// 로그인할 때 실행할 프로그램을 적는 곳. 이 사용자에게만 해당하므로 관리자 권한이 필요 없다.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn win32_result(code: windows::Win32::Foundation::WIN32_ERROR) -> std::io::Result<()> {
    if code == windows::Win32::Foundation::ERROR_SUCCESS {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(code.0 as i32))
    }
}

/// HKEY_CURRENT_USER\`subkey`의 글자 값. 없으면 None.
pub fn read_run_value(subkey: &str, name: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let (key, value) = (wide(subkey), wide(name));
    let mut size = 0u32;
    unsafe {
        let found = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        );
        win32_result(found).ok()?;
        let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
        let read = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        );
        win32_result(read).ok()?;
        let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        Some(String::from_utf16_lossy(&buffer[..len]))
    }
}

pub fn write_run_value(subkey: &str, name: &str, data: &str) -> std::io::Result<()> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let (key, value, data) = (wide(subkey), wide(name), wide(data));
    let bytes = (data.len() * 2) as u32;
    win32_result(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            REG_SZ.0,
            Some(data.as_ptr().cast()),
            bytes,
        )
    })
}

/// 값을 지운다. 원래 없었으면 그대로 성공이다.
pub fn delete_run_value(subkey: &str, name: &str) -> std::io::Result<()> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    use windows::Win32::System::Registry::{RegDeleteKeyValueW, HKEY_CURRENT_USER};
    let (key, value) = (wide(subkey), wide(name));
    let code = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(value.as_ptr())) };
    if code == ERROR_FILE_NOT_FOUND || code == ERROR_PATH_NOT_FOUND {
        return Ok(());
    }
    win32_result(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::LocalTime;

    /// 하루 안의 분. 날짜가 넘어가도 비교할 수 있게 날짜도 센다.
    fn minutes(t: &LocalTime) -> i64 {
        i64::from(t.day) * 24 * 60 + i64::from(t.hour) * 60 + i64::from(t.minute)
    }

    #[test]
    fn local_time_is_utc_plus_a_time_zone_offset() {
        // 2026-12-25 09:30:05 UTC. 월 중간이라 시간대만큼 옮겨도 같은 달이다.
        let ms = 1_798_191_005_000;
        let local = local_time(ms).expect("이 컴퓨터 시간대를 읽어야 한다");
        let utc = LocalTime::utc(ms);
        assert_eq!((local.year, local.month, local.second), (utc.year, utc.month, utc.second));
        let offset = minutes(&local) - minutes(&utc);
        assert!(offset.abs() <= 14 * 60, "시간대 차이는 14시간 안이다: {offset}분");
        assert_eq!(offset % 15, 0, "시간대 차이는 15분 단위다: {offset}분");
    }

    #[test]
    fn local_time_refuses_times_before_1970() {
        assert_eq!(local_time(-1), None);
    }

    /// 진짜 자동 실행 목록(Run)이 아니라 시험용 키에 쓰고, 끝나면 키를 통째로 지운다.
    #[test]
    fn registry_values_round_trip_in_a_test_key() {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
        let subkey = format!(r"Software\kr.xingxing.memo.test-{}", std::process::id());
        let name = "kr.xingxing.memo.test";
        assert_eq!(read_run_value(&subkey, name), None);
        delete_run_value(&subkey, name).expect("없는 값을 지워도 성공이다");
        write_run_value(&subkey, name, r#""C:\경로 있음\tomato-memo.exe""#).unwrap();
        assert_eq!(read_run_value(&subkey, name).as_deref(), Some(r#""C:\경로 있음\tomato-memo.exe""#));
        delete_run_value(&subkey, name).unwrap();
        assert_eq!(read_run_value(&subkey, name), None);
        let key = wide(&subkey);
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()));
        }
    }
}
