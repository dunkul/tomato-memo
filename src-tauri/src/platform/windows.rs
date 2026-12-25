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
