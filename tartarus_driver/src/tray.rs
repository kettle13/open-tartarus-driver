// System tray icon for the `tray` subcommand. Runs on its own thread with
// its own hidden window and message loop — the same "auxiliary thread, own
// message pump" pattern already used for the Hypershift hook thread, just
// with a real (invisible) window, because Shell_NotifyIconW needs an HWND
// that can receive the taskbar callback message and TrackPopupMenu needs a
// window to anchor the popup to.
//
// Fork: reworked around config profiles (see profiles.rs).
//   Hover tooltip: "Tartarus: <active profile>"
//   Menu (left or right click):
//     Current: <active profile>      (disabled, informational)
//     Switch  > <each profile>        (check mark on the active one)
//     Config  > New...                (configui page, new-profile form)
//               <each profile>        (configui page editing that profile)
//     Exit                            (stops the whole driver)
// "Exit" sets the same SHUTDOWN_REQUESTED flag the console Ctrl handler
// uses, so the main loop exits through its normal cleanup path (releasing
// any held key/click). The tooltip is refreshed on a 1 s timer, so it also
// follows a switch made from the configui page.

use crate::{eprintln, println, SHUTDOWN_REQUESTED};
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use windows::core::w;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, PostQuitMessage, RegisterClassExW, SetForegroundWindow,
    SetTimer, TrackPopupMenu, TranslateMessage, HICON, HMENU, IDI_APPLICATION, MF_CHECKED, MF_DISABLED, MF_GRAYED,
    MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, SW_SHOWNORMAL, TPM_LEFTALIGN, TPM_RIGHTBUTTON, WM_APP, WM_COMMAND,
    WM_DESTROY, WM_LBUTTONUP, WM_POWERBROADCAST, WM_RBUTTONUP, WM_TIMER, WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK, PBT_APMRESUMEAUTOMATIC, WNDCLASSEXW, WS_OVERLAPPED,
};

const WM_TRAYICON: u32 = WM_APP + 1;
const IDM_CURRENT: usize = 1;
const IDM_EXIT: usize = 2;
const IDM_NEW: usize = 3;
// Per-profile commands: base + index into the snapshot taken when the menu
// was built (MENU_PROFILES), so a profile list change between opening the
// menu and clicking can't mis-target.
const IDM_SWITCH_BASE: usize = 1000;
const IDM_EDIT_BASE: usize = 2000;
const MAX_MENU_PROFILES: usize = 900;
const TOOLTIP_TIMER_ID: usize = 1;
const TRAY_ICON_ID: u32 = 1;
const CLASS_NAME: PCWSTR = w!("TartarusDriverTrayWindowClass");

static MENU_PROFILES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static SHOWN_TIP: Mutex<String> = Mutex::new(String::new());

fn tooltip_text() -> String {
    format!("Tartarus: {}", crate::profiles::active())
}

fn base_nid(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        ..Default::default()
    }
}

fn set_tip(nid: &mut NOTIFYICONDATAW, text: &str) {
    nid.szTip = [0; 128];
    for (dst, src) in nid.szTip.iter_mut().take(127).zip(text.encode_utf16()) {
        *dst = src;
    }
}

