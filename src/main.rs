#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod hid;
mod icon;
mod win;

use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;

use hid::Telemetry;
use icon::IconEngine;
use win::*;

const WM_TRAY: u32 = 0x0400 + 20;
const WM_UPDATE: u32 = 0x0400 + 21;
const WM_TIMER: u32 = 0x0113;
const WM_DESTROY: u32 = 0x0002;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_CONTEXTMENU: u32 = 0x007b;
const ID_DETAILS: u32 = 1001;
const ID_REFRESH: u32 = 1002;
const ID_WEB_HUB: u32 = 1003;
const ID_AUTOSTART: u32 = 1004;
const ID_EXIT: u32 = 1099;
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "ATK_A9_Pro_BatteryTray";
const NOTIFY_KEY: &str = r"Control Panel\NotifyIconSettings";

static APP: OnceLock<Mutex<App>> = OnceLock::new();

struct App {
    taskbar_created: u32,
    nid: NotifyIconData,
    hicon: Handle,
    tray_added: bool,
    promoted: bool,
    telemetry: Arc<Mutex<Telemetry>>,
    refresh: mpsc::Sender<()>,
    icons: IconEngine,
}

fn lock_app() -> std::sync::MutexGuard<'static, App> {
    APP.get().expect("app initialized").lock().unwrap_or_else(|e| e.into_inner())
}

fn registry_string(key: Handle, name: &str) -> Option<String> {
    let mut kind = 0u32;
    let mut len = 2048u32;
    let mut units = [0u16; 1024];
    let status = unsafe {
        RegQueryValueExW(key, wide(name).as_ptr(), null_mut(), &mut kind, units.as_mut_ptr().cast(), &mut len)
    };
    if status != 0 || !matches!(kind, 1 | 2) { return None; }
    let units = &units[..(len as usize / 2).min(units.len())];
    let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    Some(String::from_utf16_lossy(&units[..end]))
}

fn open_key(path: &str, access: u32) -> Option<Handle> {
    let mut result = 0;
    let status = unsafe { RegOpenKeyExW(HKCU, wide(path).as_ptr(), 0, access, &mut result) };
    if status == 0 { Some(result) } else { None }
}

fn current_exe() -> String {
    std::env::current_exe().unwrap_or_default().to_string_lossy().into_owned()
}

fn autostart_enabled() -> bool {
    let Some(key) = open_key(RUN_KEY, 0x20019) else { return false };
    let value = registry_string(key, RUN_NAME);
    unsafe { RegCloseKey(key) };
    value.map(|v| v.trim_matches('"').eq_ignore_ascii_case(&current_exe())).unwrap_or(false)
}

fn set_autostart(enabled: bool) -> bool {
    let mut key = 0;
    let status = unsafe {
        RegCreateKeyExW(HKCU, wide(RUN_KEY).as_ptr(), 0, null_mut(), 0, 0x20006, null(), &mut key, null_mut())
    };
    if status != 0 { return false; }
    let status = if enabled {
        let value = wide(&format!("\"{}\"", current_exe()));
        unsafe { RegSetValueExW(key, wide(RUN_NAME).as_ptr(), 0, 1, value.as_ptr().cast(), (value.len() * 2) as u32) }
    } else {
        unsafe { RegDeleteValueW(key, wide(RUN_NAME).as_ptr()) }
    };
    unsafe { RegCloseKey(key) };
    status == 0
}

fn light_taskbar() -> bool {
    let Some(key) = open_key(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", 0x20019) else {
        return false;
    };
    let mut kind = 0u32;
    let mut len = 4u32;
    let mut value = 0u32;
    let status = unsafe {
        RegQueryValueExW(key, wide("SystemUsesLightTheme").as_ptr(), null_mut(), &mut kind, (&mut value as *mut u32).cast(), &mut len)
    };
    unsafe { RegCloseKey(key) };
    status == 0 && kind == 4 && value != 0
}

fn promote_tray_icon() -> bool {
    let Some(root) = open_key(NOTIFY_KEY, 0x20019) else { return false };
    let exe = current_exe();
    let mut index = 0;
    let mut found = false;
    loop {
        let mut name = [0u16; 256];
        let mut len = name.len() as u32;
        let status = unsafe { RegEnumKeyExW(root, index, name.as_mut_ptr(), &mut len, null_mut(), null_mut(), null_mut(), null_mut()) };
        if status != 0 { break; }
        index += 1;
        let sub = String::from_utf16_lossy(&name[..len as usize]);
        let path = format!(r"{NOTIFY_KEY}\{sub}");
        let Some(key) = open_key(&path, 0x20006 | 0x20019) else { continue };
        let tooltip = registry_string(key, "InitialTooltip").unwrap_or_default();
        let icon_exe = registry_string(key, "ExecutablePath").unwrap_or_default();
        if icon_exe.eq_ignore_ascii_case(&exe) || tooltip.contains("ATK A9 Pro") {
            let promoted = 1u32;
            found |= unsafe { RegSetValueExW(key, wide("IsPromoted").as_ptr(), 0, 4, (&promoted as *const u32).cast(), 4) == 0 };
        }
        unsafe { RegCloseKey(key) };
    }
    unsafe { RegCloseKey(root) };
    found
}

