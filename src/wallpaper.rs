//! Putting a window behind the desktop icons, and knowing when nobody can see it.
//!
//! Windows has no official way to do this. The desktop window ("Progman") is
//! asked to split into icons and background. Up to Windows 11 23H2 the
//! background is a separate "WorkerW" window that ours goes into. Since 24H2
//! everything lives inside Progman, and ours has to sit between the icons and
//! the picture.

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{InvalidateRect, MapWindowPoints};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The name printed on the monitor for a device like `\\.\DISPLAY1`.
pub fn monitor_name(device: &str) -> Option<String> {
    let text = |s: &[u16]| String::from_utf16_lossy(&s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())]);
    unsafe {
        let (mut paths, mut modes) = (0, 0);
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes).ok().ok()?;
        let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), None).ok().ok()?;
        for p in &path[..paths as usize] {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: p.sourceInfo.adapterId,
                    id: p.sourceInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut source.header) != 0 || text(&source.viewGdiDeviceName) != device {
                continue;
            }
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                    adapterId: p.targetInfo.adapterId,
                    id: p.targetInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut target.header) == 0 {
                let name = text(&target.monitorFriendlyDeviceName);
                return (!name.is_empty()).then_some(name);
            }
        }
    }
    None
}

/// Places the window behind the icons, covering `[x, y, width, height]` of the
/// screen.
pub fn attach(window: isize, area: [i32; 4]) -> Result<(), String> {
    let hwnd = HWND(window as *mut _);
    let fail = |what: &'static str| move |e: windows::core::Error| format!("{what}: {}", e.message());
    unsafe {
        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).map_err(fail("The desktop was not found"))?;
        // Asks for the split between icons and background.
        SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_NORMAL, 1000, None);

        let icons = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), PCWSTR::null()).ok();
        let new_style = GetWindowLongPtrW(progman, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP.0 != 0;
        let (parent, below) = match icons {
            Some(icons) if new_style => (progman, Some(icons)),
            _ => (old_background().ok_or("Windows did not offer a place behind the icons")?, None),
        };

        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let style = style & !(WS_POPUP.0 | WS_CAPTION.0 | WS_THICKFRAME.0 | WS_SYSMENU.0) | WS_CHILD.0;
        SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);
        if new_style {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 | WS_EX_LAYERED.0;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex as isize);
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA).map_err(fail("Transparency"))?;
        }
        SetParent(hwnd, Some(parent)).map_err(fail("Windows refused the wallpaper"))?;

        let mut at = [POINT { x: area[0], y: area[1] }];
        MapWindowPoints(None, Some(parent), &mut at);
        SetWindowPos(hwnd, below.or(Some(HWND_TOP)), at[0].x, at[0].y, area[2], area[3], SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED)
            .map_err(fail("Positioning"))?;
        if new_style {
            // The still picture must stay underneath.
            if let Ok(picture) = FindWindowExW(Some(progman), None, w!("WorkerW"), PCWSTR::null()) {
                let _ = SetWindowPos(picture, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
            }
        }
    }
    Ok(())
}

/// Windows 10 and early 11: the WorkerW right after the one holding the icons.
unsafe fn old_background() -> Option<HWND> {
    unsafe extern "system" fn visit(top: HWND, out: LPARAM) -> BOOL {
        if FindWindowExW(Some(top), None, w!("SHELLDLL_DefView"), PCWSTR::null()).is_ok() {
            if let Ok(found) = FindWindowExW(None, Some(top), w!("WorkerW"), PCWSTR::null()) {
                *(out.0 as *mut Option<HWND>) = Some(found);
            }
        }
        true.into()
    }
    let mut found: Option<HWND> = None;
    let _ = EnumWindows(Some(visit), LPARAM(&mut found as *mut _ as isize));
    found
}

/// Makes the desktop draw its own picture again after the window is gone.
pub fn repaint_desktop() {
    unsafe {
        if let Some(background) = old_background() {
            let _ = InvalidateRect(Some(background), None, true);
        }
    }
}

/// False after Explorer restarted and took the window with it.
pub fn alive(window: isize) -> bool {
    unsafe { IsWindow(Some(HWND(window as *mut _))).as_bool() }
}

struct Search {
    area: RECT,
    covered: bool,
}

/// Whether some program fills this part of the screen, so the wallpaper
/// cannot be seen. A strip as high as a taskbar does not count as visible.
pub fn covered(area: [i32; 4]) -> bool {
    unsafe extern "system" fn visit(hwnd: HWND, search: LPARAM) -> BOOL {
        let search = &mut *(search.0 as *mut Search);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return true.into();
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        // Overlays of game launchers and the like are see-through.
        if ex & (WS_EX_TRANSPARENT.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 {
            return true.into();
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return true.into();
        }
        const TASKBAR: i32 = 80;
        let a = &search.area;
        let fills = r.left <= a.left && r.right >= a.right && r.top <= a.top + TASKBAR && r.bottom >= a.bottom - TASKBAR;
        if !fills {
            return true.into();
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
        let mut class = [0u16; 32];
        let n = GetClassNameW(hwnd, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        if cloaked != 0 || class == "Progman" || class == "WorkerW" {
            return true.into();
        }
        search.covered = true;
        false.into()
    }
    let [x, y, w, h] = area;
    let mut search = Search { area: RECT { left: x, top: y, right: x + w, bottom: y + h }, covered: false };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut _ as isize));
    }
    search.covered
}
