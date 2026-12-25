//! High-DPI GDI+ / Win32 2D rendering surface with crisp QR Code drawing and full Arabic RTL BiDi support.
use levroid_core::qr::QrMatrix;
use std::ptr::null_mut;
use std::sync::OnceLock;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::*;
use windows::Win32::System::Com::IStream;
use windows::Win32::UI::Shell::SHCreateMemStream;

pub const LEFT: DRAW_TEXT_FORMAT =
    DRAW_TEXT_FORMAT(DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0 | DT_NOPREFIX.0);
pub const CENTER: DRAW_TEXT_FORMAT =
    DRAW_TEXT_FORMAT(DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0 | DT_NOPREFIX.0);

pub fn startup() {
    let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
    let mut tok = 0;
    unsafe { GdiplusStartup(&mut tok, &input, null_mut()) };
}

pub fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

pub fn hit(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn cr(rgb: u32) -> COLORREF {
    COLORREF(((rgb & 0xff) << 16) | (rgb & 0xff00) | ((rgb >> 16) & 0xff))
}

fn has_arabic(s: &str) -> bool {
    s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c) || ('\u{0750}'..='\u{077F}').contains(&c))
}

pub struct Font(HFONT);
impl Font {
    pub fn new(px: i32, weight: i32, icon: bool) -> Self {
        let mut lf = LOGFONTW {
            lfHeight: -px,
            lfWeight: weight,
            lfQuality: CLEARTYPE_QUALITY,
            ..Default::default()
        };
        let name = if icon { "Segoe MDL2 Assets" } else { "Segoe UI" };
        for (d, s) in lf.lfFaceName.iter_mut().zip(name.encode_utf16()) {
            *d = s;
        }
        Self(unsafe { CreateFontIndirectW(&lf) })
    }
}
impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}