fn tooltip(state: &Telemetry) -> String {
    if !state.connected {
        return "ATK A9 Pro | Chưa cắm đầu thu 2.4GHz".to_owned();
    }
    let mut text = match (state.battery, state.charging) {
        (Some(level), Some(true)) => format!("ATK A9 Pro | Pin {level}% | Đang sạc"),
        (Some(level), Some(false)) => format!("ATK A9 Pro | Pin {level}% | Không sạc"),
        (Some(level), None) => format!("ATK A9 Pro | Pin gần nhất {level}% | Chuột đang ngủ"),
        _ => "ATK A9 Pro | Đang chờ chuột phản hồi".to_owned(),
    };
    if state.awake {
        if let Some(rate) = state.rate_code.and_then(rate_label) {
            text.push_str(" | ");
            text.push_str(rate);
        }
    }
    text
}

fn rate_label(code: u8) -> Option<&'static str> {
    match code {
        0 => Some("125 Hz"), 1 => Some("250 Hz"), 2 => Some("500 Hz"),
        3 => Some("1000 Hz"), 4 => Some("2000 Hz"), 5 => Some("4000 Hz"),
        6 => Some("8000 Hz"), _ => None,
    }
}

fn detail_text(state: &Telemetry) -> String {
    let battery = state.battery.map(|n| format!("{n}%")).unwrap_or_else(|| "Chưa đọc được".to_owned());
    let charging = match state.charging {
        Some(true) => "Đang sạc",
        Some(false) => "Không sạc",
        None => "Chưa xác định (chuột đang ngủ hoặc mất kết nối)",
    };
    let dpi = state.dpi_value.map(|n| format!("{n} DPI"))
        .or_else(|| state.dpi_stage.map(|n| format!("Mức {n}")))
        .unwrap_or_else(|| "Chưa đọc được".to_owned());
    let rate = state.rate_code.and_then(rate_label).unwrap_or("Chưa đọc được");
    let age = state.updated_at.and_then(|at| at.elapsed().ok())
        .map(|elapsed| format!("{} giây trước", elapsed.as_secs()))
        .unwrap_or_else(|| "Chưa có dữ liệu".to_owned());
    format!(
        "Pin: {battery}\nTrạng thái: {charging}\nĐầu thu: {}\nDPI: {dpi}\nPolling rate: {rate}\nCập nhật: {age}",
        if state.connected { state.receiver.as_str() } else { "Chưa kết nối" },
    )
}

fn add_tray(app: &mut App) {
    app.tray_added = unsafe { Shell_NotifyIconW(0, &app.nid) } != 0;
    if app.tray_added { app.promoted = promote_tray_icon(); }
}

fn update_tray() {
    let state = {
        let app = lock_app();
        let value = app.telemetry.lock().unwrap_or_else(|e| e.into_inner()).clone();
        value
    };
    let mut app = lock_app();
    let Ok(icon) = app.icons.render(&state, light_taskbar()) else { return };
    let old = std::mem::replace(&mut app.hicon, icon);
    app.nid.hIcon = icon;
    app.nid.set_tip(&tooltip(&state));
    if app.tray_added {
        app.tray_added = unsafe { Shell_NotifyIconW(1, &app.nid) } != 0;
    }
    if !app.tray_added { add_tray(&mut app); }
    if old != 0 { unsafe { DestroyIcon(old) }; }
}

fn show_details(hwnd: Handle) {
    let state = {
        let app = lock_app();
        let value = app.telemetry.lock().unwrap_or_else(|e| e.into_inner()).clone();
        value
    };
    unsafe { MessageBoxW(hwnd, wide(&detail_text(&state)).as_ptr(), wide("ATK A9 Pro — Pin chuột").as_ptr(), 0x40) };
}

