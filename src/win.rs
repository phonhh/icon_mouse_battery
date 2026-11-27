#![allow(non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::c_void;
use std::sync::OnceLock;

pub type Handle = isize;
pub const INVALID_HANDLE: Handle = -1;
pub const HKCU: Handle = 0x8000_0001;

pub fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Guid {
    pub Data1: u32,
    pub Data2: u16,
    pub Data3: u16,
    pub Data4: [u8; 8],
}

#[repr(C)]
#[derive(Default)]
pub struct DeviceInterfaceData {
    pub cbSize: u32,
    pub InterfaceClassGuid: Guid,
    pub Flags: u32,
    pub Reserved: usize,
}

#[repr(C)]
#[derive(Default)]
pub struct HiddAttributes {
    pub Size: u32,
    pub VendorID: u16,
    pub ProductID: u16,
    pub VersionNumber: u16,
}

#[repr(C)]
#[derive(Default)]
pub struct HidpCaps {
    pub Usage: u16,
    pub UsagePage: u16,
    pub InputReportByteLength: u16,
    pub OutputReportByteLength: u16,
    pub FeatureReportByteLength: u16,
    pub Reserved: [u16; 17],
    pub NumberLinkCollectionNodes: u16,
    pub NumberInputButtonCaps: u16,
    pub NumberInputValueCaps: u16,
    pub NumberInputDataIndices: u16,
    pub NumberOutputButtonCaps: u16,
    pub NumberOutputValueCaps: u16,
    pub NumberFeatureButtonCaps: u16,
    pub NumberFeatureValueCaps: u16,
    pub NumberFeatureDataIndices: u16,
}

#[repr(C)]
#[derive(Default)]
pub struct Overlapped {
    pub Internal: usize,
    pub InternalHigh: usize,
    pub Offset: u32,
    pub OffsetHigh: u32,
    pub hEvent: Handle,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

pub type WndProc = Option<unsafe extern "system" fn(Handle, u32, usize, isize) -> isize>;

#[repr(C)]
pub struct WndClass {
    pub style: u32,
    pub lpfnWndProc: WndProc,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: Handle,
    pub hIcon: Handle,
    pub hCursor: Handle,
    pub hbrBackground: Handle,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
}

#[repr(C)]
pub struct Msg {
    pub hwnd: Handle,
    pub message: u32,
    pub wParam: usize,
    pub lParam: isize,
    pub time: u32,
    pub pt: Point,
    pub lPrivate: u32,
}

#[repr(C)]
pub struct NotifyIconData {
    pub cbSize: u32,
    pub hWnd: Handle,
    pub uID: u32,
    pub uFlags: u32,
    pub uCallbackMessage: u32,
    pub hIcon: Handle,
    pub szTip: [u16; 128],
    pub dwState: u32,
    pub dwStateMask: u32,
    pub szInfo: [u16; 256],
    pub uTimeoutOrVersion: u32,
    pub szInfoTitle: [u16; 64],
    pub dwInfoFlags: u32,
    pub guidItem: Guid,
    pub hBalloonIcon: Handle,
}

impl NotifyIconData {
    pub fn new(hwnd: Handle, icon: Handle, callback: u32) -> Self {
        let mut data: Self = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<Self>() as u32;
        data.hWnd = hwnd;
        data.uID = 1;
        data.uFlags = 0x01 | 0x02 | 0x04;
        data.uCallbackMessage = callback;
        data.hIcon = icon;
        data.set_tip("ATK A9 Pro — Đang đọc pin...");
        data
    }

