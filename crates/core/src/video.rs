//! Windows Media Foundation H.264 decoder (1080p @ 60 FPS) + native Win32 mirror window.
use std::ffi::c_void;
use std::ptr::copy_nonoverlapping;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{GUID, HSTRING, PCWSTR, w};

// Microsoft H.264 Video Decoder MFT ({62CE7E72-4C71-4D20-B15D-452831A87D9D})
const CLSID_H264_DECODER_MFT: GUID = GUID::from_u128(0x62ce7e72_4c71_4d20_b15d_452831a87d9d);
const WM_FRAME_READY: u32 = WM_APP + 10;

pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Hardware/low-latency H.264 Annex-B decoder powered by Windows Media Foundation.
pub struct H264Decoder {
    mft: IMFTransform,
    width: u32,
    height: u32,
    stride: i32,
    com_ok: bool,
    mf_ok: bool,
}

impl H264Decoder {
    pub fn new(width: u32, height: u32) -> Result<Self, String> {
        unsafe {
            let com_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
            if !mf_ok {
                if com_ok {
                    CoUninitialize();
                }
                return Err(String::from("MFStartup failed"));
            }

            let mft: IMFTransform = CoCreateInstance(&CLSID_H264_DECODER_MFT, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("Failed to create Windows H.264 decoder: {e}"))?;

            if let Ok(attrs) = mft.GetAttributes() {
                let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            }

            let in_type = MFCreateMediaType().map_err(|e| e.to_string())?;
            in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(|e| e.to_string())?;
            in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).map_err(|e| e.to_string())?;
            let packed = ((u64::from(width)) << 32) | u64::from(height);
            let _ = in_type.SetUINT64(&MF_MT_FRAME_SIZE, packed);
            mft.SetInputType(0, &in_type, 0).map_err(|e| format!("SetInputType failed: {e}"))?;

            let mut dec = Self { mft, width, height, stride: width as i32, com_ok, mf_ok };
            dec.configure_nv12_output()?;
            let _ = dec.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
            let _ = dec.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
            Ok(dec)
        }
    }

    fn configure_nv12_output(&mut self) -> Result<(), String> {
        unsafe {
            for idx in 0..16 {
                let Ok(out_type) = self.mft.GetOutputAvailableType(0, idx) else { break };
                let Ok(sub) = out_type.GetGUID(&MF_MT_SUBTYPE) else { continue };
                if sub == MFVideoFormat_NV12 {
                    self.mft.SetOutputType(0, &out_type, 0).map_err(|e| e.to_string())?;
                    if let Ok(sz) = out_type.GetUINT64(&MF_MT_FRAME_SIZE) {
                        let w = (sz >> 32) as u32;
                        let h = (sz & 0xffff_ffff) as u32;
                        if w > 0 && h > 0 {
                            self.width = w;
                            self.height = h;
                        }
                    }
                    self.stride = out_type
                        .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                        .map(|v| v as i32)
                        .unwrap_or(self.width as i32)
                        .abs()
                        .max(self.width as i32);
                    return Ok(());
                }
            }
            Err(String::from("NV12 output type not offered by H.264 decoder"))
        }
    }

    pub fn decode(&mut self, annex_b: &[u8], pts_us: u64) -> Result<Vec<DecodedFrame>, String> {
        if annex_b.is_empty() {
            return Ok(Vec::new());
        }
        unsafe {
            let sample = MFCreateSample().map_err(|e| e.to_string())?;
            let buf = MFCreateMemoryBuffer(annex_b.len() as u32).map_err(|e| e.to_string())?;
            let mut ptr = std::ptr::null_mut();
            buf.Lock(&mut ptr, None, None).map_err(|e| e.to_string())?;
            copy_nonoverlapping(annex_b.as_ptr(), ptr, annex_b.len());
            buf.Unlock().map_err(|e| e.to_string())?;
            buf.SetCurrentLength(annex_b.len() as u32).map_err(|e| e.to_string())?;
            sample.AddBuffer(&buf).map_err(|e| e.to_string())?;
            let _ = sample.SetSampleTime((pts_us * 10) as i64);

            let _ = self.mft.ProcessInput(0, &sample, 0);

            let mut frames = Vec::new();
            for _ in 0..8 {
                let info = self.mft.GetOutputStreamInfo(0).map_err(|e| e.to_string())?;
                let provides = (info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32)) != 0;
                let out_sample = if provides {
                    None
                } else {
                    let s = MFCreateSample().map_err(|e| e.to_string())?;
                    let b = MFCreateMemoryBuffer(info.cbSize.max(self.width * self.height * 2)).map_err(|e| e.to_string())?;
                    s.AddBuffer(&b).map_err(|e| e.to_string())?;
                    Some(s)
                };

                let mut out_buf = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: std::mem::ManuallyDrop::new(out_sample),
                    dwStatus: 0,
                    pEvents: std::mem::ManuallyDrop::new(None),
                }];
                let mut status = 0u32;
                let hr = self.mft.ProcessOutput(0, &mut out_buf, &mut status);
                let sample_out = std::mem::ManuallyDrop::into_inner(out_buf[0].pSample.clone());
                let _events = std::mem::ManuallyDrop::into_inner(out_buf[0].pEvents.clone());

                match hr {
                    Ok(()) => {
                        if let Some(s) = sample_out
                            && let Ok(mb) = s.ConvertToContiguousBuffer()
                        {
                            let mut p = std::ptr::null_mut();
                            let mut cur_len = 0u32;
                            if mb.Lock(&mut p, None, Some(&mut cur_len)).is_ok() {
                                let nv12 = std::slice::from_raw_parts(p, cur_len as usize);
                                let bgra = nv12_to_bgra(nv12, self.width as usize, self.height as usize, self.stride as usize);
                                let _ = mb.Unlock();
                                frames.push(DecodedFrame { width: self.width, height: self.height, bgra });
                            }
                        }
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        let _ = self.configure_nv12_output();
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                    Err(_) => break,
                }
            }
            Ok(frames)
        }
    }
}

