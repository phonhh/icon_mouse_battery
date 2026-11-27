use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant, SystemTime};

use crate::win::*;

const VID: u16 = 0x373b;
const USAGE_PAGE: u16 = 0xff10;
const USAGE: u16 = 0x0001;
const CMD_GET_CONFIG: u8 = 0x82;

#[derive(Clone, Default)]
pub struct Telemetry {
    pub connected: bool,
    pub receiver: String,
    pub awake: bool,
    pub battery: Option<u8>,
    pub charging: Option<bool>,
    pub dpi_stage: Option<u8>,
    pub dpi_value: Option<u16>,
    pub rate_code: Option<u8>,
    pub updated_at: Option<SystemTime>,
}

struct Device {
    path: Vec<u16>,
    input_len: usize,
    feature_len: usize,
    name: String,
}

struct OwnedHandle(Handle);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if self.0 != 0 && self.0 != INVALID_HANDLE {
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn find_channel() -> Option<Device> {
    unsafe {
        let mut guid = Guid::default();
        HidD_GetHidGuid(&mut guid);
        let devices = SetupDiGetClassDevsW(&guid, null(), 0, 0x12);
        if devices == 0 || devices == INVALID_HANDLE {
            return None;
        }
        let found = (|| {
            let mut index = 0;
            loop {
                let mut interface = DeviceInterfaceData {
                    cbSize: std::mem::size_of::<DeviceInterfaceData>() as u32,
                    ..Default::default()
                };
                if SetupDiEnumDeviceInterfaces(devices, null(), &guid, index, &mut interface) == 0 {
                    break None;
                }
                index += 1;
                let mut needed = 0;
                SetupDiGetDeviceInterfaceDetailW(devices, &interface, null_mut(), 0, &mut needed, null_mut());
                if needed < 8 {
                    continue;
                }
                let mut detail = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
                let detail_ptr = detail.as_mut_ptr() as *mut u8;
                *(detail_ptr as *mut u32) = if std::mem::size_of::<usize>() == 8 { 8 } else { 6 };
                if SetupDiGetDeviceInterfaceDetailW(
                    devices, &interface, detail_ptr.cast(), needed, null_mut(), null_mut(),
                ) == 0 {
                    continue;
                }
                let path_ptr = detail_ptr.add(4) as *const u16;
                let max_len = (needed as usize - 4) / 2;
                let path_slice = std::slice::from_raw_parts(path_ptr, max_len);
                let path_len = path_slice.iter().position(|&c| c == 0).unwrap_or(max_len);
                let path = path_slice[..path_len].to_vec();
                let lower = String::from_utf16_lossy(&path).to_ascii_lowercase();
                if !lower.contains("vid_373b") {
                    continue;
                }
                let mut terminated = path;
                terminated.push(0);
                let handle = OwnedHandle(CreateFileW(terminated.as_ptr(), 0, 3, null(), 3, 0, 0));
                if handle.0 == 0 || handle.0 == INVALID_HANDLE {
                    continue;
                }
                let mut attrs = HiddAttributes {
                    Size: std::mem::size_of::<HiddAttributes>() as u32,
                    ..Default::default()
                };
                if HidD_GetAttributes(handle.0, &mut attrs) == 0 || attrs.VendorID != VID {
                    continue;
                }
                let mut ppd: *mut c_void = null_mut();
                if HidD_GetPreparsedData(handle.0, &mut ppd) == 0 {
                    continue;
                }
                let mut caps = HidpCaps::default();
                let status = HidP_GetCaps(ppd, &mut caps);
                HidD_FreePreparsedData(ppd);
                if status != 0x0011_0000 || caps.UsagePage != USAGE_PAGE || caps.Usage != USAGE {
                    continue;
                }
                let mut product = [0u16; 256];
                let name = if HidD_GetProductString(handle.0, product.as_mut_ptr().cast(), 512) != 0 {
                    let len = product.iter().position(|&c| c == 0).unwrap_or(product.len());
                    String::from_utf16_lossy(&product[..len]).trim().to_owned()
                } else {
                    "8K Nano Receiver".to_owned()
                };
                break Some(Device {
                    path: terminated,
                    input_len: (caps.InputReportByteLength as usize).max(1),
                    feature_len: (caps.FeatureReportByteLength as usize).max(9),
                    name,
                });
            }
        })();
        SetupDiDestroyDeviceInfoList(devices);
        found
    }
}

fn read_overlapped(handle: Handle, length: usize, timeout_ms: u32) -> Option<Vec<u8>> {
    unsafe {
        let event = OwnedHandle(CreateEventW(null(), 1, 0, null()));
        if event.0 == 0 {
            return None;
        }
        let mut ov = Overlapped { hEvent: event.0, ..Default::default() };
        let mut data = vec![0u8; length];
        let mut read = 0u32;
        if ReadFile(handle, data.as_mut_ptr().cast(), length as u32, &mut read, &mut ov) == 0 {
            if GetLastError() != 997 {
                return None;
            }
            if WaitForSingleObject(event.0, timeout_ms) != 0 {
                CancelIoEx(handle, &mut ov);
                // The kernel must stop using the stack buffer before it is freed.
                GetOverlappedResult(handle, &mut ov, &mut read, 1);
                return None;
            }
            if GetOverlappedResult(handle, &mut ov, &mut read, 0) == 0 {
                return None;
            }
        }
        data.truncate((read as usize).min(length));
        Some(data)
    }
}

fn strip_report_id(packet: &[u8]) -> &[u8] {
    if packet.first() == Some(&0) { &packet[1..] } else { packet }
}

fn parse_config_frame(frame: &[u8]) -> Option<(u8, bool, u8, u8)> {
    if frame.len() < 10 || frame[0] != CMD_GET_CONFIG || frame[9] == 0 {
        return None;
    }
    let level = frame[8] & 0x7f;
    if !(1..=100).contains(&level) {
        return None;
    }
    // Byte 1 is not the polling setting on the ATK 8K Nano config reply.
    // The current device's 1K setting is encoded as 03 at byte 5.
    Some((level, frame[8] & 0x80 != 0, frame[2].saturating_add(1), frame[5]))
}

fn capture_dpi(frame: &[u8], state: &mut Telemetry) {
    if frame.len() >= 5 && frame[0] == 0xfa {
        let dpi = u16::from_le_bytes([frame[3], frame[4]]);
        if (50..=42000).contains(&dpi) {
            state.dpi_value = Some(dpi);
        }
    }
}

pub fn poll(state: &mut Telemetry) {
    let Some(channel) = find_channel() else {
        state.connected = false;
        state.awake = false;
        state.charging = None;
        return;
    };
    state.connected = true;
    state.receiver = channel.name;
    state.awake = false;
    state.charging = None;
    unsafe {
        let handle = OwnedHandle(CreateFileW(
            channel.path.as_ptr(), 0xc000_0000, 3, null(), 3, 0x4000_0000, 0,
        ));
        if handle.0 == 0 || handle.0 == INVALID_HANDLE {
            return;
        }
        for _ in 0..6 {
            let Some(packet) = read_overlapped(handle.0, channel.input_len, 20) else { break };
            capture_dpi(strip_report_id(&packet), state);
        }
        let mut feature = vec![0u8; channel.feature_len];
        feature[1] = CMD_GET_CONFIG;
        if HidD_SetFeature(handle.0, feature.as_ptr().cast(), feature.len() as u32) == 0 {
            return;
        }
        let deadline = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < deadline {
            let Some(packet) = read_overlapped(handle.0, channel.input_len, 150) else { continue };
            let frame = strip_report_id(&packet);
            if frame.first() == Some(&0xfa) {
                capture_dpi(frame, state);
                continue;
            }
            if let Some((battery, charging, stage, rate)) = parse_config_frame(frame) {
                state.battery = Some(battery);
                state.charging = Some(charging);
                state.dpi_stage = Some(stage);
                state.rate_code = Some(rate);
                state.awake = true;
                state.updated_at = Some(SystemTime::now());
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_config_frame;

    #[test]
    fn charging_bit_and_level_are_separate() {
        let mut frame = [0u8; 10];
        frame[0] = 0x82;
        frame[8] = 0x80 | 51;
        frame[9] = 1;
        assert_eq!(parse_config_frame(&frame), Some((51, true, 1, 0)));
        frame[8] = 51;
        assert_eq!(parse_config_frame(&frame), Some((51, false, 1, 0)));
        frame[9] = 0;
        assert_eq!(parse_config_frame(&frame), None);
    }

    #[test]
    fn real_one_k_reply_uses_byte_five_for_polling() {
        let frame = [0x82, 0x01, 0x01, 0x00, 0xff, 0x03, 0x04, 0x00, 0xce, 0x01];
        assert_eq!(parse_config_frame(&frame), Some((78, true, 2, 3)));
    }
}