fn context_menu(hwnd: Handle) {
    let state = {
        let app = lock_app();
        let value = app.telemetry.lock().unwrap_or_else(|e| e.into_inner()).clone();
        value
    };
    unsafe {
        let menu = CreatePopupMenu();
        if menu == 0 { return; }
        let label = tooltip(&state);
        AppendMenuW(menu, 0x0001, 0, wide(&label).as_ptr());
        AppendMenuW(menu, 0x0800, 0, null());
        AppendMenuW(menu, 0, ID_DETAILS as usize, wide("Chi tiết chuột và trạng thái sạc").as_ptr());
        AppendMenuW(menu, 0, ID_REFRESH as usize, wide("Làm mới ngay").as_ptr());
        AppendMenuW(menu, 0, ID_WEB_HUB as usize, wide("Mở ATK Web Hub").as_ptr());
        AppendMenuW(menu, 0x0800, 0, null());
        AppendMenuW(menu, if autostart_enabled() { 0x0008 } else { 0 }, ID_AUTOSTART as usize, wide("Tự khởi động cùng Windows").as_ptr());
        AppendMenuW(menu, 0x0800, 0, null());
        AppendMenuW(menu, 0, ID_EXIT as usize, wide("Thoát").as_ptr());
        let mut point = Point::default();
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(menu, 0x0002 | 0x0100 | 0x0080 | 0x0020, point.x, point.y, 0, hwnd, null());
        DestroyMenu(menu);
        PostMessageW(hwnd, 0, 0, 0);
        match command {
            ID_DETAILS => show_details(hwnd),
            ID_REFRESH => { let _ = lock_app().refresh.send(()); },
            ID_WEB_HUB => { ShellExecuteW(hwnd, null(), wide("https://hub.atk.pro/").as_ptr(), null(), null(), 1); },
            ID_AUTOSTART => { set_autostart(!autostart_enabled()); },
            ID_EXIT => { DestroyWindow(hwnd); },
            _ => {},
        }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize {
    if let Some(global) = APP.get() {
        let taskbar_created = global.lock().unwrap_or_else(|e| e.into_inner()).taskbar_created;
        if msg == taskbar_created {
            let mut app = lock_app();
            app.tray_added = false;
            app.promoted = false;
            add_tray(&mut app);
            return 0;
        }
        match msg {
            WM_UPDATE => { update_tray(); return 0; },
            WM_TIMER => {
                let mut app = lock_app();
                if !app.tray_added { add_tray(&mut app); }
                else if !app.promoted { app.promoted = promote_tray_icon(); }
                return 0;
            },
            WM_TRAY => {
                match (lparam as u32) & 0xffff {
                    WM_LBUTTONUP => show_details(hwnd),
                    WM_RBUTTONUP | WM_CONTEXTMENU => context_menu(hwnd),
                    _ => {},
                }
                return 0;
            },
            WM_DESTROY => {
                let mut app = lock_app();
                unsafe {
                    KillTimer(hwnd, 1);
                    Shell_NotifyIconW(2, &app.nid);
                    if app.hicon != 0 { DestroyIcon(app.hicon); app.hicon = 0; }
                    PostQuitMessage(0);
                }
                return 0;
            },
            _ => {},
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn run() -> Result<(), String> {
    unsafe {
        let mutex = CreateMutexW(null(), 0, wide("Local\\ATK_A9_Pro_RustTray_SingleInstance").as_ptr());
        if mutex == 0 { return Err("Không thể tạo mutex".to_owned()); }
        if GetLastError() == 183 { CloseHandle(mutex); return Ok(()); }

        if !set_autostart(true) {
            return Err("Không thể đăng ký tự khởi động cùng Windows".to_owned());
        }
        let icons = IconEngine::new()?;
        let class_name = wide("ATKA9ProRustTrayWindow");
        let instance = GetModuleHandleW(null());
        let class = WndClass {
            style: 0, lpfnWndProc: Some(wnd_proc), cbClsExtra: 0, cbWndExtra: 0,
            hInstance: instance, hIcon: 0, hCursor: 0, hbrBackground: 0,
            lpszMenuName: null(), lpszClassName: class_name.as_ptr(),
        };
        if RegisterClassW(&class) == 0 { return Err("Không thể đăng ký cửa sổ khay hệ thống".to_owned()); }
        let hwnd = CreateWindowExW(0, class_name.as_ptr(), wide("ATK A9 Pro Rust Tray").as_ptr(), 0, 0, 0, 0, 0, 0, 0, instance, null());
        if hwnd == 0 { return Err("Không thể tạo cửa sổ khay hệ thống".to_owned()); }
        let state = Arc::new(Mutex::new(Telemetry::default()));
        let initial = icons.render(&state.lock().unwrap(), light_taskbar())?;
        let nid = NotifyIconData::new(hwnd, initial, WM_TRAY);
        let (refresh_tx, refresh_rx) = mpsc::channel();
        let app = App {
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            nid, hicon: initial, tray_added: false, promoted: false,
            telemetry: Arc::clone(&state), refresh: refresh_tx, icons,
        };
        APP.set(Mutex::new(app)).map_err(|_| "Ứng dụng đã khởi tạo".to_owned())?;
        { add_tray(&mut lock_app()); }
        SetTimer(hwnd, 1, 2000, null());

        std::thread::spawn(move || {
            loop {
                let have_battery = {
                    let mut current = state.lock().unwrap_or_else(|e| e.into_inner());
                    hid::poll(&mut current);
                    current.battery.is_some()
                };
                PostMessageW(hwnd, WM_UPDATE, 0, 0);
                let delay = if have_battery { 45 } else { 10 };
                let _ = refresh_rx.recv_timeout(Duration::from_secs(delay));
            }
        });

        let mut message: Msg = std::mem::zeroed();
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        CloseHandle(mutex);
        Ok(())
    }
}

fn main() {
    if let Err(error) = run() {
        unsafe { MessageBoxW(0, wide(&error).as_ptr(), wide("ATK A9 Pro Rust Tray").as_ptr(), 0x10) };
    }
}
