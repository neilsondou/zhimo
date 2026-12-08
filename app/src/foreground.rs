//! P11: active-window metadata sensing (Windows). Used to stay silent when the
//! user is focused on another application.

use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
};

pub(crate) fn foreground_pid() -> u32 {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return 0;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        pid
    }
}

/// True when the foreground window belongs to a different process (user is
/// focused elsewhere) — proactive speech must stay silent then.
pub(crate) fn user_focused_elsewhere() -> bool {
    let pid = foreground_pid();
    pid != 0 && pid != std::process::id()
}

pub(crate) fn foreground_title() -> String {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..n as usize])
    }
}
