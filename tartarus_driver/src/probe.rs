// `probe` subcommand (fork addition): a read-only diagnostic for finding out
// what an unmapped physical control (e.g. the round profile button next to
// the indicator LEDs) actually sends to the PC. It NEVER sends any input.
//
// Two sources are watched at the same time, together covering everything
// the Tartarus Pro can deliver:
//   1. hidapi: every collection Windows lets user mode read (the analog
//      stream on Interface 1, consumer-control, vendor pages, ...). Reports
//      are logged when their content changes. For the analog report (ID
//      0x06) only key threshold crossings are logged ("key05 pressed"), plus
//      any change in the bytes after the 20 key depths.
//   2. Raw Input: the boot keyboard/mouse collections, which Windows owns
//      exclusively and hidapi cannot read. Only events whose source device
//      is the Tartarus are logged — keystrokes from any other keyboard are
//      ignored entirely, never written to the log.
//
// The device is put into the same "device mode 3" the driver uses, so what
// shows up here is what the driver itself would see.
//
//   tartarus_driver.exe probe        # 60 seconds
//   tartarus_driver.exe probe 120    # custom duration (seconds)

use crate::{eprintln, println, NUM_KEYS, PID, VID};
use hidapi::HidApi;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE,
    RAWINPUTHEADER, RIDEV_INPUTSINK, RIDI_DEVICENAME, RID_INPUT, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW, TranslateMessage,
    HWND_MESSAGE, MSG, WINDOW_EX_STYLE, WINDOW_STYLE, WM_INPUT, WNDCLASSW,
};

static START: OnceLock<Instant> = OnceLock::new();

fn t() -> f64 {
    START.get().map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.0)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

