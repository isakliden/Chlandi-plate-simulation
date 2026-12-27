//! Opening with Windows: one entry in the user's own list of startup programs.

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
};

/// Given to the program when Windows starts it.
pub const FLAG: &str = "--startup";

const LIST: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Where Task Manager notes that the user switched an entry off.
const ALLOWED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
const NAME: PCWSTR = w!("Chladni");

fn command() -> Option<String> {
    Some(format!("\"{}\" {FLAG}", std::env::current_exe().ok()?.display()))
}

fn entry() -> Option<String> {
    let mut text = [0u16; 1024];
    let mut bytes = size_of_val(&text) as u32;
    let result = unsafe { RegGetValueW(HKEY_CURRENT_USER, LIST, NAME, RRF_RT_REG_SZ, None, Some(text.as_mut_ptr() as *mut _), Some(&mut bytes)) };
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    (result == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&text[..end]))
}

fn switched_off() -> bool {
    let mut data = [0u8; 12];
    let mut bytes = data.len() as u32;
    let result = unsafe { RegGetValueW(HKEY_CURRENT_USER, ALLOWED, NAME, RRF_RT_REG_BINARY, None, Some(data.as_mut_ptr() as *mut _), Some(&mut bytes)) };
    // Odd means off.
    result == ERROR_SUCCESS && data[0] & 1 == 1
}

pub fn enabled() -> bool {
    entry().is_some() && !switched_off()
}

pub fn set(on: bool) -> Result<(), String> {
    let result = unsafe {
        if on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, ALLOWED, NAME);
            let text = HSTRING::from(command().ok_or("The program could not find its own file")?);
            RegSetKeyValueW(HKEY_CURRENT_USER, LIST, NAME, REG_SZ.0, Some(text.as_ptr() as *const _), (text.len() as u32 + 1) * 2)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, LIST, NAME)
        }
    };
    if result == ERROR_SUCCESS || (!on && result == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(format!("Windows did not save the startup setting: {}", result.to_hresult().message()))
    }
}

/// After the program was moved, the entry still points at the old place.
pub fn repair() {
    let Some(old) = entry() else { return };
    let file = old.trim_start_matches('"').split('"').next().unwrap_or_default();
    if !std::path::Path::new(file).exists() && !switched_off() {
        let _ = set(true);
    }
}
