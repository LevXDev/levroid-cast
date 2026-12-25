//! Classic Windows Setup Wizard for Levroid Cast (Welcome -> License -> Folder & Tasks -> Installing -> Finish).
#![windows_subsystem = "windows"]

mod gfx;
mod work;

use gfx::*;
use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const W: i32 = 560;
const H: i32 = 424;

const FRAME: u32 = 0xc5cbd3;
const WHITE: u32 = 0xffffff;
const FOOT: u32 = 0xf3f5f6;
const PANEL: u32 = 0xf6faf8;
const LINE: u32 = 0xdce4e0;
const SIDEBAR: u32 = 0x0a1419;
const SIDEBAR_LINE: u32 = 0x162b26;
const GREEN: u32 = 0x059669;
const GREEN_HOV: u32 = 0x047857;
const GREEN_DIS: u32 = 0xa7c4b8;
const INK: u32 = 0x151e1b;
const MUTED: u32 = 0x52645d;
const BTN_BG: u32 = 0xfefefe;
const BTN_HOV: u32 = 0xeef3f1;
const BTN_BDR: u32 = 0xc0ccc6;
const DANGER: u32 = 0xd13438;

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Min,
    Close,
    Lang(bool),
    Accept,
    Browse,
    Opt(usize),
    Back,
    Next,
    Cancel,
}

#[derive(PartialEq)]
enum Step {
    Welcome,
    License,
    Options,
    Working,
    Finish,
    Failed(String),
}

enum Note {
    Prog(f32),
    Done(Result<PathBuf, String>),
}

struct Setup {
    hwnd: HWND,
    dpi: i32,
    ar: bool,
    step: Step,
    dest: PathBuf,
    accepted: bool,
    opts: [bool; 4], // [desktop, start menu, firewall, launch]
    prog: f32,
    exe: Option<PathBuf>,
    rx: Receiver<Note>,
    tx: Sender<Note>,
    hits: Vec<(RECT, Hit)>,
    hover: Option<Hit>,
    h1: Font,
    h2: Font,
    bold: Font,
    ui: Font,
    small: Font,
    icon: Font,
}

thread_local!(static S: RefCell<Option<Setup>> = const { RefCell::new(None) });

fn op(rgb: u32) -> u32 {
    0xff00_0000 | (rgb & 0x00ff_ffff)
}

