//! Knowing when nobody can see the picture, so that nothing has to be drawn.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::Power::{PowerSettingRegisterNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, POWERBROADCAST_SETTING};
use windows::Win32::System::RemoteDesktop::{WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSINFOEXW, WTS_CURRENT_SESSION};
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::UI::WindowsAndMessaging::*;

static SCREENS_OFF: AtomicBool = AtomicBool::new(false);

/// Asks Windows to tell when the screens are switched off and on.
pub fn watch_screens() {
    unsafe extern "system" fn changed(_: *const c_void, kind: u32, setting: *const c_void) -> u32 {
        if kind == PBT_POWERSETTINGCHANGE && !setting.is_null() {
            // 0 is off, 1 on, 2 dimmed.
            let state = (*(setting as *const POWERBROADCAST_SETTING)).Data[0];
            SCREENS_OFF.store(state == 0, Ordering::Relaxed);
        }
        0
    }
    // Both live as long as the program.
    let ask = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(changed), Context: std::ptr::null_mut() }));
    let mut handle = std::ptr::null_mut();
    unsafe {
        let _ = PowerSettingRegisterNotification(&GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_CALLBACK, HANDLE(ask as *mut _ as *mut _), &mut handle);
    }
}

/// The screens are off or the PC is locked.
pub fn nobody_there() -> bool {
    SCREENS_OFF.load(Ordering::Relaxed) || locked()
}

fn locked() -> bool {
    let (mut data, mut size) = (PWSTR::null(), 0);
    unsafe {
        if WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut data, &mut size).is_err() || data.is_null() {
            return false;
        }
        let info = &*(data.0 as *const WTSINFOEXW);
        // 0 is locked, 1 unlocked, -1 unknown.
        let locked = size as usize >= size_of::<WTSINFOEXW>() && info.Level == 1 && info.Data.WTSInfoExLevel1.SessionFlags == 0;
        WTSFreeMemory(data.0 as *mut _);
        locked
    }
}

/// Whether other windows hide all of `[x, y, width, height]` of the screen.
/// With `window` given, only windows in front of that one count. Slivers
/// between windows do not make it seen.
pub fn unseen([x, y, w, h]: [i32; 4], window: Option<isize>) -> bool {
    struct Search {
        window: Option<HWND>,
        left: Vec<RECT>,
        enough: i64,
        /// On a virtual desktop that is not showing.
        away: bool,
    }
    unsafe extern "system" fn visit(hwnd: HWND, search: LPARAM) -> BOOL {
        let search = &mut *(search.0 as *mut Search);
        // Windows come front to back.
        if search.window == Some(hwnd) {
            search.away = cloaked(hwnd);
            return false.into();
        }
        if let Some(r) = hides(hwnd) {
            search.left = search.left.iter().flat_map(|&a| without(a, r)).collect();
        }
        (total(&search.left) > search.enough).into()
    }
    let mut search = Search {
        window: window.map(|w| HWND(w as *mut _)),
        left: vec![RECT { left: x, top: y, right: x + w, bottom: y + h }],
        enough: w as i64 * h as i64 / 50,
        away: false,
    };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut _ as isize));
    }
    search.away || total(&search.left) <= search.enough
}

/// Another program is in front and fills a whole monitor, like a game or a
/// video. `areas` are the monitors.
pub fn full_screen_app(mut areas: impl Iterator<Item = [i32; 4]>) -> bool {
    unsafe {
        let front = GetForegroundWindow();
        let mut process = 0;
        GetWindowThreadProcessId(front, Some(&mut process));
        // A maximised window can be as big, but keeps its title bar.
        let framed = GetWindowLongPtrW(front, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        if framed || process == std::process::id() {
            return false;
        }
        let Some(r) = hides(front) else { return false };
        areas.any(|[x, y, w, h]| r.left <= x && r.top <= y && r.right >= x + w && r.bottom >= y + h)
    }
}

unsafe fn cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
    cloaked != 0
}

/// The part of the screen a window hides, if it hides anything.
unsafe fn hides(hwnd: HWND) -> Option<RECT> {
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return None;
    }
    let mut class = [0u16; 32];
    let n = GetClassNameW(hwnd, &mut class) as usize;
    let class = String::from_utf16_lossy(&class[..n]);
    if class == "Progman" || class == "WorkerW" {
        return None;
    }
    let taskbar = class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd";
    let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
    // Overlays of game launchers and the like are see-through.
    if !taskbar && (ex & (WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)).0 != 0 {
        return None;
    }
    if !taskbar && (ex & WS_EX_LAYERED).0 != 0 {
        let (mut key, mut alpha, mut flags) = (COLORREF(0), 0, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
        let known = GetLayeredWindowAttributes(hwnd, Some(&mut key), Some(&mut alpha), Some(&mut flags)).is_ok();
        if !known || flags.contains(LWA_COLORKEY) || (flags.contains(LWA_ALPHA) && alpha < 255) {
            return None;
        }
    }
    if cloaked(hwnd) {
        return None;
    }
    let mut r = RECT::default();
    // Without the invisible border that GetWindowRect includes.
    if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32).is_err() {
        GetWindowRect(hwnd, &mut r).ok()?;
    }
    Some(r)
}

fn total(parts: &[RECT]) -> i64 {
    parts.iter().map(|r| (r.right - r.left) as i64 * (r.bottom - r.top) as i64).sum()
}

/// What is left of `a` once `b` lies on top: up to four pieces.
fn without(a: RECT, b: RECT) -> impl Iterator<Item = RECT> {
    let (top, bottom) = (a.top.max(b.top), a.bottom.min(b.bottom));
    let (left, right) = (a.left.max(b.left), a.right.min(b.right));
    let pieces = if top >= bottom || left >= right {
        [a, RECT::default(), RECT::default(), RECT::default()]
    } else {
        [
            RECT { bottom: top, ..a },
            RECT { top: bottom, ..a },
            RECT { left: a.left, top, right: left, bottom },
            RECT { left: right, top, right: a.right, bottom },
        ]
    };
    pieces.into_iter().filter(|r| r.right > r.left && r.bottom > r.top)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left_over(covers: &[[i32; 4]]) -> i64 {
        let mut left = vec![RECT { left: 0, top: 0, right: 100, bottom: 50 }];
        for &[left_, top, right, bottom] in covers {
            left = left.into_iter().flat_map(|a| without(a, RECT { left: left_, top, right, bottom })).collect();
        }
        total(&left)
    }

    #[test]
    fn windows_together_hide_the_screen() {
        assert_eq!(left_over(&[]), 5000);
        // One in the middle, then the same one again.
        assert_eq!(left_over(&[[20, 10, 60, 30], [20, 10, 60, 30]]), 5000 - 800);
        // Two halves side by side, partly off the screen.
        assert_eq!(left_over(&[[-10, -10, 50, 60], [50, 0, 130, 50]]), 0);
        // Beside the screen.
        assert_eq!(left_over(&[[100, 0, 200, 50]]), 5000);
        assert_eq!(left_over(&[[0, 0, 100, 45], [90, 40, 100, 50]]), 450);
    }
}
