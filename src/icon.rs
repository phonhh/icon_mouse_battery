use std::ffi::c_void;
use std::ptr::{null, null_mut};

use crate::hid::Telemetry;
use crate::win::*;

const SIZE: usize = 64;
const WHITE: u32 = 0xfff8_fafc;
const INK: u32 = 0xff17_2435;
const CHARGE: u32 = 0xff12_d9b0;
const GREEN: u32 = 0xff37_ce75;
const AMBER: u32 = 0xffff_b02e;
const RED: u32 = 0xffff_5964;
const MUTED: u32 = 0xff9b_a7b7;

fn inside_round_rect(px: i32, py: i32, x: i32, y: i32, w: i32, h: i32, radius: i32) -> bool {
    if px < x || py < y || px >= x + w || py >= y + h { return false; }
    let cx = px.clamp(x + radius, x + w - radius - 1);
    let cy = py.clamp(y + radius, y + h - radius - 1);
    let dx = px - cx;
    let dy = py - cy;
    dx * dx + dy * dy <= radius * radius
}

fn round_rect(pixels: &mut [u32], x: i32, y: i32, w: i32, h: i32, radius: i32, color: u32) {
    for py in y.max(0)..(y + h).min(SIZE as i32) {
        for px in x.max(0)..(x + w).min(SIZE as i32) {
            if inside_round_rect(px, py, x, y, w, h, radius) {
                pixels[py as usize * SIZE + px as usize] = color;
            }
        }
    }
}

fn in_polygon(px: i32, py: i32, points: &[(i32, i32)]) -> bool {
    let mut inside = false;
    let mut previous = points.len() - 1;
    for current in 0..points.len() {
        let (x1, y1) = points[current];
        let (x2, y2) = points[previous];
        if (y1 > py) != (y2 > py) {
            let crossing = x1 as f64 + (py - y1) as f64 * (x2 - x1) as f64 / (y2 - y1) as f64;
            if (px as f64) < crossing { inside = !inside; }
        }
        previous = current;
    }
    inside
}

fn polygon(pixels: &mut [u32], points: &[(i32, i32)], color: u32) {
    for y in 0..SIZE as i32 {
        for x in 0..SIZE as i32 {
            if in_polygon(x, y, points) {
                pixels[y as usize * SIZE + x as usize] = color;
            }
        }
    }
}

fn paint_battery(state: &Telemetry, light_taskbar: bool) -> Vec<u32> {
    let mut pixels = vec![0u32; SIZE * SIZE];
    let connected = state.connected;
    let shell = if !connected { MUTED } else if light_taskbar { INK } else { WHITE };
    // Clear, recognisable 16 px silhouette based on the outline style used by Lucide.
    round_rect(&mut pixels, 2, 15, 54, 36, 6, shell);
    round_rect(&mut pixels, 6, 19, 46, 28, 3, 0);
    round_rect(&mut pixels, 56, 26, 6, 14, 2, shell);

    if connected {
        if let Some(level) = state.battery {
            let fill = match state.charging {
                Some(true) => CHARGE,
                _ if level <= 20 => RED,
                _ if level < 50 => AMBER,
                _ => GREEN,
            };
            let width = (42 * level as i32 / 100).max(2);
            for y in 21..45 {
                for x in 8..8 + width {
                    if inside_round_rect(x, y, 8, 21, 42, 24, 3) {
                        pixels[y as usize * SIZE + x as usize] = fill;
                    }
                }
            }
            // A slim highlight keeps the battery readable on both light and dark taskbars.
            for x in 10..(8 + width - 1).max(10) {
                if x < 49 { pixels[22 * SIZE + x as usize] = 0xffb8_f9dd; }
            }
        }
    }

    if state.charging == Some(true) {
        let shadow = [(35, 7), (22, 31), (31, 31), (25, 58), (47, 26), (37, 26), (44, 7)];
        let bolt = [(34, 10), (25, 29), (34, 29), (29, 53), (44, 28), (34, 28), (40, 10)];
        polygon(&mut pixels, &shadow, if light_taskbar { INK } else { 0xff0b_2730 });
        polygon(&mut pixels, &bolt, WHITE);
    } else if state.charging.is_none() {
        // The connection or charge state is temporarily unavailable.
        round_rect(&mut pixels, 28, 25, 7, 4, 1, shell);
        round_rect(&mut pixels, 31, 29, 4, 8, 1, shell);
        round_rect(&mut pixels, 31, 40, 4, 4, 1, shell);
    }
    pixels
}

pub struct IconEngine {
    token: usize,
}

impl IconEngine {
    pub fn new() -> Result<Self, String> {
        let input = GdiplusStartupInput {
            version: 1,
            debug_event_callback: null(),
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        let mut token = 0;
        let status = unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
        if status != 0 { Err(format!("GDI+ startup failed: {status}")) } else { Ok(Self { token }) }
    }

    pub fn render(&self, state: &Telemetry, light_taskbar: bool) -> Result<Handle, String> {
        let pixels = paint_battery(state, light_taskbar);
        unsafe {
            let mut bitmap: *mut c_void = null_mut();
            let status = GdipCreateBitmapFromScan0(
                SIZE as i32, SIZE as i32, (SIZE * 4) as i32, 0x26200a,
                pixels.as_ptr().cast(), &mut bitmap,
            );
            if status != 0 || bitmap.is_null() {
                return Err(format!("GDI+ bitmap failed: {status}"));
            }
            let mut icon = 0;
            let status = GdipCreateHICONFromBitmap(bitmap, &mut icon);
            GdipDisposeImage(bitmap);
            if status != 0 || icon == 0 { Err(format!("GDI+ icon failed: {status}")) } else { Ok(icon) }
        }
    }
}

impl Drop for IconEngine {
    fn drop(&mut self) {
        unsafe { GdiplusShutdown(self.token) }
    }
}

#[cfg(test)]
mod tests {
    use super::paint_battery;
    use crate::hid::Telemetry;

    #[test]
    fn charging_icon_has_distinct_bolt() {
        let mut state = Telemetry { connected: true, battery: Some(78), charging: Some(false), ..Default::default() };
        let idle = paint_battery(&state, false);
        state.charging = Some(true);
        let charging = paint_battery(&state, false);
        assert_ne!(idle, charging);
        assert_eq!(idle[10 * 64 + 34], 0);
        assert_ne!(charging[10 * 64 + 34], 0);
    }
}