impl Setup {
    fn s(&self, v: i32) -> i32 {
        v * self.dpi / 96
    }
    fn t<'a>(&self, en: &'a str, ar: &'a str) -> &'a str {
        if self.ar { ar } else { en }
    }
    fn redraw(&self) {
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn start_install(&mut self) {
        self.step = Step::Working;
        self.prog = 0.05;
        let dest = self.dest.clone();
        let [desktop, start_menu, firewall, _] = self.opts;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = work::install(&dest, desktop, start_menu, firewall, |p| {
                let _ = tx.send(Note::Prog(p));
            });
            let _ = tx.send(Note::Done(res));
        });
        self.redraw();
    }

    fn tick(&mut self) {
        let mut dirty = false;
        while let Ok(note) = self.rx.try_recv() {
            dirty = true;
            match note {
                Note::Prog(p) => self.prog = p,
                Note::Done(Ok(exe)) => {
                    self.prog = 1.0;
                    self.exe = Some(exe);
                    self.step = Step::Finish;
                }
                Note::Done(Err(e)) => self.step = Step::Failed(e),
            }
        }
        if dirty {
            self.redraw();
        }
    }

    fn click(&mut self, h: Hit) {
        match h {
            Hit::Min => unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            Hit::Close | Hit::Cancel => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            Hit::Lang(ar) => {
                self.ar = ar;
                self.redraw();
            }
            Hit::Accept => {
                self.accepted = !self.accepted;
                self.redraw();
            }
            Hit::Browse => {
                if let Some(p) = work::pick_folder(self.hwnd, &self.dest) {
                    self.dest = p;
                    self.redraw();
                }
            }
            Hit::Opt(i) => {
                self.opts[i] = !self.opts[i];
                self.redraw();
            }
            Hit::Back => {
                self.step = match self.step {
                    Step::License => Step::Welcome,
                    Step::Options => Step::License,
                    _ => Step::Welcome,
                };
                self.redraw();
            }
            Hit::Next => match self.step {
                Step::Welcome => {
                    self.step = Step::License;
                    self.redraw();
                }
                Step::License if self.accepted => {
                    self.step = Step::Options;
                    self.redraw();
                }
                Step::Options => self.start_install(),
                Step::Finish => {
                    if self.opts[3]
                        && let Some(exe) = &self.exe
                    {
                        work::launch_exe(exe);
                    }
                    unsafe {
                        let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                Step::Failed(_) => unsafe {
                    let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                },
                _ => {}
            },
        }
    }

    fn paint(&mut self, dc: HDC) {
        let (w, h) = (self.s(W), self.s(H));
        let surf = Surface::new(dc, w, h);
        let c = Canvas::new(&surf, self.ar);
        self.hits.clear();

        c.fill(&rect(0, 0, w, h), WHITE);
        let cap_h = self.s(34);
        let foot_h = self.s(54);
        c.fill(&rect(0, 0, w, cap_h), WHITE);
        c.fill(&rect(0, cap_h, w, 1), LINE);
        c.logo(self.s(12), self.s(7), self.s(20));
        c.text(self.t("Levroid Cast Setup", "تثبيت Levroid Cast"), &rect(self.s(38), 0, self.s(240), cap_h), &self.small, INK, LEFT);

        let min_r = rect(w - self.s(72), 0, self.s(36), cap_h);
        if self.hover == Some(Hit::Min) {
            c.fill(&min_r, BTN_HOV);
        }
        c.text("\u{E921}", &min_r, &self.icon, MUTED, CENTER);
        self.hits.push((c.at(&min_r), Hit::Min));

        let cls_r = rect(w - self.s(36), 0, self.s(36), cap_h);
        if self.hover == Some(Hit::Close) {
            c.fill(&cls_r, DANGER);
        }
        c.text("\u{E8BB}", &cls_r, &self.icon, if self.hover == Some(Hit::Close) { WHITE } else { MUTED }, CENTER);
        self.hits.push((c.at(&cls_r), Hit::Close));

        // Left dark emerald sidebar
        let side_w = self.s(164);
        c.fill(&rect(0, cap_h + 1, side_w, h - cap_h - foot_h - 1), SIDEBAR);
        c.fill(&rect(side_w, cap_h + 1, 1, h - cap_h - foot_h - 1), SIDEBAR_LINE);
        c.logo(self.s(48), cap_h + self.s(36), self.s(68));
        c.text("Levroid Cast", &rect(self.s(12), cap_h + self.s(114), side_w - self.s(24), self.s(24)), &self.bold, WHITE, CENTER);
        c.text(&format!("v{}", work::VERSION), &rect(self.s(12), cap_h + self.s(136), side_w - self.s(24), self.s(18)), &self.small, 0x6ee7b7, CENTER);

        let bullets = [
            self.t("• 100% Free", "• مجاني 100%"),
            self.t("• Android 1080p 60fps", "• Android 1080p 60fps"),
            self.t("• Wi-Fi QR & USB", "• Wi-Fi QR و USB"),
            self.t("• Zero Ads", "• بدون إعلانات"),
        ];
        for (i, b) in bullets.iter().enumerate() {
            c.text(b, &rect(self.s(20), cap_h + self.s(176 + (i as i32) * 24), side_w - self.s(28), self.s(20)), &self.small, 0xa7f3d0, LEFT);
        }

        // Right content area
        let cx = side_w + self.s(26);
        let cw = w - cx - self.s(24);
        let cy = cap_h + self.s(24);

        match &self.step {
            Step::Welcome => {
                c.para(
                    self.t("Welcome to the Levroid Cast Setup Wizard", "مرحباً بك في معالج تثبيت Levroid Cast"),
                    &rect(cx, cy, cw, self.s(56)),
                    &self.h1,
                    INK,
                );
                c.para(
                    self.t(
                        "This will install Levroid Cast 1.0.0 on your Windows PC.\n\nMirror any Android phone at 1080p 60 FPS with audio over Wi-Fi (QR Code) or USB cable.",
                        "سيقوم هذا المعالج بتثبيت Levroid Cast 1.0.0 على جهازك.\n\nاعرض شاشة أي هاتف Android بدقة 1080p و 60 إطار/ثانية مع الصوت عبر Wi-Fi أو كابل USB.",
                    ),
                    &rect(cx, cy + self.s(64), cw, self.s(120)),
                    &self.ui,
                    MUTED,
                );
                c.text(self.t("Language", "اللغة"), &rect(cx, cy + self.s(206), cw, self.s(20)), &self.small, MUTED, LEFT);
                let l_en = rect(cx, cy + self.s(232), self.s(96), self.s(30));
                let l_ar = rect(cx + self.s(106), cy + self.s(232), self.s(96), self.s(30));
                c.round(&l_en, self.s(6), op(if !self.ar { GREEN } else { BTN_BG }));
                c.text("English", &l_en, &self.bold, if !self.ar { WHITE } else { INK }, CENTER);
                self.hits.push((c.at(&l_en), Hit::Lang(false)));
                c.round(&l_ar, self.s(6), op(if self.ar { GREEN } else { BTN_BG }));
                c.text("العربية", &l_ar, &self.bold, if self.ar { WHITE } else { INK }, CENTER);
                self.hits.push((c.at(&l_ar), Hit::Lang(true)));
            }
            Step::License => {
                c.text(self.t("License Agreement", "اتفاقية الترخيص"), &rect(cx, cy, cw, self.s(28)), &self.h2, INK, LEFT);
                let box_r = rect(cx, cy + self.s(38), cw, self.s(186));
                c.round(&box_r, self.s(6), op(PANEL));
                c.para(
                    "Levroid Cast — Apache License 2.0\n\nFree, open-source software for Windows and Android. You may use, share, and modify this software freely under the terms of the Apache License, Version 2.0.\n\nNo telemetry, no ads, no accounts, and no paywalls.",
                    &rect(box_r.left + self.s(12), box_r.top + self.s(12), cw - self.s(24), self.s(164)),
                    &self.small,
                    MUTED,
                );
                let chk = rect(cx, cy + self.s(240), cw, self.s(26));
                let box_sq = rect(cx, cy + self.s(244), self.s(18), self.s(18));
                c.round(&box_sq, self.s(4), op(if self.accepted { GREEN } else { BTN_BDR }));
                if self.accepted {
                    c.text("✓", &box_sq, &self.small, WHITE, CENTER);
                }
                c.text(
                    self.t("I accept the Apache-2.0 license agreement", "أوافق على اتفاقية ترخيص Apache-2.0"),
                    &rect(cx + self.s(26), cy + self.s(240), cw - self.s(26), self.s(26)),
                    &self.ui,
                    INK,
                    LEFT,
                );
                self.hits.push((c.at(&chk), Hit::Accept));
            }
            Step::Options => {
                c.text(self.t("Install Folder & Options", "مجلد التثبيت والخيارات"), &rect(cx, cy, cw, self.s(28)), &self.h2, INK, LEFT);
                let inp = rect(cx, cy + self.s(40), cw - self.s(92), self.s(30));
                c.round(&inp, self.s(6), op(PANEL));
                c.text(&self.dest.to_string_lossy(), &rect(inp.left + self.s(8), inp.top, inp.right - inp.left - self.s(16), self.s(30)), &self.small, INK, LEFT);
                let brw = rect(inp.right + self.s(8), cy + self.s(40), self.s(84), self.s(30));
                c.round(&brw, self.s(6), op(if self.hover == Some(Hit::Browse) { BTN_HOV } else { BTN_BDR }));
                c.text(self.t("Browse…", "استعراض…"), &brw, &self.small, INK, CENTER);
                self.hits.push((c.at(&brw), Hit::Browse));

                let labels = [
                    self.t("Create Desktop shortcut", "إنشاء اختصار على سطح المكتب"),
                    self.t("Create Start Menu shortcut", "إنشاء اختصار في قائمة ابدأ"),
                    self.t("Allow Levroid Cast in Windows Firewall", "السماح لـ Levroid Cast في جدار حماية Windows"),
                ];
                for (i, lbl) in labels.iter().enumerate() {
                    let oy = cy + self.s(94 + (i as i32) * 38);
                    let row = rect(cx, oy, cw, self.s(28));
                    let sq = rect(cx, oy + self.s(5), self.s(18), self.s(18));
                    c.round(&sq, self.s(4), op(if self.opts[i] { GREEN } else { BTN_BDR }));
                    if self.opts[i] {
                        c.text("✓", &sq, &self.small, WHITE, CENTER);
                    }
                    c.text(lbl, &rect(cx + self.s(28), oy, cw - self.s(28), self.s(28)), &self.ui, INK, LEFT);
                    self.hits.push((c.at(&row), Hit::Opt(i)));
                }
            }
            Step::Working => {
                c.text(self.t("Installing Levroid Cast…", "جاري تثبيت Levroid Cast…"), &rect(cx, cy + self.s(40), cw, self.s(28)), &self.h2, INK, LEFT);
                let bar = rect(cx, cy + self.s(92), cw, self.s(14));
                c.round(&bar, self.s(7), op(LINE));
                let fw = ((cw as f32) * self.prog.clamp(0.05, 1.0)) as i32;
                c.round(&rect(cx, bar.top, fw, self.s(14)), self.s(7), op(GREEN));
            }
            Step::Finish => {
                c.text(self.t("Installation Complete!", "اكتمل التثبيت بنجاح!"), &rect(cx, cy, cw, self.s(30)), &self.h1, INK, LEFT);
                c.para(
                    self.t(
                        "Levroid Cast is ready on your PC. Connect your Android phone via Wi-Fi QR Code or USB cable at 1080p 60 FPS.",
                        "أصبح Levroid Cast جاهزاً على جهازك. وصّل هاتف Android عبر رمز QR على Wi-Fi أو بكابل USB بجودة 1080p و 60 إطار/ثانية.",
                    ),
                    &rect(cx, cy + self.s(46), cw, self.s(90)),
                    &self.ui,
                    MUTED,
                );
                let row = rect(cx, cy + self.s(160), cw, self.s(28));
                let sq = rect(cx, cy + self.s(165), self.s(18), self.s(18));
                c.round(&sq, self.s(4), op(if self.opts[3] { GREEN } else { BTN_BDR }));
                if self.opts[3] {
                    c.text("✓", &sq, &self.small, WHITE, CENTER);
                }
                c.text(
                    self.t("Launch Levroid Cast now", "تشغيل Levroid Cast الآن"),
                    &rect(cx + self.s(28), cy + self.s(160), cw - self.s(28), self.s(28)),
                    &self.ui,
                    INK,
                    LEFT,
                );
                self.hits.push((c.at(&row), Hit::Opt(3)));
            }
            Step::Failed(err) => {
                let msg = err.clone();
                c.text(self.t("Installation Failed", "فشل التثبيت"), &rect(cx, cy, cw, self.s(30)), &self.h2, DANGER, LEFT);
                c.para(&msg, &rect(cx, cy + self.s(46), cw, self.s(140)), &self.ui, MUTED);
            }
        }

        // Bottom Footer Bar
        let fy = h - foot_h;
        c.fill(&rect(0, fy, w, foot_h), FOOT);
        c.fill(&rect(0, fy, w, 1), LINE);

        let by = fy + self.s(12);
        let bh = self.s(30);
        let cancel_r = rect(w - self.s(102), by, self.s(86), bh);
        let next_r = rect(w - self.s(202), by, self.s(92), bh);
        let back_r = rect(w - self.s(296), by, self.s(86), bh);

        if matches!(self.step, Step::License | Step::Options) {
            c.round(&back_r, self.s(6), op(if self.hover == Some(Hit::Back) { BTN_HOV } else { BTN_BDR }));
            c.text(self.t("< Back", "السابق"), &back_r, &self.small, INK, CENTER);
            self.hits.push((c.at(&back_r), Hit::Back));
        }

        if self.step != Step::Working {
            let can_next = !matches!(self.step, Step::License) || self.accepted;
            let next_lbl = match self.step {
                Step::Options => self.t("Install", "تثبيت"),
                Step::Finish | Step::Failed(_) => self.t("Finish", "إنهاء"),
                _ => self.t("Next >", "التالي"),
            };
            let bg = if !can_next {
                GREEN_DIS
            } else if self.hover == Some(Hit::Next) {
                GREEN_HOV
            } else {
                GREEN
            };
            c.round(&next_r, self.s(6), op(bg));
            c.text(next_lbl, &next_r, &self.bold, WHITE, CENTER);
            if can_next {
                self.hits.push((c.at(&next_r), Hit::Next));
            }
        }

        if !matches!(self.step, Step::Finish | Step::Failed(_)) {
            c.round(&cancel_r, self.s(6), op(if self.hover == Some(Hit::Cancel) { BTN_HOV } else { BTN_BDR }));
            c.text(self.t("Cancel", "إلغاء"), &cancel_r, &self.small, INK, CENTER);
            self.hits.push((c.at(&cancel_r), Hit::Cancel));
        }

        // Crisp frame border
        c.fill(&rect(0, 0, w, 1), FRAME);
        c.fill(&rect(0, h - 1, w, 1), FRAME);
        c.fill(&rect(0, 0, 1, h), FRAME);
        c.fill(&rect(w - 1, 0, 1, h), FRAME);

        surf.copy_to(dc, 0, 0);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = unsafe { BeginPaint(hwnd, &mut ps) };
            S.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.paint(dc);
                }
            });
            let _ = unsafe { EndPaint(hwnd, &ps) };
            return LRESULT(0);
        }
        WM_PRINTCLIENT => {
            let dc = HDC(wp.0 as *mut c_void);
            S.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.paint(dc);
                }
            });
            return LRESULT(0);
        }
        WM_TIMER => {
            S.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.tick();
                }
            });
            return LRESULT(0);
        }
        WM_NCHITTEST => {
            let mut pt = POINT { x: (lp.0 & 0xffff) as i16 as i32, y: ((lp.0 >> 16) & 0xffff) as i16 as i32 };
            let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
            let drag = S.with(|s| {
                s.borrow().as_ref().is_some_and(|st| pt.y < st.s(34) && !st.hits.iter().any(|(r, _)| hit(r, pt.x, pt.y)))
            });
            if drag {
                return LRESULT(HTCAPTION as isize);
            }
        }
        WM_MOUSEMOVE => {
            let (x, y) = ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut tme) };
            S.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    let next = st.hits.iter().find(|(r, _)| hit(r, x, y)).map(|(_, h)| *h);
                    if next != st.hover {
                        st.hover = next;
                        st.redraw();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            S.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut()
                    && st.hover.take().is_some()
                {
                    st.redraw();
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (x, y) = ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
            S.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut()
                    && let Some(h) = st.hits.iter().find(|(r, _)| hit(r, x, y)).map(|(_, h)| *h)
                {
                    st.click(h);
                }
            });
            return LRESULT(0);
        }
        WM_DESTROY => {
            let _ = unsafe { KillTimer(Some(hwnd), 1) };
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn main() {
    if std::env::args().any(|a| a == "--uninstall") {
        let _ = work::uninstall();
        return;
    }

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    gfx::startup();

    let hinst: HINSTANCE = unsafe { GetModuleHandleW(None).unwrap_or_default().into() };
    let cls = w!("LevroidSetupWindow");
    let icon = unsafe { LoadIconW(Some(hinst), PCWSTR(1usize as *const u16)).ok() }.unwrap_or_default();
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        hInstance: hinst,
        hIcon: icon,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        lpszClassName: cls,
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let dpi = unsafe { GetDpiForSystem() as i32 }.max(96);
    let (ww, wh) = (W * dpi / 96, H * dpi / 96);
    let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_APPWINDOW,
            cls,
            w!("Levroid Cast Setup"),
            WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU,
            (sw - ww) / 2,
            (sh - wh) / 2,
            ww,
            wh,
            None,
            None,
            Some(hinst),
            None,
        )
    }
    .expect("CreateWindowExW failed");

    unsafe {
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const pref).cast(), size_of_val(&pref) as u32);
        let _ = SetTimer(Some(hwnd), 1, 60, None);
    }

    let dpi = unsafe { GetDpiForWindow(hwnd) as i32 }.max(96);
    let sc = |v: i32| v * dpi / 96;
    let (tx, rx) = channel();
    let ar = std::env::var("LEVROID_LANG").ok().is_some_and(|v| v.starts_with("ar"));

    S.with(|s| {
        *s.borrow_mut() = Some(Setup {
            hwnd,
            dpi,
            ar,
            step: Step::Welcome,
            dest: work::default_dest(),
            accepted: true,
            opts: [true, true, true, true],
            prog: 0.0,
            exe: None,
            rx,
            tx,
            hits: Vec::new(),
            hover: None,
            h1: Font::new(sc(20), 700, false),
            h2: Font::new(sc(16), 600, false),
            bold: Font::new(sc(13), 600, false),
            ui: Font::new(sc(13), 400, false),
            small: Font::new(sc(12), 400, false),
            icon: Font::new(sc(11), 400, true),
        });
    });

    let offscreen = std::env::var("LEVROID_OFFSCREEN").ok().as_deref() == Some("1");
    unsafe {
        if offscreen {
            let _ = MoveWindow(hwnd, -2400, -2400, ww, wh, true);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = UpdateWindow(hwnd);
        }
    }

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