    pub fn set_tip(&mut self, tip: &str) {
        self.szTip = [0; 128];
        for (slot, ch) in self.szTip.iter_mut().take(127).zip(tip.encode_utf16()) {
            *slot = ch;
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetLastError() -> u32;
    pub fn GetModuleHandleW(name: *const u16) -> Handle;
    pub fn CreateMutexW(attributes: *const c_void, initial_owner: i32, name: *const u16) -> Handle;
    pub fn CloseHandle(handle: Handle) -> i32;
    pub fn CreateFileW(path: *const u16, access: u32, share: u32, security: *const c_void, disposition: u32, flags: u32, template: Handle) -> Handle;
    pub fn CreateEventW(attributes: *const c_void, manual: i32, initial: i32, name: *const u16) -> Handle;
    pub fn ReadFile(handle: Handle, buffer: *mut c_void, length: u32, read: *mut u32, overlapped: *mut Overlapped) -> i32;
    pub fn WaitForSingleObject(handle: Handle, millis: u32) -> u32;
    pub fn GetOverlappedResult(handle: Handle, overlapped: *mut Overlapped, count: *mut u32, wait: i32) -> i32;
    pub fn CancelIoEx(handle: Handle, overlapped: *mut Overlapped) -> i32;
    pub fn LoadLibraryW(name: *const u16) -> Handle;
    pub fn GetProcAddress(module: Handle, name: *const u8) -> *const c_void;
}

#[link(name = "setupapi")]
unsafe extern "system" {
    pub fn SetupDiGetClassDevsW(guid: *const Guid, enumerator: *const u16, parent: Handle, flags: u32) -> Handle;
    pub fn SetupDiEnumDeviceInterfaces(devices: Handle, info: *const c_void, guid: *const Guid, index: u32, data: *mut DeviceInterfaceData) -> i32;
    pub fn SetupDiGetDeviceInterfaceDetailW(devices: Handle, data: *const DeviceInterfaceData, detail: *mut c_void, size: u32, required: *mut u32, info: *mut c_void) -> i32;
    pub fn SetupDiDestroyDeviceInfoList(devices: Handle) -> i32;
}

unsafe fn dynamic_address(module: &str, symbol: *const u8) -> usize {
    let dll = unsafe { LoadLibraryW(wide(module).as_ptr()) };
    assert!(dll != 0, "cannot load {module}");
    let address = unsafe { GetProcAddress(dll, symbol) };
    assert!(!address.is_null(), "missing Windows function in {module}");
    address as usize
}

macro_rules! dynamic_fn {
    ($module:literal, fn $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty) => {
        pub unsafe fn $name($($arg: $ty),*) -> $ret {
            static ADDRESS: OnceLock<usize> = OnceLock::new();
            let address = *ADDRESS.get_or_init(|| unsafe {
                dynamic_address($module, concat!(stringify!($name), "\0").as_ptr())
            });
            let function: unsafe extern "system" fn($($ty),*) -> $ret = unsafe { std::mem::transmute(address) };
            unsafe { function($($arg),*) }
        }
    };
}

dynamic_fn!("hid.dll", fn HidD_GetHidGuid(guid: *mut Guid) -> ());
dynamic_fn!("hid.dll", fn HidD_GetAttributes(handle: Handle, attributes: *mut HiddAttributes) -> u8);
dynamic_fn!("hid.dll", fn HidD_GetPreparsedData(handle: Handle, data: *mut *mut c_void) -> u8);
dynamic_fn!("hid.dll", fn HidD_FreePreparsedData(data: *mut c_void) -> u8);
dynamic_fn!("hid.dll", fn HidP_GetCaps(data: *mut c_void, caps: *mut HidpCaps) -> i32);
dynamic_fn!("hid.dll", fn HidD_SetFeature(handle: Handle, report: *const c_void, length: u32) -> u8);
dynamic_fn!("hid.dll", fn HidD_GetProductString(handle: Handle, buffer: *mut c_void, length: u32) -> u8);

#[link(name = "user32")]
unsafe extern "system" {
    pub fn RegisterClassW(class: *const WndClass) -> u16;
    pub fn RegisterWindowMessageW(name: *const u16) -> u32;
    pub fn CreateWindowExW(exstyle: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, width: i32, height: i32, parent: Handle, menu: Handle, instance: Handle, param: *const c_void) -> Handle;
    pub fn DefWindowProcW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize;
    pub fn DestroyWindow(hwnd: Handle) -> i32;
    pub fn GetMessageW(msg: *mut Msg, hwnd: Handle, min: u32, max: u32) -> i32;
    pub fn TranslateMessage(msg: *const Msg) -> i32;
    pub fn DispatchMessageW(msg: *const Msg) -> isize;
    pub fn PostQuitMessage(code: i32);
    pub fn PostMessageW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> i32;
    pub fn SetTimer(hwnd: Handle, id: usize, delay: u32, callback: *const c_void) -> usize;
    pub fn KillTimer(hwnd: Handle, id: usize) -> i32;
    pub fn DestroyIcon(icon: Handle) -> i32;
    pub fn CreatePopupMenu() -> Handle;
    pub fn AppendMenuW(menu: Handle, flags: u32, id: usize, text: *const u16) -> i32;
    pub fn TrackPopupMenu(menu: Handle, flags: u32, x: i32, y: i32, reserved: i32, hwnd: Handle, rect: *const c_void) -> u32;
    pub fn DestroyMenu(menu: Handle) -> i32;
    pub fn GetCursorPos(point: *mut Point) -> i32;
    pub fn SetForegroundWindow(hwnd: Handle) -> i32;
    pub fn MessageBoxW(hwnd: Handle, text: *const u16, caption: *const u16, flags: u32) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    pub fn Shell_NotifyIconW(message: u32, data: *const NotifyIconData) -> i32;
    pub fn ShellExecuteW(hwnd: Handle, operation: *const u16, file: *const u16, args: *const u16, directory: *const u16, show: i32) -> Handle;
}

dynamic_fn!("gdiplus.dll", fn GdiplusStartup(token: *mut usize, input: *const GdiplusStartupInput, output: *mut c_void) -> i32);
dynamic_fn!("gdiplus.dll", fn GdiplusShutdown(token: usize) -> ());
dynamic_fn!("gdiplus.dll", fn GdipCreateBitmapFromScan0(width: i32, height: i32, stride: i32, format: i32, scan: *const u8, bitmap: *mut *mut c_void) -> i32);
dynamic_fn!("gdiplus.dll", fn GdipCreateHICONFromBitmap(bitmap: *mut c_void, icon: *mut Handle) -> i32);
dynamic_fn!("gdiplus.dll", fn GdipDisposeImage(image: *mut c_void) -> i32);

#[repr(C)]
pub struct GdiplusStartupInput {
    pub version: u32,
    pub debug_event_callback: *const c_void,
    pub suppress_background_thread: i32,
    pub suppress_external_codecs: i32,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    pub fn RegOpenKeyExW(root: Handle, subkey: *const u16, options: u32, access: u32, result: *mut Handle) -> u32;
    pub fn RegCreateKeyExW(root: Handle, subkey: *const u16, reserved: u32, class: *mut u16, options: u32, access: u32, security: *const c_void, result: *mut Handle, disposition: *mut u32) -> u32;
    pub fn RegCloseKey(key: Handle) -> u32;
    pub fn RegSetValueExW(key: Handle, name: *const u16, reserved: u32, kind: u32, data: *const u8, length: u32) -> u32;
    pub fn RegQueryValueExW(key: Handle, name: *const u16, reserved: *mut u32, kind: *mut u32, data: *mut u8, length: *mut u32) -> u32;
    pub fn RegEnumKeyExW(key: Handle, index: u32, name: *mut u16, length: *mut u32, reserved: *mut u32, class: *mut u16, class_len: *mut u32, modified: *mut c_void) -> u32;
    pub fn RegDeleteValueW(key: Handle, name: *const u16) -> u32;
}