pub struct Surface {
    pub dc: HDC,
    pub w: i32,
    pub h: i32,
    bmp: HBITMAP,
    old: HGDIOBJ,
}
impl Surface {
    pub fn new(like: HDC, w: i32, h: i32) -> Self {
        unsafe {
            let dc = CreateCompatibleDC(Some(like));
            let bmp = CreateCompatibleBitmap(like, w.max(1), h.max(1));
            let old = SelectObject(dc, bmp.into());
            Self { dc, w, h, bmp, old }
        }
    }
    pub fn copy_to(&self, dst: HDC, x: i32, y: i32) {
        unsafe {
            let _ = BitBlt(dst, x, y, self.w, self.h, Some(self.dc), 0, 0, SRCCOPY);
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

struct LogoImg(*mut GpImage);
unsafe impl Sync for LogoImg {}
unsafe impl Send for LogoImg {}

fn logo_img() -> *mut GpImage {
    static IMG: OnceLock<LogoImg> = OnceLock::new();
    IMG.get_or_init(|| {
        const BYTES: &[u8] = include_bytes!("../../../assets/logo.png");
        let mut img = null_mut();
        unsafe {
            let s: Option<IStream> = SHCreateMemStream(Some(BYTES));
            if let Some(st) = s {
                GdipLoadImageFromStream(&st, &mut img);
            }
        }
        LogoImg(img)
    })
    .0
}

fn add_round(p: *mut GpPath, r: &RECT, radius: i32) {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let d = (radius * 2).min(w).min(h).max(1);
    unsafe {
        GdipAddPathArcI(p, r.left, r.top, d, d, 180.0, 90.0);
        GdipAddPathArcI(p, r.right - d, r.top, d, d, 270.0, 90.0);
        GdipAddPathArcI(p, r.right - d, r.bottom - d, d, d, 0.0, 90.0);
        GdipAddPathArcI(p, r.left, r.bottom - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(p);
    }
}

pub struct Canvas {
    dc: HDC,
    g: *mut GpGraphics,
    flip: i32,
}
impl Canvas {
    pub fn new(to: &Surface, rtl: bool) -> Self {
        let mut g = null_mut();
        unsafe {
            GdipCreateFromHDC(to.dc, &mut g);
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
        }
        Self { dc: to.dc, g, flip: if rtl { to.w } else { 0 } }
    }

    pub fn at(&self, r: &RECT) -> RECT {
        if self.flip == 0 {
            *r
        } else {
            RECT { left: self.flip - r.right, right: self.flip - r.left, ..*r }
        }
    }

    pub fn fill(&self, r: &RECT, rgb: u32) {
        let r = self.at(r);
        unsafe {
            let b = CreateSolidBrush(cr(rgb));
            FillRect(self.dc, &r, b);
            let _ = DeleteObject(b.into());
        }
    }

    pub fn round(&self, r: &RECT, radius: i32, argb: u32) {
        let r = self.at(r);
        if r.right <= r.left || r.bottom <= r.top {
            return;
        }
        unsafe {
            let (mut brush, mut path) = (null_mut(), null_mut());
            GdipCreateSolidFill(argb, &mut brush);
            GdipCreatePath(FillModeAlternate, &mut path);
            add_round(path, &r, radius);
            GdipFillPath(self.g, brush as _, path);
            GdipDeletePath(path);
            GdipDeleteBrush(brush as _);
        }
    }

    pub fn stroke_round(&self, r: &RECT, radius: i32, width: f32, argb: u32) {
        let r = self.at(r);
        if r.right <= r.left || r.bottom <= r.top {
            return;
        }
        unsafe {
            let (mut pen, mut path) = (null_mut(), null_mut());
            GdipCreatePen1(argb, width, UnitPixel, &mut pen);
            GdipCreatePath(FillModeAlternate, &mut path);
            add_round(path, &r, radius);
            GdipDrawPath(self.g, pen, path);
            GdipDeletePath(path);
            GdipDeletePen(pen);
        }
    }

    pub fn circle(&self, cx: i32, cy: i32, radius: i32, argb: u32) {
        let r = self.at(&rect(cx - radius, cy - radius, radius * 2, radius * 2));
        unsafe {
            let mut brush = null_mut();
            GdipCreateSolidFill(argb, &mut brush);
            GdipFillEllipseI(self.g, brush as _, r.left, r.top, r.right - r.left, r.bottom - r.top);
            GdipDeleteBrush(brush as _);
        }
    }

    pub fn logo(&self, x: i32, y: i32, d: i32) {
        let img = logo_img();
        if img.is_null() {
            return;
        }
        let r = self.at(&rect(x, y, d, d));
        unsafe {
            GdipDrawImageRectI(self.g, img, r.left, r.top, r.right - r.left, r.bottom - r.top);
        }
    }

    /// Renders a razor-sharp scannable QR code centered inside `frame` (never horizontally mirrored in RTL!).
    pub fn qr_code(&self, qr: &QrMatrix, frame: &RECT, fg_rgb: u32) {
        let r = self.at(frame);
        let pad = ((r.right - r.left) / 14).max(8);
        let avail = ((r.right - r.left) - pad * 2).min((r.bottom - r.top) - pad * 2).max(qr.size as i32);
        let cell = (avail / (qr.size as i32)).max(1);
        let total = cell * (qr.size as i32);
        let ox = r.left + ((r.right - r.left) - total) / 2;
        let oy = r.top + ((r.bottom - r.top) - total) / 2;

        unsafe {
            let brush = CreateSolidBrush(cr(fg_rgb));
            for y in 0..qr.size {
                for x in 0..qr.size {
                    if qr.is_dark(x, y) {
                        let cell_r = RECT {
                            left: ox + (x as i32) * cell,
                            top: oy + (y as i32) * cell,
                            right: ox + ((x as i32) + 1) * cell,
                            bottom: oy + ((y as i32) + 1) * cell,
                        };
                        FillRect(self.dc, &cell_r, brush);
                    }
                }
            }
            let _ = DeleteObject(brush.into());
        }
    }

    pub fn text(&self, s: &str, r: &RECT, font: &Font, rgb: u32, mut flags: DRAW_TEXT_FORMAT) {
        let mut buf: Vec<u16> = s.encode_utf16().take(300).collect();
        let mut r = self.at(r);
        let arabic = has_arabic(s);
        if self.flip != 0 && (flags.0 & DT_CENTER.0) == 0 {
            if (flags.0 & DT_RIGHT.0) != 0 {
                flags = DRAW_TEXT_FORMAT((flags.0 & !DT_RIGHT.0) | DT_LEFT.0);
            } else {
                flags = DRAW_TEXT_FORMAT((flags.0 & !DT_LEFT.0) | DT_RIGHT.0);
            }
        }
        if arabic {
            flags = DRAW_TEXT_FORMAT(flags.0 | DT_RTLREADING.0);
        }
        unsafe {
            SelectObject(self.dc, font.0.into());
            SetBkMode(self.dc, TRANSPARENT);
            SetTextColor(self.dc, cr(rgb));
            DrawTextW(self.dc, &mut buf, &mut r, flags);
        }
    }

    pub fn text_width(&self, s: &str, font: &Font) -> i32 {
        let mut buf: Vec<u16> = s.encode_utf16().take(200).collect();
        if buf.is_empty() {
            return 0;
        }
        let mut r = RECT::default();
        unsafe {
            SelectObject(self.dc, font.0.into());
            DrawTextW(self.dc, &mut buf, &mut r, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
        }
        r.right
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteGraphics(self.g);
        }
    }
}
