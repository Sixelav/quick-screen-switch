use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_LINE_JOIN_ROUND, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1CreateFactory,
    ID2D1DCRenderTarget, ID2D1Factory, ID2D1StrokeStyle,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT, DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_METRICS,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    HGDIOBJ, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::{PCWSTR, Result as WinResult, w};
use windows_numerics::Vector2;

/// Converts a 24-bit `0xRRGGBB` hex color + opacity (`0.0..=1.0`) into `D2D1_COLOR_F`.
pub const fn rgba(rgb: u32, a: f32) -> D2D1_COLOR_F {
    let r = ((rgb >> 16) & 0xFF) as f32 / 255.0;
    let g = ((rgb >> 8) & 0xFF) as f32 / 255.0;
    let b = (rgb & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F { r, g, b, a }
}

pub const fn rect_f(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

/// 32-bit top-down premultiplied BGRA DIB backing surface for `WS_EX_LAYERED` per-pixel alpha windows.
pub struct LayeredSurface {
    pub hdc: HDC,
    hbmp: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u8,
    pub width: i32,
    pub height: i32,
}

impl LayeredSurface {
    pub fn new(width: i32, height: i32) -> Option<Self> {
        let w = width.max(1);
        let h = height.max(1);
        unsafe {
            let hdc = CreateCompatibleDC(None);
            if hdc.is_invalid() {
                return None;
            }

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bits_ptr: *mut c_void = null_mut();
            let Ok(hbmp) =
                CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
            else {
                let _ = DeleteDC(hdc);
                return None;
            };
            if hbmp.is_invalid() || bits_ptr.is_null() {
                if !hbmp.is_invalid() {
                    let _ = DeleteObject(hbmp.into());
                }
                let _ = DeleteDC(hdc);
                return None;
            }

            let old_obj = SelectObject(hdc, hbmp.into());
            Some(Self {
                hdc,
                hbmp,
                old_obj,
                bits: bits_ptr.cast::<u8>(),
                width: w,
                height: h,
            })
        }
    }

    pub fn clear_transparent(&mut self) {
        let byte_len = (self.width as usize) * (self.height as usize) * 4;
        // SAFETY: `self.bits` points to `width * height * 4` bytes owned by the DIB section.
        unsafe {
            std::ptr::write_bytes(self.bits, 0, byte_len);
        }
    }

    /// Presents this surface onto a `WS_EX_LAYERED` window at `(screen_x, screen_y)` with `alpha` (`0..=255`).
    pub fn present(&self, hwnd: HWND, screen_x: i32, screen_y: i32, alpha: u8) {
        let dst_pt = POINT {
            x: screen_x,
            y: screen_y,
        };
        let size = SIZE {
            cx: self.width,
            cy: self.height,
        };
        let src_pt = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            let _ = UpdateLayeredWindow(
                hwnd,
                None,
                Some(&dst_pt),
                Some(&size),
                Some(self.hdc),
                Some(&src_pt),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.hdc.is_invalid() {
                let _ = SelectObject(self.hdc, self.old_obj);
                if !self.hbmp.is_invalid() {
                    let _ = DeleteObject(self.hbmp.into());
                }
                let _ = DeleteDC(self.hdc);
            }
        }
    }
}

/// Shared Direct2D + DirectWrite rendering engine bound to a `LayeredSurface`.
pub struct D2dEngine {
    pub factory: ID2D1Factory,
    pub dwrite: IDWriteFactory,
    pub rt: ID2D1DCRenderTarget,
    pub round_stroke: ID2D1StrokeStyle,
}

impl D2dEngine {
    pub fn new() -> WinResult<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: Default::default(),
            };
            let rt = factory.CreateDCRenderTarget(&props)?;

            let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 2.0,
                ..Default::default()
            };
            let round_stroke = factory.CreateStrokeStyle(&stroke_props, None)?;

            Ok(Self {
                factory,
                dwrite,
                rt,
                round_stroke,
            })
        }
    }

    pub fn draw_on<F>(&self, surface: &mut LayeredSurface, f: F) -> WinResult<()>
    where
        F: FnOnce(&Self) -> WinResult<()>,
    {
        surface.clear_transparent();
        let sub_rect = RECT {
            left: 0,
            top: 0,
            right: surface.width,
            bottom: surface.height,
        };
        unsafe {
            self.rt.BindDC(surface.hdc, &sub_rect)?;
            self.rt.BeginDraw();
            let clear = rgba(0x000000, 0.0);
            self.rt.Clear(Some(&clear));
            let inner_res = f(self);
            let end_res = self.rt.EndDraw(None, None);
            inner_res?;
            end_res?;
        }
        Ok(())
    }

    pub fn fill_rounded_rect(&self, rect: D2D_RECT_F, radius: f32, color: D2D1_COLOR_F) {
        unsafe {
            if let Ok(brush) = self.rt.CreateSolidColorBrush(&color, None) {
                let rr = D2D1_ROUNDED_RECT {
                    rect,
                    radiusX: radius,
                    radiusY: radius,
                };
                self.rt.FillRoundedRectangle(&rr, &brush);
            }
        }
    }

    pub fn stroke_rounded_rect(
        &self,
        rect: D2D_RECT_F,
        radius: f32,
        stroke_width: f32,
        color: D2D1_COLOR_F,
    ) {
        unsafe {
            if let Ok(brush) = self.rt.CreateSolidColorBrush(&color, None) {
                let rr = D2D1_ROUNDED_RECT {
                    rect,
                    radiusX: radius,
                    radiusY: radius,
                };
                self.rt
                    .DrawRoundedRectangle(&rr, &brush, stroke_width, None);
            }
        }
    }

    pub fn draw_line(&self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: D2D1_COLOR_F) {
        unsafe {
            if let Ok(brush) = self.rt.CreateSolidColorBrush(&color, None) {
                self.rt.DrawLine(
                    Vector2 { X: x1, Y: y1 },
                    Vector2 { X: x2, Y: y2 },
                    &brush,
                    width,
                    Some(&self.round_stroke),
                );
            }
        }
    }

    /// Soft concentric drop-shadow behind floating Apple Dynamic Island pills and popups.
    pub fn draw_soft_shadow(&self, rect: D2D_RECT_F, radius: f32, spread: f32, max_alpha: f32) {
        let steps = 6;
        for i in (1..=steps).rev() {
            let t = i as f32 / steps as f32;
            let grow = spread * t;
            let y_off = spread * 0.32 * t;
            let alpha = max_alpha * (1.0 - t * 0.72) / (steps as f32 * 0.55);
            let r = rect_f(
                rect.left - grow,
                rect.top - grow * 0.65 + y_off,
                rect.right + grow,
                rect.bottom + grow + y_off,
            );
            self.fill_rounded_rect(r, radius + grow, rgba(0x000000, alpha.clamp(0.0, 1.0)));
        }
    }

    /// Draws a circular countdown ring (`progress` in `0.0..=1.0`, starting at 12 o'clock `-90°`).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_progress_ring(
        &self,
        cx: f32,
        cy: f32,
        radius: f32,
        stroke_width: f32,
        progress: f32,
        track_color: D2D1_COLOR_F,
        ring_color: D2D1_COLOR_F,
    ) {
        unsafe {
            if let Ok(track_brush) = self.rt.CreateSolidColorBrush(&track_color, None) {
                let ellipse = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                    point: Vector2 { X: cx, Y: cy },
                    radiusX: radius,
                    radiusY: radius,
                };
                self.rt
                    .DrawEllipse(&ellipse, &track_brush, stroke_width, None);
            }

            let clamped = progress.clamp(0.0, 1.0);
            if clamped <= 0.003 {
                return;
            }
            if clamped >= 0.998 {
                if let Ok(ring_brush) = self.rt.CreateSolidColorBrush(&ring_color, None) {
                    let ellipse = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: Vector2 { X: cx, Y: cy },
                        radiusX: radius,
                        radiusY: radius,
                    };
                    self.rt
                        .DrawEllipse(&ellipse, &ring_brush, stroke_width, None);
                }
                return;
            }

            let Ok(ring_brush) = self.rt.CreateSolidColorBrush(&ring_color, None) else {
                return;
            };
            let Ok(geom) = self.factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geom.Open() else {
                return;
            };

            let start_angle = -std::f32::consts::FRAC_PI_2;
            let sweep = clamped * std::f32::consts::TAU;
            let end_angle = start_angle + sweep;

            let start_pt = Vector2 {
                X: cx + radius * start_angle.cos(),
                Y: cy + radius * start_angle.sin(),
            };
            let end_pt = Vector2 {
                X: cx + radius * end_angle.cos(),
                Y: cy + radius * end_angle.sin(),
            };

            sink.BeginFigure(start_pt, D2D1_FIGURE_BEGIN_HOLLOW);
            let arc = D2D1_ARC_SEGMENT {
                point: end_pt,
                size: D2D_SIZE_F {
                    width: radius,
                    height: radius,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if sweep > std::f32::consts::PI {
                    D2D1_ARC_SIZE_LARGE
                } else {
                    D2D1_ARC_SIZE_SMALL
                },
            };
            sink.AddArc(&arc);
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                self.rt
                    .DrawGeometry(&geom, &ring_brush, stroke_width, Some(&self.round_stroke));
            }
        }
    }

    pub fn text_format(
        &self,
        mono: bool,
        size_px: f32,
        weight: u32,
        align: DWRITE_TEXT_ALIGNMENT,
        para_align: DWRITE_PARAGRAPH_ALIGNMENT,
    ) -> WinResult<IDWriteTextFormat> {
        let family: PCWSTR = if mono { w!("Consolas") } else { w!("Segoe UI") };
        unsafe {
            let fmt = self.dwrite.CreateTextFormat(
                family,
                None,
                DWRITE_FONT_WEIGHT(weight as i32),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size_px,
                w!("en-US"),
            )?;
            fmt.SetTextAlignment(align)?;
            fmt.SetParagraphAlignment(para_align)?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let ellipsis = self.dwrite.CreateEllipsisTrimmingSign(&fmt)?;
            let _ = fmt.SetTrimming(&trimming, &ellipsis);
            Ok(fmt)
        }
    }

    pub fn measure_text_width(&self, text: &str, format: &IDWriteTextFormat) -> f32 {
        let wide: Vec<u16> = text.encode_utf16().collect();
        if wide.is_empty() {
            return 0.0;
        }
        unsafe {
            if let Ok(layout) = self.dwrite.CreateTextLayout(&wide, format, 4096.0, 256.0) {
                let mut metrics = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut metrics).is_ok() {
                    return metrics.widthIncludingTrailingWhitespace.ceil();
                }
            }
        }
        (text.chars().count() as f32) * 8.0
    }

    pub fn draw_text(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        rect: D2D_RECT_F,
        color: D2D1_COLOR_F,
    ) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        if wide.is_empty() {
            return;
        }
        unsafe {
            if let Ok(brush) = self.rt.CreateSolidColorBrush(&color, None) {
                self.rt.DrawText(
                    &wide,
                    format,
                    &rect,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    Default::default(),
                );
            }
        }
    }
}
