use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

/// Synthesizes a crisp 32x32 32-bit premultiplied ARGB Apple-Blue rounded-square dual-monitor
/// tray icon in memory (zero external `.ico` file required).
pub fn create_tray_icon() -> Option<HICON> {
    const W: i32 = 32;
    const H: i32 = 32;

    unsafe {
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return None;
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: W,
                biHeight: -H, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut c_void = null_mut();
        let Ok(hbm_color) =
            CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
        else {
            let _ = DeleteDC(hdc);
            return None;
        };
        if hbm_color.is_invalid() || bits_ptr.is_null() {
            if !hbm_color.is_invalid() {
                let _ = DeleteObject(hbm_color.into());
            }
            let _ = DeleteDC(hdc);
            return None;
        }

        let old = SelectObject(hdc, hbm_color.into());
        let pixels = std::slice::from_raw_parts_mut(bits_ptr.cast::<u32>(), (W * H) as usize);

        for y in 0..H {
            for x in 0..W {
                let fx = x as f32 + 0.5;
                let fy = y as f32 + 0.5;

                // Anti-aliased rounded square badge `[2..30, 2..30]`, corner radius 7.5
                let alpha = rounded_rect_coverage(fx, fy, 2.0, 2.0, 30.0, 30.0, 7.5);
                if alpha <= 0.001 {
                    pixels[(y * W + x) as usize] = 0;
                    continue;
                }

                // Subtle vertical gradient from `#147CE5` (top) to `#0066CC` (bottom)
                let t = ((fy - 2.0) / 28.0).clamp(0.0, 1.0);
                let mut r = lerp(0x14 as f32, 0x00 as f32, t);
                let mut g = lerp(0x7C as f32, 0x66 as f32, t);
                let mut b = lerp(0xE5 as f32, 0xCC as f32, t);

                // Crisp white monitor frame `[7..25, 8..21]` + stand `[14..18, 21..24]` + base `[11..21, 24..25.8]`
                let outer_mon = rounded_rect_coverage(fx, fy, 6.5, 7.5, 25.5, 20.5, 2.4);
                let inner_mon = rounded_rect_coverage(fx, fy, 8.7, 9.7, 23.3, 18.3, 1.0);
                let frame_cov = (outer_mon - inner_mon).clamp(0.0, 1.0);

                // Diagonal split accent dot inside monitor representing dual-display switch
                let left_tile = rounded_rect_coverage(fx, fy, 10.2, 11.2, 15.6, 16.8, 0.9) * 0.92;
                let right_tile = rounded_rect_coverage(fx, fy, 16.6, 11.2, 21.8, 16.8, 0.9) * 0.48;
                let stand = rounded_rect_coverage(fx, fy, 14.6, 20.3, 17.4, 23.6, 0.4);
                let base = rounded_rect_coverage(fx, fy, 11.0, 23.2, 21.0, 25.2, 1.0);

                let white_cov = frame_cov
                    .max(left_tile)
                    .max(right_tile)
                    .max(stand)
                    .max(base)
                    .clamp(0.0, 1.0);

                r = lerp(r, 255.0, white_cov);
                g = lerp(g, 255.0, white_cov);
                b = lerp(b, 255.0, white_cov);

                let a_u8 = (alpha * 255.0).round().clamp(0.0, 255.0) as u32;
                let r_pm = ((r * alpha).round().clamp(0.0, 255.0)) as u32;
                let g_pm = ((g * alpha).round().clamp(0.0, 255.0)) as u32;
                let b_pm = ((b * alpha).round().clamp(0.0, 255.0)) as u32;

                pixels[(y * W + x) as usize] = (a_u8 << 24) | (r_pm << 16) | (g_pm << 8) | b_pm;
            }
        }

        let _ = SelectObject(hdc, old);
        let hbm_mask = CreateBitmap(W, H, 1, 1, None);

        let icon_info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };

        let hicon = CreateIconIndirect(&icon_info).ok();

        if !hbm_mask.is_invalid() {
            let _ = DeleteObject(hbm_mask.into());
        }
        let _ = DeleteObject(hbm_color.into());
        let _ = DeleteDC(hdc);

        hicon
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn rounded_rect_coverage(
    px: f32,
    py: f32,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    radius: f32,
) -> f32 {
    let cx = (left + right) * 0.5;
    let cy = (top + bottom) * 0.5;
    let hx = (right - left) * 0.5 - radius;
    let hy = (bottom - top) * 0.5 - radius;
    let qx = (px - cx).abs() - hx;
    let qy = (py - cy).abs() - hy;
    let outside = (qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0) - radius;
    (0.5 - outside).clamp(0.0, 1.0)
}