impl Drop for H264Decoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            if self.mf_ok {
                let _ = MFShutdown();
            }
            if self.com_ok {
                CoUninitialize();
            }
        }
    }
}

/// Fast BT.709 NV12 -> BGRA32 converter for crisp high-contrast 1080p 60fps presentation.
pub fn nv12_to_bgra(nv12: &[u8], w: usize, h: usize, stride: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    let uv_offset = stride * h;
    if nv12.len() < uv_offset + stride * (h / 2) {
        return out;
    }
    for y in 0..h {
        let y_row = y * stride;
        let uv_row = uv_offset + (y / 2) * stride;
        let dst_row = y * w * 4;
        for x in 0..w {
            let yv = i32::from(nv12[y_row + x]) - 16;
            let uv_idx = uv_row + (x & !1);
            let u = i32::from(nv12[uv_idx]) - 128;
            let v = i32::from(nv12[uv_idx + 1]) - 128;

            let c = yv.max(0) * 298;
            let r = ((c + 409 * v + 128) >> 8).clamp(0, 255) as u8;
            let g = ((c - 100 * u - 208 * v + 128) >> 8).clamp(0, 255) as u8;
            let b = ((c + 516 * u + 128) >> 8).clamp(0, 255) as u8;

            let di = dst_row + x * 4;
            out[di] = b;
            out[di + 1] = g;
            out[di + 2] = r;
            out[di + 3] = 255;
        }
    }
    out
}

struct SharedFrame {
    latest: Mutex<Option<DecodedFrame>>,
    closed: AtomicBool,
}

pub struct MirrorWindow {
    shared: Arc<SharedFrame>,
    hwnd_raw: Arc<Mutex<isize>>,
    thread: Option<JoinHandle<()>>,
}

impl MirrorWindow {
    pub fn open(title: String, initial_w: u32, initial_h: u32) -> Self {
        let shared = Arc::new(SharedFrame { latest: Mutex::new(None), closed: AtomicBool::new(false) });
        let hwnd_raw = Arc::new(Mutex::new(0isize));
        let s2 = Arc::clone(&shared);
        let h2 = Arc::clone(&hwnd_raw);

        let thread = std::thread::Builder::new()
            .name(String::from("levroid-mirror-win"))
            .spawn(move || run_window(title, initial_w, initial_h, s2, h2))
            .ok();

        Self { shared, hwnd_raw, thread }
    }