pub fn run_probe(duration_secs: u64) {
    let _ = START.set(Instant::now());
    println!("=== probe: read-only input diagnostic ({duration_secs}s) — no input is sent ===");
    println!("Press the button you want to identify a few times, slowly (press, wait ~1s, release).");

    let api = match HidApi::new() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("hidapi init failed: {e}");
            return;
        }
    };

    // 1. Inventory: every collection the device exposes, readable or not.
    println!("--- Tartarus Pro HID collections ---");
    for d in api.device_list().filter(|d| d.vendor_id() == VID && d.product_id() == PID) {
        let windows_owned = d.usage_page() == 0x0001 && (d.usage() == 0x0002 || d.usage() == 0x0006);
        println!(
            "  if{} usage_page=0x{:04X} usage=0x{:04X}{}",
            d.interface_number(),
            d.usage_page(),
            d.usage(),
            if windows_owned { "  (boot kb/mouse: Windows-owned, watched via Raw Input)" } else { "" }
        );
    }

    // Same unlock the driver sends, so the device behaves the same way.
    if let Some(ctrl) = crate::open_razer_control_device(&api) {
        let cmd = crate::build_razer_cmd(0x01, 0x00, 0x04, &[0x03, 0x00]);
        match ctrl.send_feature_report(&cmd) {
            Ok(()) => println!("Sent device-mode-3 unlock (same as the driver)."),
            Err(e) => eprintln!("WARNING: unlock command failed: {e}"),
        }
    } else {
        eprintln!("WARNING: Razer control interface not found; analog stream may not flow.");
    }

    // 2. Raw Input watcher on its own thread (needs a message loop; touches
    // no HidDevice handle, so the opening-thread restriction doesn't apply).
    std::thread::spawn(run_raw_input_thread);

    // 3. hidapi readers, on THIS thread (HID handles only deliver reports on
    // the thread that opened them — see main.rs's run_driver).
    let mut devices = Vec::new();
    for info in crate::analog_device_infos(&api) {
        match info.open_device(&api) {
            Ok(dev) => {
                let _ = dev.set_blocking_mode(false);
                let label = format!(
                    "if{} 0x{:04X}/0x{:04X}",
                    info.interface_number(),
                    info.usage_page(),
                    info.usage()
                );
                devices.push((label, dev));
            }
            Err(e) => println!(
                "  (could not open if{} 0x{:04X}/0x{:04X}: {e})",
                info.interface_number(),
                info.usage_page(),
                info.usage()
            ),
        }
    }
    println!("--- watching {} hidapi collection(s) + Raw Input ---", devices.len());

    let t_on = 100u8;
    let t_off = 80u8;
    let mut key_down = [false; NUM_KEYS];
    let mut last_report: HashMap<(usize, u8), Vec<u8>> = HashMap::new();
    let mut buf = [0u8; 128];
    let deadline = Duration::from_secs(duration_secs);
    let start = Instant::now();

    while start.elapsed() < deadline {
        for (idx, (label, dev)) in devices.iter().enumerate() {
            // Drain everything pending on this collection.
            while let Ok(len) = dev.read(&mut buf) {
                if len == 0 {
                    break;
                }
                let report = &buf[..len];
                let id = report[0];
                if id == crate::ANALOG_REPORT_ID && len > NUM_KEYS {
                    for i in 0..NUM_KEYS {
                        let depth = report[1 + i];
                        if !key_down[i] && depth > t_on {
                            key_down[i] = true;
                            println!("[t={:>7.3}s] HID {label}: key{:02} pressed (depth {depth})", t(), i + 1);
                        } else if key_down[i] && depth < t_off {
                            key_down[i] = false;
                            println!("[t={:>7.3}s] HID {label}: key{:02} released", t(), i + 1);
                        }
                    }
                    // Anything after the 20 key bytes is not used by the
                    // driver — report it if it ever changes.
                    let tail = report[1 + NUM_KEYS..].to_vec();
                    let prev = last_report.insert((idx, id), tail.clone());
                    if prev.as_ref() != Some(&tail) && (prev.is_some() || tail.iter().any(|b| *b != 0)) {
                        println!(
                            "[t={:>7.3}s] HID {label}: report 0x06 extra bytes [{}..] changed: {}",
                            t(),
                            1 + NUM_KEYS,
                            hex(&tail)
                        );
                    }
                } else {
                    let data = report.to_vec();
                    let prev = last_report.insert((idx, id), data.clone());
                    if prev.as_ref() != Some(&data) {
                        println!("[t={:>7.3}s] HID {label}: report 0x{id:02X} ({len} bytes): {}", t(), hex(&data));
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("=== probe finished ===");
}

// ---------------------------------------------------------------------------
// Raw Input (boot keyboard / mouse collections)
// ---------------------------------------------------------------------------

thread_local! {
    // device handle -> (device path, is_tartarus)
    static DEVICE_NAMES: RefCell<HashMap<isize, (String, bool)>> = RefCell::new(HashMap::new());
}

fn device_info(h: HANDLE) -> (String, bool) {
    DEVICE_NAMES.with(|cache| {
        if let Some(v) = cache.borrow().get(&(h.0 as isize)) {
            return v.clone();
        }
        let mut size = 0u32;
        unsafe {
            GetRawInputDeviceInfoW(h, RIDI_DEVICENAME, None, &mut size);
        }
        let mut name = vec![0u16; size as usize + 1];
        unsafe {
            GetRawInputDeviceInfoW(h, RIDI_DEVICENAME, Some(name.as_mut_ptr() as *mut _), &mut size);
        }
        let path = String::from_utf16_lossy(&name).trim_end_matches('\0').to_string();
        let upper = path.to_ascii_uppercase();
        let is_tartarus = upper.contains(&format!("VID_{VID:04X}")) && upper.contains(&format!("PID_{PID:04X}"));
        let v = (path, is_tartarus);
        cache.borrow_mut().insert(h.0 as isize, v.clone());
        v
    })
}

fn handle_raw_input(lparam: LPARAM) {
    let mut size = 0u32;
    let header_size = std::mem::size_of::<RAWINPUTHEADER>() as u32;
    unsafe {
        GetRawInputData(HRAWINPUT(lparam.0 as _), RID_INPUT, None, &mut size, header_size);
    }
    if size == 0 {
        return;
    }
    // u64 backing store keeps the buffer suitably aligned for RAWINPUT.
    let mut storage = vec![0u64; (size as usize).div_ceil(8).max(std::mem::size_of::<RAWINPUT>().div_ceil(8))];
    let got = unsafe {
        GetRawInputData(
            HRAWINPUT(lparam.0 as _),
            RID_INPUT,
            Some(storage.as_mut_ptr() as *mut _),
            &mut size,
            header_size,
        )
    };
    if got == u32::MAX || got == 0 {
        return;
    }
    let raw = unsafe { &*(storage.as_ptr() as *const RAWINPUT) };
    if raw.header.hDevice.is_invalid() || raw.header.hDevice.0.is_null() {
        return; // synthetic (SendInput) events have no device — not ours
    }
    let (path, is_tartarus) = device_info(raw.header.hDevice);
    if !is_tartarus {
        return; // never log other keyboards/mice
    }
    if raw.header.dwType == RIM_TYPEKEYBOARD.0 {
        let kb = unsafe { raw.data.keyboard };
        let up = kb.Flags & 0x01 != 0; // RI_KEY_BREAK
        let e0 = kb.Flags & 0x02 != 0; // RI_KEY_E0
        println!(
            "[t={:>7.3}s] RAW keyboard (Tartarus): {} vk=0x{:02X} ({}) scan=0x{:02X}{} | {path}",
            t(),
            if up { "UP  " } else { "DOWN" },
            kb.VKey,
            crate::vkname::vk_to_name(windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(kb.VKey)),
            kb.MakeCode,
            if e0 { " E0" } else { "" }
        );
    } else if raw.header.dwType == RIM_TYPEMOUSE.0 {
        let m = unsafe { raw.data.mouse };
        let flags = unsafe { m.Anonymous.Anonymous.usButtonFlags };
        let data = unsafe { m.Anonymous.Anonymous.usButtonData };
        if flags != 0 {
            println!(
                "[t={:>7.3}s] RAW mouse (Tartarus): buttonFlags=0x{flags:04X} buttonData={} | {path}",
                t(),
                data as i16
            );
        }
    }
}

unsafe extern "system" fn probe_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_INPUT {
        handle_raw_input(lparam);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn run_raw_input_thread() {
    unsafe {
        let hinstance = GetModuleHandleW(None).map(|m| HINSTANCE(m.0)).unwrap_or_default();
        let class_name = w!("TartarusProbeRawInput");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(probe_wndproc),
            hInstance: hinstance,
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            hinstance,
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("WARNING: Raw Input window creation failed: {e} (keyboard/mouse path not watched)");
                return;
            }
        };
        let devices = [
            RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd },
            RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x02, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd },
        ];
        if let Err(e) = RegisterRawInputDevices(&devices, std::mem::size_of::<RAWINPUTDEVICE>() as u32) {
            eprintln!("WARNING: RegisterRawInputDevices failed: {e} (keyboard/mouse path not watched)");
            return;
        }
        println!("Raw Input watcher ready (logs only events coming from the Tartarus).");
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