/// Updates the hover tooltip if the active profile changed.
fn refresh_tooltip(hwnd: HWND) {
    let text = tooltip_text();
    let mut shown = SHOWN_TIP.lock().unwrap();
    if *shown == text {
        return;
    }
    let mut nid = base_nid(hwnd);
    nid.uFlags = NIF_TIP;
    set_tip(&mut nid, &text);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
    *shown = text;
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TRAYICON => {
            // Pre-NIM_SETVERSION(4) behavior (which we never opt into): lParam
            // is simply the mouse event code, not packed with anything else.
            let event = lparam.0 as u32;
            if event == WM_LBUTTONUP || event == WM_RBUTTONUP {
                show_context_menu(hwnd);
            }
            LRESULT(0)
        }
        // Fork: after an unlock or resume the Tartarus may have been
        // power-cycled without re-enumerating (so no read error is seen) and
        // be back in normal keyboard mode — ask the main loop to re-send the
        // mode-3 unlock.
        WM_WTSSESSION_CHANGE if wparam.0 as u32 == WTS_SESSION_UNLOCK => {
            println!("[tray] Session unlocked — re-enabling analog mode.");
            crate::request_reinit();
            LRESULT(0)
        }
        WM_POWERBROADCAST if wparam.0 as u32 == PBT_APMRESUMEAUTOMATIC => {
            println!("[tray] Resumed from sleep — re-enabling analog mode.");
            crate::request_reinit();
            LRESULT(1)
        }
        WM_TIMER => {
            refresh_tooltip(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xffff;
            let pick = |base: usize| MENU_PROFILES.lock().unwrap().get(id - base).cloned();
            match id {
                IDM_EXIT => {
                    println!("[tray] Exit selected — shutting down.");
                    SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                IDM_NEW => open_configui("/?new=1"),
                _ if (IDM_SWITCH_BASE..IDM_SWITCH_BASE + MAX_MENU_PROFILES).contains(&id) => {
                    if let Some(name) = pick(IDM_SWITCH_BASE) {
                        if let Err(e) = crate::profiles::set_active(&name) {
                            eprintln!("[tray] WARNING: could not switch to \"{name}\": {e}");
                        }
                        refresh_tooltip(hwnd);
                    }
                }
                _ if (IDM_EDIT_BASE..IDM_EDIT_BASE + MAX_MENU_PROFILES).contains(&id) => {
                    if let Some(name) = pick(IDM_EDIT_BASE) {
                        open_configui(&format!("/?profile={}", crate::profiles::percent_encode(&name)));
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let nid = base_nid(hwnd);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn append(menu: HMENU, flags: windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_FLAGS, id: usize, text: &str) {
    let wide = to_wide(text);
    unsafe {
        let _ = AppendMenuW(menu, flags, id, PCWSTR(wide.as_ptr()));
    }
}

fn show_context_menu(hwnd: HWND) {
    let active = crate::profiles::active();
    let mut profiles = crate::profiles::list();
    profiles.truncate(MAX_MENU_PROFILES);
    *MENU_PROFILES.lock().unwrap() = profiles.clone();

    unsafe {
        let (Ok(menu), Ok(switch_menu), Ok(config_menu)) = (CreatePopupMenu(), CreatePopupMenu(), CreatePopupMenu())
        else {
            return;
        };

        if profiles.is_empty() {
            append(switch_menu, MF_STRING | MF_GRAYED | MF_DISABLED, 0, "(no profiles yet)");
        }
        for (i, name) in profiles.iter().enumerate() {
            let flags = if *name == active { MF_STRING | MF_CHECKED } else { MF_STRING };
            append(switch_menu, flags, IDM_SWITCH_BASE + i, name);
        }

        append(config_menu, MF_STRING, IDM_NEW, "New...");
        if !profiles.is_empty() {
            let _ = AppendMenuW(config_menu, MF_SEPARATOR, 0, PCWSTR::null());
        }
        for (i, name) in profiles.iter().enumerate() {
            append(config_menu, MF_STRING, IDM_EDIT_BASE + i, &format!("Edit: {name}"));
        }

        append(menu, MF_STRING | MF_GRAYED | MF_DISABLED, IDM_CURRENT, &format!("Current: {active}"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        append(menu, MF_POPUP, switch_menu.0 as usize, "Switch");
        append(menu, MF_POPUP, config_menu.0 as usize, "Config");
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        append(menu, MF_STRING, IDM_EXIT, "Exit");

        let mut point = Default::default();
        let _ = GetCursorPos(&mut point);
        // Undocumented-but-required Win32 gotcha for tray-icon popup menus:
        // without bringing the (invisible) window to the foreground first,
        // TrackPopupMenu's menu can fail to close when the user clicks
        // elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_LEFTALIGN, point.x, point.y, 0, hwnd, None);
        // Destroying the parent also destroys the attached submenus.
        let _ = DestroyMenu(menu);
    }
}

// Fork: true if something on 127.0.0.1:7878 answers HTTP within 2 s (e.g.
// a separate configui.bat). Used when this process couldn't bind the port,
// so a stuck holder of the port gets a clear message instead of a browser
// tab that never loads.
fn configui_port_answers() -> bool {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;
    let addr = SocketAddr::from(([127, 0, 0, 1], 7878));
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    if s.write_all(b"GET /api/version HTTP/1.1\r\nHost: 127.0.0.1:7878\r\nConnection: close\r\n\r\n").is_err() {
        return false;
    }
    let mut head = [0u8; 12];
    matches!(s.read(&mut head), Ok(n) if n >= 5 && head.starts_with(b"HTTP/"))
}

fn open_configui(path_and_query: &str) {
    if !crate::configui::SERVER_RUNNING.load(Ordering::SeqCst) && !configui_port_answers() {
        eprintln!("[tray] configui server not running and port 7878 not answering; not opening the browser.");
        crate::instance::show_dialog(
            "設定画面を開けません。\n\n\
             設定画面用のポート (127.0.0.1:7878) を別のプログラムが使っていて、応答もありません。\n\
             前回のドライバが終了処理の途中で止まっている可能性があります。\n\n\
             タスクマネージャーで古い tartarus_driver.exe を終了するか、PCを再起動してください。\n\
             ポートが空けば、このドライバのまま5秒以内に設定画面が使えるようになります。",
        );
        return;
    }
    let url = to_wide(&format!("http://127.0.0.1:7878{path_and_query}"));
    unsafe {
        // Fire-and-forget: ShellExecuteW's return value here is an HINSTANCE
        // (legacy ABI quirk), not worth inspecting — worst case the browser
        // just doesn't open, which the user notices immediately.
        let _ = ShellExecuteW(None, w!("open"), PCWSTR(url.as_ptr()), None, None, SW_SHOWNORMAL);
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn spawn_tray_icon_thread() {
    std::thread::spawn(|| unsafe {
        let hinstance = GetModuleHandleW(None)
            .map(|m| HINSTANCE(m.0))
            .unwrap_or_default();

        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            eprintln!("[tray] WARNING: failed to register tray window class; tray icon disabled.");
            return;
        }

        let hwnd = match CreateWindowExW(
            Default::default(),
            CLASS_NAME,
            w!("Tartarus Driver"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            hinstance,
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("[tray] WARNING: failed to create tray window: {e}; tray icon disabled.");
                return;
            }
        };

        let icon: HICON = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        let mut nid = base_nid(hwnd);
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = WM_TRAYICON;
        nid.hIcon = icon;
        let tip = tooltip_text();
        set_tip(&mut nid, &tip);

        if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
            eprintln!("[tray] WARNING: failed to add tray icon.");
        } else {
            *SHOWN_TIP.lock().unwrap() = tip;
            println!("[tray] Tray icon added. Right-click for Current / Switch / Config / Exit.");
        }
        let _ = SetTimer(hwnd, TOOLTIP_TIMER_ID, 1000, None);
        if let Err(e) = windows::Win32::System::RemoteDesktop::WTSRegisterSessionNotification(
            hwnd,
            windows::Win32::System::RemoteDesktop::NOTIFY_FOR_THIS_SESSION,
        ) {
            eprintln!("[tray] WARNING: session-unlock notification unavailable: {e}");
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}