    pub fn present(&self, frame: DecodedFrame) {
        if let Ok(mut slot) = self.shared.latest.lock() {
            *slot = Some(frame);
        }
        if let Ok(raw) = self.hwnd_raw.lock()
            && *raw != 0
        {
            unsafe {
                let _ = PostMessageW(Some(HWND(*raw as *mut c_void)), WM_FRAME_READY, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::Acquire)
    }
}

impl Drop for MirrorWindow {
    fn drop(&mut self) {
        if let Ok(raw) = self.hwnd_raw.lock()
            && *raw != 0
        {
            unsafe {
                let _ = PostMessageW(Some(HWND(*raw as *mut c_void)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct WinState {
    shared: Arc<SharedFrame>,
    fullscreen: bool,
    saved_rect: RECT,
    saved_style: i32,
}

fn run_window(title: String, init_w: u32, init_h: u32, shared: Arc<SharedFrame>, hwnd_out: Arc<Mutex<isize>>) {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let cls = w!("LevroidMirrorWindow");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(mirror_wndproc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: CreateSolidBrush(COLORREF(0x0000_0000)),
            lpszClassName: cls,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        // Fit nicely on screen preserving phone orientation
        let max_h = (GetSystemMetrics(SM_CYSCREEN) as f32 * 0.82) as i32;
        let max_w = (GetSystemMetrics(SM_CXSCREEN) as f32 * 0.82) as i32;
        let scale = (max_w as f32 / init_w.max(360) as f32).min(max_h as f32 / init_h.max(360) as f32).min(1.0);
        let cw = ((init_w.max(360) as f32) * scale).round() as i32;
        let ch = ((init_h.max(360) as f32) * scale).round() as i32;

        let state = Box::new(WinState {
            shared: Arc::clone(&shared),
            fullscreen: false,
            saved_rect: RECT::default(),
            saved_style: 0,
        });
        let state_ptr = Box::into_raw(state);
        let wide_title = HSTRING::from(title);

        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            cls,
            PCWSTR(wide_title.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            cw + 16,
            ch + 39,
            None,
            None,
            Some(hinst),
            Some(state_ptr.cast()),
        ) else {
            let _ = Box::from_raw(state_ptr);
            shared.closed.store(true, Ordering::Release);
            return;
        };

        if let Ok(mut slot) = hwnd_out.lock() {
            *slot = hwnd.0 as isize;
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if let Ok(mut slot) = hwnd_out.lock() {
            *slot = 0;
        }
        shared.closed.store(true, Ordering::Release);
    }
}

unsafe extern "system" fn mirror_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let cs = &*(lp.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WinState;
        match msg {
            WM_ERASEBKGND => return LRESULT(1),
            WM_FRAME_READY => {
                let _ = InvalidateRect(Some(hwnd), None, false);
                return LRESULT(0);
            }
            WM_KEYDOWN if !ptr.is_null() => {
                let st = &mut *ptr;
                let vk = wp.0 as u32;
                if vk == 0x46 || (vk == 0x1B && st.fullscreen) {
                    // F or Esc toggles fullscreen
                    toggle_fullscreen(hwnd, st);
                    return LRESULT(0);
                }
            }
            WM_PAINT if !ptr.is_null() => {
                let st = &*ptr;
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut cr = RECT::default();
                let _ = GetClientRect(hwnd, &mut cr);
                let (cw, ch) = ((cr.right - cr.left).max(1), (cr.bottom - cr.top).max(1));

                let black = CreateSolidBrush(COLORREF(0x0000_0000));
                if let Ok(guard) = st.shared.latest.lock()
                    && let Some(frame) = guard.as_ref()
                {
                    let scale = (cw as f32 / frame.width as f32).min(ch as f32 / frame.height as f32);
                    let dw = ((frame.width as f32) * scale).round() as i32;
                    let dh = ((frame.height as f32) * scale).round() as i32;
                    let dx = (cw - dw) / 2;
                    let dy = (ch - dh) / 2;

                    // Fill letterbox margins only
                    if dx > 0 {
                        FillRect(dc, &RECT { left: 0, top: 0, right: dx, bottom: ch }, black);
                        FillRect(dc, &RECT { left: dx + dw, top: 0, right: cw, bottom: ch }, black);
                    }
                    if dy > 0 {
                        FillRect(dc, &RECT { left: 0, top: 0, right: cw, bottom: dy }, black);
                        FillRect(dc, &RECT { left: 0, top: dy + dh, right: cw, bottom: ch }, black);
                    }

                    let bmi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: frame.width as i32,
                            biHeight: -(frame.height as i32), // top-down DIB
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB.0,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    let _ = SetStretchBltMode(dc, HALFTONE);
                    let _ = StretchDIBits(
                        dc,
                        dx,
                        dy,
                        dw,
                        dh,
                        0,
                        0,
                        frame.width as i32,
                        frame.height as i32,
                        Some(frame.bgra.as_ptr().cast()),
                        &bmi,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                } else {
                    FillRect(dc, &cr, black);
                }
                let _ = DeleteObject(black.into());
                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            }
            WM_DESTROY => {
                if !ptr.is_null() {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    let _ = Box::from_raw(ptr);
                }
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

unsafe fn toggle_fullscreen(hwnd: HWND, st: &mut WinState) {
    unsafe {
        if !st.fullscreen {
            let _ = GetWindowRect(hwnd, &mut st.saved_rect);
            st.saved_style = GetWindowLongW(hwnd, GWL_STYLE);
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(mon, &mut mi);
            SetWindowLongW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as i32);
            let r = mi.rcMonitor;
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            );
            st.fullscreen = true;
        } else {
            SetWindowLongW(hwnd, GWL_STYLE, st.saved_style);
            let r = st.saved_rect;
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            );
            st.fullscreen = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nv12_converts_neutral_gray_cleanly() {
        let mut nv12 = vec![128u8; 4 * 4 + 4 * 2];
        // Y=128, U=128, V=128 -> ~130 gray
        for px in &mut nv12[..16] {
            *px = 128;
        }
        let bgra = nv12_to_bgra(&nv12, 4, 4, 4);
        assert_eq!(bgra.len(), 64);
        assert_eq!(bgra[3], 255);
        assert!((bgra[0] as i32 - bgra[2] as i32).abs() <= 2);
    }
}
