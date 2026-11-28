// Fork addition: single-instance guard for the driver modes (console run and
// `tray`). Two drivers reading the same Tartarus would send every key twice,
// and the second one can't bind configui's port, so its tray "Config" items
// would open the *other* (possibly half-exited) process's page. A named
// mutex is held for the life of the process; it is also still held while an
// old instance is stuck in its exit, which is exactly when a new one must
// not start silently.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK};

const MUTEX_NAME: PCWSTR = w!("Local\\TartarusDriverFork_Running");

/// Returns the mutex handle (keep it alive) if no other driver is running,
/// or None if one is.
pub fn acquire() -> Option<HANDLE> {
    unsafe {
        let handle = CreateMutexW(None, false, MUTEX_NAME).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return None;
        }
        Some(handle)
    }
}

pub const ALREADY_RUNNING_MESSAGE: &str = "Tartarus ドライバはすでに起動しています。\n\n\
    タスクトレイのアイコン（右クリック → Exit）で終了してから起動してください。\n\
    トレイにアイコンがないのに起動できない場合は、前回のドライバが終了処理の途中で止まっています。\
    タスクマネージャーで tartarus_driver.exe を終了するか、PCを再起動してください。";

/// Shows the message as a dialog (tray mode has no console to print to).
pub fn show_dialog(text: &str) {
    let text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), w!("Tartarus Driver"), MB_OK | MB_ICONWARNING);
    }
}
