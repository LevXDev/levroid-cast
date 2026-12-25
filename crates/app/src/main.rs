//! Levroid Cast — High-Quality 1080p @ 60 FPS Android Screen Mirroring for Windows (Wi-Fi & USB).
#![windows_subsystem = "windows"]

mod gfx;
mod netcheck;

use gfx::*;
use levroid_core::adb::{
    self, AndroidDevice, DeviceState, EnginePaths, MirrorOptions, Transport,
};
use levroid_core::net::DEFAULT_CAST_PORT;
use levroid_core::qr::{QrMatrix, pairing_uri};
use levroid_core::receiver::{ReceiverEvent, WifiReceiver};
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::mpsc::{self, Receiver as StdRx, Sender as StdTx};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

const WIN_W: i32 = 580;
const WIN_H: i32 = 524;

const WM_WAKE: u32 = WM_APP + 1;
const WM_SHOW_SELF: u32 = WM_APP + 2;
const TIMER_POLL_ADB: usize = 1;

// Android Emerald + Matte Obsidian palette
const BG: u32 = 0x0a0f14;
const FRAME: u32 = 0x1e2e3b;
const HEADER_LINE: u32 = 0x16222d;
const CARD: u32 = 0x111922;
const CARD_BDR: u32 = 0x1f3140;
const SUB_CARD: u32 = 0x15202b;
const SUB_BDR: u32 = 0x243848;
const INK: u32 = 0xf2f7f5;
const MUTED: u32 = 0x94a8b8;
const SUBTLE: u32 = 0x5d7285;
const EMERALD: u32 = 0x10b981;
const EMERALD_HOV: u32 = 0x34d399;
const EMERALD_SOFT: u32 = 0x0b2a20;
const EMERALD_BDR: u32 = 0x1a5943;
const EMERALD_TEXT: u32 = 0x6ee7b7;
const CYAN_SOFT: u32 = 0x0c2438;
const CYAN_BDR: u32 = 0x1b4d70;
const CYAN_TEXT: u32 = 0x7dd3fc;
const AMBER: u32 = 0xf59e0b;
const AMBER_BG: u32 = 0x241b0b;
const AMBER_BDR: u32 = 0x4f3b15;
const AMBER_TEXT: u32 = 0xfcd34d;
const RED_BG: u32 = 0x2c1317;
const RED_BDR: u32 = 0x5c232b;
const RED_TEXT: u32 = 0xfca5a5;
const BTN_BG: u32 = 0x192533;
const BTN_HOV: u32 = 0x233447;
const BTN_BDR: u32 = 0x2d4257;
const PILL_BG: u32 = 0x141f2b;
const PILL_BDR: u32 = 0x243647;
const CLOSE_HOV: u32 = 0xd13438;
const WHITE: u32 = 0xffffff;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Wifi,
    Usb,
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Min,
    Close,
    Lang,
    TabWifi,
    TabUsb,
    OptRes,
    OptFps,
    OptAudio,
    OptScreenOff,
    RefreshUsb,
    DownloadEngine,
    CastDevice(usize),
    WifiSwitch(usize),
    FirewallFix,
}

enum UiMsg {
    Rx(ReceiverEvent),
    Devices(Result<Vec<AndroidDevice>, String>),
    EngineReady(Result<EnginePaths, String>),
    ActionNotice(bool, String),
    FirewallChecked(bool),
    FirewallFixed,
}

struct App {
    hwnd: HWND,
    dpi: i32,
    ar: bool,
    tab: Tab,
    pc_name: String,
    lan_ip: String,
    cast_port: u16,
    qr: Option<QrMatrix>,
    wifi_ready: bool,
    wifi_connected: Option<(String, u32, u32, u32)>,
    wifi_err: Option<String>,
    _receiver: Option<WifiReceiver>,
    engine: Option<EnginePaths>,
    downloading_engine: bool,
    devices: Vec<AndroidDevice>,
    polling_adb: bool,
    opts: MirrorOptions,
    notice: Option<(bool, String)>,
    needs_fw: bool,
    fixing_fw: bool,
    ui_rx: StdRx<UiMsg>,
    ui_tx: StdTx<UiMsg>,
    hits: Vec<(RECT, Hit)>,
    hover: Option<Hit>,
    title_f: Font,
    h2_f: Font,
    bold_f: Font,
    ui_f: Font,
    small_f: Font,
    badge_f: Font,
    icon_f: Font,
}

thread_local!(static STATE: RefCell<Option<App>> = const { RefCell::new(None) });

fn op(rgb: u32) -> u32 {
    0xff00_0000 | (rgb & 0x00ff_ffff)
}

fn post_wake(hwnd_raw: isize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut c_void)), WM_WAKE, WPARAM(0), LPARAM(0));
    }
}

pub fn pc_display_name(raw: Option<&str>) -> String {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => name.to_owned(),
        None => String::from("Levroid-PC"),
    }
}

fn local_pc_name() -> String {
    if let Ok(over) = std::env::var("LEVROID_PREVIEW_PC")
        && !over.trim().is_empty()
    {
        return over.trim().to_owned();
    }
    pc_display_name(std::env::var("COMPUTERNAME").ok().as_deref())
}

impl App {
    fn s(&self, v: i32) -> i32 {
        v * self.dpi / 96
    }

    fn t<'a>(&self, en: &'a str, ar: &'a str) -> &'a str {
        if self.ar { ar } else { en }
    }

    fn redraw(&self) {
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn rebuild_qr(&mut self) {
        let uri = pairing_uri(&self.lan_ip, self.cast_port, &self.pc_name);
        self.qr = QrMatrix::generate(&uri);
    }

    fn start_wifi_receiver(&mut self) {
        let tx = self.ui_tx.clone();
        let hwnd_raw = self.hwnd.0 as isize;
        let rx = WifiReceiver::start(self.pc_name.clone(), move |ev| {
            let _ = tx.send(UiMsg::Rx(ev));
            post_wake(hwnd_raw);
        });
        self._receiver = Some(rx);
    }

    fn start_firewall_check(&self) {
        if std::env::var("LEVROID_CLEAN_PREVIEW").ok().as_deref() == Some("1") {
            return;
        }
        let tx = self.ui_tx.clone();
        let hwnd_raw = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let needed = netcheck::needs_firewall_rule();
            let _ = tx.send(UiMsg::FirewallChecked(needed));
            post_wake(hwnd_raw);
        });
    }

    fn poll_adb_devices(&mut self) {
        if self.polling_adb {
            return;
        }
        if std::env::var("LEVROID_PREVIEW_MOCK_USB").ok().as_deref() == Some("1") {
            self.devices = vec![
                AndroidDevice {
                    serial: String::from("R5CW30LEVROID"),
                    model: String::from("Galaxy S24 Ultra"),
                    transport: Transport::Usb,
                    state: DeviceState::Ready,
                    battery: Some(89),
                    android_ver: Some(String::from("15")),
                },
                AndroidDevice {
                    serial: String::from("192.168.1.42:5555"),
                    model: String::from("Pixel 9 Pro"),
                    transport: Transport::Wifi,
                    state: DeviceState::Ready,
                    battery: Some(74),
                    android_ver: Some(String::from("15")),
                },
            ];
            return;
        }
        let Some(engine) = self.engine.clone() else { return };
        self.polling_adb = true;
        let tx = self.ui_tx.clone();
        let hwnd_raw = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let res = adb::list_devices(&engine.adb);
            let _ = tx.send(UiMsg::Devices(res));
            post_wake(hwnd_raw);
        });
    }

    fn drain_messages(&mut self) {
        let mut dirty = false;
        while let Ok(msg) = self.ui_rx.try_recv() {
            dirty = true;
            match msg {
                UiMsg::Rx(ev) => match ev {
                    ReceiverEvent::Listening { ip, port } => {
                        if let Ok(over) = std::env::var("LEVROID_PREVIEW_IP")
                            && !over.trim().is_empty()
                        {
                            self.lan_ip = over.trim().to_owned();
                        } else {
                            self.lan_ip = ip;
                        }
                        self.cast_port = port;
                        self.wifi_ready = true;
                        self.wifi_err = None;
                        self.rebuild_qr();
                    }
                    ReceiverEvent::Connected { device_name, width, height, fps } => {
                        self.wifi_connected =
                            Some((device_name, u32::from(width), u32::from(height), u32::from(fps)));
                    }
                    ReceiverEvent::Stats { width, height, fps } => {
                        if let Some((name, _, _, _)) = &self.wifi_connected {
                            self.wifi_connected = Some((name.clone(), width, height, fps));
                        }
                    }
                    ReceiverEvent::Disconnected => {
                        self.wifi_connected = None;
                    }
                    ReceiverEvent::Error(e) => {
                        self.wifi_err = Some(e);
                    }
                },
                UiMsg::Devices(res) => {
                    self.polling_adb = false;
                    if let Ok(list) = res {
                        self.devices = list;
                    }
                }
                UiMsg::EngineReady(res) => {
                    self.downloading_engine = false;
                    match res {
                        Ok(paths) => {
                            self.engine = Some(paths);
                            self.notice = Some((
                                false,
                                self.t("USB & Wi-Fi ADB engine ready!", "تم تثبيت محرك USB و Wi-Fi بنجاح!").to_owned(),
                            ));
                            self.poll_adb_devices();
                        }
                        Err(e) => {
                            self.notice = Some((true, e));
                        }
                    }
                }
                UiMsg::ActionNotice(is_err, text) => {
                    self.notice = Some((is_err, text));
                    self.poll_adb_devices();
                }
                UiMsg::FirewallChecked(needed) => {
                    self.needs_fw = needed;
                }
                UiMsg::FirewallFixed => {
                    self.fixing_fw = false;
                    self.start_firewall_check();
                }
            }
        }
        if dirty {
            self.redraw();
        }
    }

    fn click(&mut self, hit: Hit) {
        match hit {
            Hit::Min => unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            Hit::Close => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            Hit::Lang => {
                self.ar = !self.ar;
                self.redraw();
            }
            Hit::TabWifi => {
                self.tab = Tab::Wifi;
                self.notice = None;
                self.redraw();
            }
            Hit::TabUsb => {
                self.tab = Tab::Usb;
                self.notice = None;
                self.poll_adb_devices();
                self.redraw();
            }
            Hit::OptRes => {
                self.opts.max_size = if self.opts.max_size == 1920 { 0 } else { 1920 };
                self.redraw();
            }
            Hit::OptFps => {
                self.opts.max_fps = if self.opts.max_fps == 60 { 120 } else { 60 };
                self.redraw();
            }
            Hit::OptAudio => {
                self.opts.audio = !self.opts.audio;
                self.redraw();
            }
            Hit::OptScreenOff => {
                self.opts.turn_screen_off = !self.opts.turn_screen_off;
                self.redraw();
            }
            Hit::RefreshUsb => {
                self.notice = None;
                self.poll_adb_devices();
                self.redraw();
            }
            Hit::DownloadEngine if !self.downloading_engine => {
                self.downloading_engine = true;
                self.notice = Some((
                    false,
                    self.t("Downloading official scrcpy + ADB engine (11 MB)…", "جاري تحميل محرك USB و Wi-Fi الرسمي (11 MB)…")
                        .to_owned(),
                ));
                let tx = self.ui_tx.clone();
                let hwnd_raw = self.hwnd.0 as isize;
                std::thread::spawn(move || {
                    let res = adb::download_official_engine();
                    let _ = tx.send(UiMsg::EngineReady(res));
                    post_wake(hwnd_raw);
                });
                self.redraw();
            }
            Hit::CastDevice(idx) => {
                if let (Some(engine), Some(dev)) = (&self.engine, self.devices.get(idx)) {
                    match adb::launch_mirror(engine, dev, &self.opts) {
                        Ok(_) => {
                            let msg = if self.ar {
                                format!("بدأ البث لـ {} ({} FPS)", dev.model, self.opts.max_fps)
                            } else {
                                format!("Mirroring {} at {} FPS", dev.model, self.opts.max_fps)
                            };
                            self.notice = Some((false, msg));
                        }
                        Err(e) => {
                            self.notice = Some((true, e));
                        }
                    }
                    self.redraw();
                }
            }
            Hit::WifiSwitch(idx) => {
                if let (Some(engine), Some(dev)) = (self.engine.clone(), self.devices.get(idx).cloned()) {
                    let tx = self.ui_tx.clone();
                    let hwnd_raw = self.hwnd.0 as isize;
                    let ar = self.ar;
                    self.notice = Some((
                        false,
                        self.t("Switching device to Wi-Fi…", "جاري تحويل الهاتف إلى Wi-Fi…").to_owned(),
                    ));
                    std::thread::spawn(move || {
                        let res = adb::switch_usb_to_wifi(&engine.adb, &dev.serial);
                        let msg = match res {
                            Ok(ep) => UiMsg::ActionNotice(
                                false,
                                if ar {
                                    format!("تم التوصيل لاسلكياً ({ep}) — يمكنك فصل الكابل الآن!")
                                } else {
                                    format!("Connected over Wi-Fi ({ep}) — unplug USB now!")
                                },
                            ),
                            Err(e) => UiMsg::ActionNotice(true, e),
                        };
                        let _ = tx.send(msg);
                        post_wake(hwnd_raw);
                    });
                    self.redraw();
                }
            }
            Hit::FirewallFix if !self.fixing_fw => {
                self.fixing_fw = true;
                let tx = self.ui_tx.clone();
                let hwnd_raw = self.hwnd.0 as isize;
                std::thread::spawn(move || {
                    let _ = netcheck::allow_in_firewall();
                    let _ = tx.send(UiMsg::FirewallFixed);
                    post_wake(hwnd_raw);
                });
                self.redraw();
            }
            _ => {}
        }
    }

    fn paint(&mut self, dc: HDC) {
        let (w, h) = (self.s(WIN_W), self.s(WIN_H));
        let surf = Surface::new(dc, w, h);
        let c = Canvas::new(&surf, self.ar);
        self.hits.clear();

        // Background + crisp 1px outer border
        c.fill(&rect(0, 0, w, h), BG);
        c.stroke_round(&rect(0, 0, w - 1, h - 1), self.s(12), 1.0, op(FRAME));

        // ── Top Bar ──
        let hdr_h = self.s(50);
        c.fill(&rect(1, hdr_h, w - 2, 1), HEADER_LINE);
        c.logo(self.s(18), self.s(12), self.s(26));
        c.text("Levroid Cast", &rect(self.s(52), self.s(13), self.s(106), self.s(24)), &self.bold_f, INK, LEFT);

        let tag_r = rect(self.s(154), self.s(16), self.s(82), self.s(19));
        c.round(&tag_r, self.s(9), op(EMERALD_SOFT));
        c.stroke_round(&tag_r, self.s(9), 1.0, op(EMERALD_BDR));
        c.text("1080p · 60fps", &tag_r, &self.badge_f, EMERALD_TEXT, CENTER);

        // Language pill + Window buttons
        let lang_r = rect(w - self.s(144), self.s(13), self.s(58), self.s(24));
        let lang_hov = self.hover == Some(Hit::Lang);
        c.round(&lang_r, self.s(6), op(if lang_hov { BTN_HOV } else { PILL_BG }));
        c.stroke_round(&lang_r, self.s(6), 1.0, op(PILL_BDR));
        c.text(if self.ar { "EN" } else { "العربية" }, &lang_r, &self.small_f, INK, CENTER);
        self.hits.push((c.at(&lang_r), Hit::Lang));

        let min_r = rect(w - self.s(76), self.s(12), self.s(30), self.s(26));
        if self.hover == Some(Hit::Min) {
            c.round(&min_r, self.s(6), op(BTN_HOV));
        }
        c.text("\u{E921}", &min_r, &self.icon_f, MUTED, CENTER);
        self.hits.push((c.at(&min_r), Hit::Min));

        let cls_r = rect(w - self.s(42), self.s(12), self.s(30), self.s(26));
        if self.hover == Some(Hit::Close) {
            c.round(&cls_r, self.s(6), op(CLOSE_HOV));
        }
        c.text("\u{E8BB}", &cls_r, &self.icon_f, if self.hover == Some(Hit::Close) { INK } else { MUTED }, CENTER);
        self.hits.push((c.at(&cls_r), Hit::Close));

        // ── Segmented Mode Switcher: Wi-Fi Cast | USB & ADB ──
        let seg_r = rect(self.s(28), self.s(64), w - self.s(56), self.s(40));
        c.round(&seg_r, self.s(11), op(CARD));
        c.stroke_round(&seg_r, self.s(11), 1.0, op(CARD_BDR));

        let half = (seg_r.right - seg_r.left - self.s(8)) / 2;
        let t1 = rect(seg_r.left + self.s(4), seg_r.top + self.s(4), half, self.s(32));
        let t2 = rect(t1.right + self.s(4), seg_r.top + self.s(4), half, self.s(32));

        let wifi_act = self.tab == Tab::Wifi;
        if wifi_act {
            c.round(&t1, self.s(8), op(EMERALD));
        } else if self.hover == Some(Hit::TabWifi) {
            c.round(&t1, self.s(8), op(BTN_BG));
        }
        c.text(
            self.t("Wi-Fi Cast (App / QR)", "البث عبر Wi-Fi (تطبيق / QR)"),
            &t1,
            &self.bold_f,
            if wifi_act { 0x041a12 } else { MUTED },
            CENTER,
        );
        self.hits.push((c.at(&t1), Hit::TabWifi));

        let usb_act = self.tab == Tab::Usb;
        if usb_act {
            c.round(&t2, self.s(8), op(EMERALD));
        } else if self.hover == Some(Hit::TabUsb) {
            c.round(&t2, self.s(8), op(BTN_BG));
        }
        c.text(
            self.t("USB & Wireless ADB (No App)", "كابل USB و Wi-Fi (بدون تطبيق)"),
            &t2,
            &self.bold_f,
            if usb_act { 0x041a12 } else { MUTED },
            CENTER,
        );
        self.hits.push((c.at(&t2), Hit::TabUsb));

        // ── Main Content Card ──
        let card_r = rect(self.s(28), self.s(118), w - self.s(56), self.s(316));
        c.round(&card_r, self.s(14), op(CARD));
        c.stroke_round(&card_r, self.s(14), 1.0, op(CARD_BDR));

        match self.tab {
            Tab::Wifi => self.paint_wifi_tab(&c, &card_r),
            Tab::Usb => self.paint_usb_tab(&c, &card_r),
        }

        // ── Locked High-Quality Spec Strip ──
        let specs = self.t(
            "1080p  ·  60 FPS  ·  H.264 GPU  ·  WASAPI Audio  ·  Wi-Fi & USB",
            "دقة 1080p\u{200F}  ·  60 إطار/ث\u{200F}  ·  تسريع GPU\u{200F}  ·  صوت  ·  Wi-Fi و USB",
        );
        c.text(specs, &rect(self.s(24), self.s(446), w - self.s(48), self.s(22)), &self.small_f, MUTED, CENTER);

        // ── Conditional Firewall Helper OR Clean Footer ──
        if self.needs_fw {
            let bar_r = rect(self.s(28), self.s(474), w - self.s(56), self.s(36));
            c.round(&bar_r, self.s(10), op(AMBER_BG));
            c.stroke_round(&bar_r, self.s(10), 1.0, op(AMBER_BDR));
            let fix_w = self.s(108);
            let fix_r = rect(bar_r.right - fix_w - self.s(6), self.s(479), fix_w, self.s(26));
            c.text(
                self.t("Windows Firewall may block Android Wi-Fi connection", "جدار الحماية قد يمنع اتصال Android عبر Wi-Fi"),
                &rect(bar_r.left + self.s(12), self.s(474), bar_r.right - bar_r.left - fix_w - self.s(24), self.s(36)),
                &self.small_f,
                AMBER_TEXT,
                LEFT,
            );
            let hov = self.hover == Some(Hit::FirewallFix);
            c.round(&fix_r, self.s(7), op(if hov { 0xfbbf24 } else { AMBER }));
            c.text(
                if self.fixing_fw { self.t("Allowing…", "جاري السماح…") } else { self.t("Allow Now", "السماح الآن") },
                &fix_r,
                &self.badge_f,
                0x1a1203,
                CENTER,
            );
            self.hits.push((c.at(&fix_r), Hit::FirewallFix));
        } else {
            c.text(
                self.t("Free & Open Source (Apache-2.0) · Android 10–15 Supported", "مجاني ومفتوح المصدر (Apache-2.0) · يدعم Android 10–15"),
                &rect(self.s(24), self.s(478), w - self.s(48), self.s(24)),
                &self.small_f,
                SUBTLE,
                CENTER,
            );
        }

        surf.copy_to(dc, 0, 0);
    }

    fn paint_wifi_tab(&mut self, c: &Canvas, card: &RECT) {
        if let Some((dev_name, mw, mh, fps)) = &self.wifi_connected {
            let cx = (card.left + card.right) / 2;
            let halo_s = self.s(68);
            let halo_r = rect(cx - halo_s / 2, card.top + self.s(42), halo_s, halo_s);
            c.round(&halo_r, self.s(18), op(EMERALD_SOFT));
            c.stroke_round(&halo_r, self.s(18), 1.5, op(EMERALD));
            c.logo(cx - self.s(22), halo_r.top + self.s(12), self.s(44));

            let title = if self.ar { format!("متصل بـ {dev_name}") } else { format!("Connected to {dev_name}") };
            c.text(&title, &rect(card.left + self.s(20), card.top + self.s(124), card.right - card.left - self.s(40), self.s(30)), &self.title_f, INK, CENTER);

            let stat = format!("{mw} × {mh}  ·  {fps} FPS  ·  Wi-Fi");
            let sw = c.text_width(&stat, &self.bold_f) + self.s(36);
            let st_r = rect(cx - sw / 2, card.top + self.s(164), sw, self.s(28));
            c.round(&st_r, self.s(14), op(EMERALD_SOFT));
            c.stroke_round(&st_r, self.s(14), 1.0, op(EMERALD_BDR));
            c.circle(st_r.left + self.s(14), st_r.top + self.s(14), self.s(4), op(EMERALD));
            c.text(&stat, &rect(st_r.left + self.s(24), st_r.top, sw - self.s(30), self.s(28)), &self.bold_f, EMERALD_TEXT, LEFT);

            c.text(
                self.t("Mirror window is active · Press F for fullscreen", "نافذة العرض نشطة · اضغط F لملء الشاشة"),
                &rect(card.left + self.s(24), card.top + self.s(220), card.right - card.left - self.s(48), self.s(24)),
                &self.ui_f,
                MUTED,
                CENTER,
            );
            return;
        }

        // Left: Crisp Pure-White Scannable QR Code Frame
        let qr_s = self.s(184);
        let qr_box = rect(card.left + self.s(24), card.top + self.s(32), qr_s, qr_s);
        c.round(&qr_box, self.s(14), op(WHITE));
        if let Some(qr) = &self.qr {
            c.qr_code(qr, &qr_box, 0x091117);
        }

        // Status pill directly underneath QR box
        let addr_lbl = if self.wifi_ready {
            format!("{}:{}", self.lan_ip, self.cast_port)
        } else {
            self.t("Starting Wi-Fi…", "جاري التشغيل…").to_owned()
        };
        let st_r = rect(qr_box.left, qr_box.bottom + self.s(12), qr_s, self.s(28));
        c.round(&st_r, self.s(14), op(if self.wifi_ready { EMERALD_SOFT } else { AMBER_BG }));
        c.stroke_round(&st_r, self.s(14), 1.0, op(if self.wifi_ready { EMERALD_BDR } else { AMBER_BDR }));
        c.circle(st_r.left + self.s(14), st_r.top + self.s(14), self.s(4), op(if self.wifi_ready { EMERALD } else { AMBER }));
        c.text(
            &addr_lbl,
            &rect(st_r.left + self.s(24), st_r.top, qr_s - self.s(32), self.s(28)),
            &self.small_f,
            if self.wifi_ready { EMERALD_TEXT } else { AMBER_TEXT },
            LEFT,
        );

        // Right: Clean Heading + 3 Steps + Highlighted PC Name Badge
        let rx = qr_box.right + self.s(24);
        let rw = card.right - rx - self.s(20);
        c.text(
            self.t("Connect Android", "وصّل هاتف Android"),
            &rect(rx, card.top + self.s(28), rw, self.s(30)),
            &self.title_f,
            INK,
            LEFT,
        );
        c.text(
            self.t("Same Wi-Fi · No cable or Developer Options", "على نفس Wi-Fi · بدون كابل أو خيارات المطور"),
            &rect(rx, card.top + self.s(58), rw, self.s(20)),
            &self.small_f,
            MUTED,
            LEFT,
        );

        let steps = [
            ("1", self.t("Open Levroid Cast on Android", "افتح تطبيق Levroid Cast في أندرويد")),
            ("2", self.t("Scan QR or tap PC on Wi-Fi", "امسح رمز QR أو اختر الكمبيوتر")),
            ("3", self.t("Tap Start Casting (1080p 60fps)", "اضغط بدء البث (1080p · 60fps)")),
        ];
        for (i, (num, txt)) in steps.iter().enumerate() {
            let sy = card.top + self.s(92 + (i as i32) * 38);
            let b = rect(rx, sy + self.s(4), self.s(22), self.s(22));
            c.round(&b, self.s(11), op(if i == 2 { EMERALD } else { EMERALD_SOFT }));
            if i < 2 {
                c.stroke_round(&b, self.s(11), 1.0, op(EMERALD_BDR));
            }
            c.text(num, &b, &self.badge_f, if i == 2 { 0x041a12 } else { EMERALD_TEXT }, CENTER);
            c.text(txt, &rect(rx + self.s(32), sy, rw - self.s(32), self.s(30)), &self.ui_f, INK, LEFT);
        }

        // PC Hostname Pill
        let host_box = rect(rx, card.top + self.s(216), rw, self.s(38));
        c.round(&host_box, self.s(10), op(SUB_CARD));
        c.stroke_round(&host_box, self.s(10), 1.0, op(SUB_BDR));
        let lbl = self.t("PC Name:", "اسم الجهاز:");
        let lw = c.text_width(lbl, &self.small_f) + self.s(6);
        c.text(lbl, &rect(host_box.left + self.s(12), host_box.top, lw, self.s(38)), &self.small_f, MUTED, LEFT);
        c.text(
            &self.pc_name,
            &rect(host_box.left + self.s(12) + lw, host_box.top, rw - lw - self.s(20), self.s(38)),
            &self.bold_f,
            EMERALD_TEXT,
            LEFT,
        );

        // Bottom tip inside card
        let foot = rect(card.left + self.s(20), card.bottom - self.s(36), card.right - card.left - self.s(40), self.s(24));
        if let Some(err) = &self.wifi_err {
            c.text(err, &foot, &self.small_f, RED_TEXT, CENTER);
        } else {
            c.text(
                self.t(
                    "Want PC mouse & keyboard control without installing an app? Switch to the USB tab.",
                    "تريد التحكم بالماوس والكيبورد بدون تثبيت تطبيق؟ اختر تبويب USB أعلاه.",
                ),
                &foot,
                &self.small_f,
                SUBTLE,
                CENTER,
            );
        }
    }

    fn paint_usb_tab(&mut self, c: &Canvas, card: &RECT) {
        let pad = self.s(20);
        let cw = card.right - card.left - pad * 2;

        // If ADB + scrcpy engine is missing, show clean 1-click download prompt
        if self.engine.is_none() && std::env::var("LEVROID_PREVIEW_MOCK_USB").ok().as_deref() != Some("1") {
            let cx = (card.left + card.right) / 2;
            let halo_s = self.s(58);
            let halo_r = rect(cx - halo_s / 2, card.top + self.s(38), halo_s, halo_s);
            c.round(&halo_r, self.s(16), op(EMERALD_SOFT));
            c.stroke_round(&halo_r, self.s(16), 1.0, op(EMERALD_BDR));
            c.logo(cx - self.s(19), halo_r.top + self.s(10), self.s(38));

            c.text(
                self.t("Install USB & Wireless ADB Engine", "تثبيت محرك USB و Wi-Fi السريع"),
                &rect(card.left + pad, card.top + self.s(108), cw, self.s(28)),
                &self.h2_f,
                INK,
                CENTER,
            );
            c.text(
                self.t(
                    "One-time 11 MB download (official open-source scrcpy + Google ADB) — zero Android app needed.",
                    "تحميل لمرة واحدة (11 MB) لمحرك scrcpy + ADB المفتوح المصدر — بدون تثبيت أي تطبيق على الهاتف.",
                ),
                &rect(card.left + pad, card.top + self.s(140), cw, self.s(24)),
                &self.small_f,
                MUTED,
                CENTER,
            );

            let btn_w = self.s(236);
            let btn_r = rect(cx - btn_w / 2, card.top + self.s(186), btn_w, self.s(42));
            let hov = self.hover == Some(Hit::DownloadEngine);
            c.round(&btn_r, self.s(10), op(if hov { EMERALD_HOV } else { EMERALD }));
            c.text(
                if self.downloading_engine {
                    self.t("Downloading… Please wait", "جاري التحميل… يرجى الانتظار")
                } else {
                    self.t("Download Engine (11 MB)", "تحميل المحرك الآن (11 MB)")
                },
                &btn_r,
                &self.bold_f,
                0x041a12,
                CENTER,
            );
            if !self.downloading_engine {
                self.hits.push((c.at(&btn_r), Hit::DownloadEngine));
            }

            if let Some((is_err, text)) = &self.notice {
                c.text(
                    text,
                    &rect(card.left + pad, card.top + self.s(246), cw, self.s(24)),
                    &self.small_f,
                    if *is_err { RED_TEXT } else { EMERALD_TEXT },
                    CENTER,
                );
            }
            return;
        }

        // Interactive Quick-Toggle Bar (1080p/Native, 60/120 FPS, Audio, Screen Off, Refresh)
        let py = card.top + self.s(16);
        let ph = self.s(28);
        let mut px = card.left + pad;

        let pills: [(String, bool, Hit); 4] = [
            (
                if self.opts.max_size == 1920 { String::from("1080p") } else { String::from("Native") },
                true,
                Hit::OptRes,
            ),
            (format!("{} FPS", self.opts.max_fps), true, Hit::OptFps),
            (
                if self.opts.audio {
                    self.t("Audio: ON", "الصوت: مفعّل").to_owned()
                } else {
                    self.t("Audio: OFF", "الصوت: صامت").to_owned()
                },
                self.opts.audio,
                Hit::OptAudio,
            ),
            (
                if self.opts.turn_screen_off {
                    self.t("Screen Off: ON", "إطفاء الشاشة: نعم").to_owned()
                } else {
                    self.t("Screen Off: OFF", "إطفاء الشاشة: لا").to_owned()
                },
                self.opts.turn_screen_off,
                Hit::OptScreenOff,
            ),
        ];

        for (lbl, active, hit_id) in &pills {
            let pw = c.text_width(lbl, &self.small_f) + self.s(22);
            let r = rect(px, py, pw, ph);
            let hov = self.hover == Some(*hit_id);
            let (bg, bdr, fg) = if *active {
                (if hov { 0x103b2d } else { EMERALD_SOFT }, EMERALD_BDR, EMERALD_TEXT)
            } else {
                (if hov { BTN_HOV } else { PILL_BG }, PILL_BDR, MUTED)
            };
            c.round(&r, self.s(8), op(bg));
            c.stroke_round(&r, self.s(8), 1.0, op(bdr));
            c.text(lbl, &r, &self.small_f, fg, CENTER);
            self.hits.push((c.at(&r), *hit_id));
            px += pw + self.s(8);
        }

        // Refresh button right-aligned
        let ref_lbl = self.t("Refresh", "تحديث");
        let ref_w = c.text_width(ref_lbl, &self.small_f) + self.s(22);
        let ref_r = rect(card.right - pad - ref_w, py, ref_w, ph);
        let ref_hov = self.hover == Some(Hit::RefreshUsb);
        c.round(&ref_r, self.s(8), op(if ref_hov { BTN_HOV } else { BTN_BG }));
        c.stroke_round(&ref_r, self.s(8), 1.0, op(BTN_BDR));
        c.text(ref_lbl, &ref_r, &self.small_f, INK, CENTER);
        self.hits.push((c.at(&ref_r), Hit::RefreshUsb));

        // Device list OR empty instructions
        let list_y = py + ph + self.s(16);
        if self.devices.is_empty() {
            let empty_r = rect(card.left + pad, list_y, cw, self.s(200));
            c.round(&empty_r, self.s(12), op(SUB_CARD));
            c.stroke_round(&empty_r, self.s(12), 1.0, op(SUB_BDR));

            c.text(
                self.t("Plug in your Android phone via USB", "وصّل هاتف Android بكابل USB"),
                &rect(empty_r.left + self.s(16), empty_r.top + self.s(30), cw - self.s(32), self.s(26)),
                &self.h2_f,
                INK,
                CENTER,
            );
            c.text(
                self.t(
                    "1. Enable USB Debugging in Developer Options",
                    "1. فعّل تصحيح أخطاء USB (USB Debugging) في خيارات المطور",
                ),
                &rect(empty_r.left + self.s(16), empty_r.top + self.s(74), cw - self.s(32), self.s(24)),
                &self.ui_f,
                MUTED,
                CENTER,
            );
            c.text(
                self.t(
                    "2. Tap 'Allow USB debugging' on your phone screen",
                    "2. اضغط 'سماح' عند ظهور رسالة التصحيح على شاشة الهاتف",
                ),
                &rect(empty_r.left + self.s(16), empty_r.top + self.s(106), cw - self.s(32), self.s(24)),
                &self.ui_f,
                MUTED,
                CENTER,
            );
            c.text(
                self.t(
                    "Tip: Once detected, click '→ Wi-Fi' to disconnect the cable!",
                    "تلميح: بمجرد ظهوره اضغط '→ Wi-Fi' لفصل الكابل والبث لاسلكياً!",
                ),
                &rect(empty_r.left + self.s(16), empty_r.top + self.s(150), cw - self.s(32), self.s(24)),
                &self.small_f,
                EMERALD_TEXT,
                CENTER,
            );
        } else {
            let row_h = self.s(64);
            let gap = self.s(10);
            let max_rows = self.devices.len().min(3);
            for i in 0..max_rows {
                let dev = self.devices[i].clone();
                let ry = list_y + (i as i32) * (row_h + gap);
                let row_r = rect(card.left + pad, ry, cw, row_h);
                c.round(&row_r, self.s(12), op(SUB_CARD));
                c.stroke_round(&row_r, self.s(12), 1.0, op(SUB_BDR));

                // Transport pill (USB / Wi-Fi)
                let (t_lbl, t_bg, t_bdr, t_fg) = match dev.transport {
                    Transport::Usb => ("USB", EMERALD_SOFT, EMERALD_BDR, EMERALD_TEXT),
                    Transport::Wifi => ("Wi-Fi", CYAN_SOFT, CYAN_BDR, CYAN_TEXT),
                };
                let pill_r = rect(row_r.left + self.s(14), ry + self.s(20), self.s(46), self.s(24));
                c.round(&pill_r, self.s(7), op(t_bg));
                c.stroke_round(&pill_r, self.s(7), 1.0, op(t_bdr));
                c.text(t_lbl, &pill_r, &self.badge_f, t_fg, CENTER);

                // Device model + metadata
                let meta = match dev.state {
                    DeviceState::Unauthorized => self.t("Tap Allow on phone screen", "اضغط سماح على شاشة الهاتف").to_owned(),
                    DeviceState::Offline => self.t("Offline — reconnect cable", "غير متصل — أعد توصيل الكابل").to_owned(),
                    DeviceState::Ready => {
                        let ver = dev.android_ver.as_deref().map(|v| format!("Android {v}")).unwrap_or_default();
                        let bat = dev.battery.map(|b| format!("{b}%")).unwrap_or_default();
                        match (ver.is_empty(), bat.is_empty()) {
                            (false, false) => format!("{ver}  ·  {bat}"),
                            (false, true) => ver,
                            (true, false) => bat,
                            (true, true) => dev.serial.clone(),
                        }
                    }
                };
                c.text(&dev.model, &rect(pill_r.right + self.s(12), ry + self.s(10), self.s(220), self.s(24)), &self.bold_f, INK, LEFT);
                c.text(
                    &meta,
                    &rect(pill_r.right + self.s(12), ry + self.s(34), self.s(220), self.s(20)),
                    &self.small_f,
                    if dev.state == DeviceState::Ready { MUTED } else { AMBER_TEXT },
                    LEFT,
                );

                // Action buttons on right
                if dev.state == DeviceState::Ready {
                    let cast_w = self.s(108);
                    let cast_r = rect(row_r.right - cast_w - self.s(12), ry + self.s(14), cast_w, self.s(36));
                    let hov = self.hover == Some(Hit::CastDevice(i));
                    c.round(&cast_r, self.s(9), op(if hov { EMERALD_HOV } else { EMERALD }));
                    c.text(self.t("Cast 60fps", "ابدأ البث"), &cast_r, &self.bold_f, 0x041a12, CENTER);
                    self.hits.push((c.at(&cast_r), Hit::CastDevice(i)));

                    if dev.transport == Transport::Usb {
                        let wf_w = self.s(76);
                        let wf_r = rect(cast_r.left - wf_w - self.s(8), ry + self.s(14), wf_w, self.s(36));
                        let wf_hov = self.hover == Some(Hit::WifiSwitch(i));
                        c.round(&wf_r, self.s(9), op(if wf_hov { BTN_HOV } else { BTN_BG }));
                        c.stroke_round(&wf_r, self.s(9), 1.0, op(BTN_BDR));
                        c.text("→ Wi-Fi", &wf_r, &self.small_f, CYAN_TEXT, CENTER);
                        self.hits.push((c.at(&wf_r), Hit::WifiSwitch(i)));
                    }
                }
            }
        }

        // Bottom feedback notice
        if let Some((is_err, text)) = &self.notice {
            let nr = rect(card.left + pad, card.bottom - self.s(34), cw, self.s(24));
            let col = if *is_err { RED_TEXT } else { EMERALD_TEXT };
            if *is_err {
                c.round(&nr, self.s(6), op(RED_BG));
                c.stroke_round(&nr, self.s(6), 1.0, op(RED_BDR));
            }
            c.text(text, &nr, &self.small_f, col, CENTER);
        }
    }
}

fn bring_to_front(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

fn is_arabic_default() -> bool {
    std::env::var("LEVROID_LANG").ok().is_some_and(|v| v.trim().to_ascii_lowercase().starts_with("ar"))
}

fn initial_tab() -> Tab {
    if std::env::var("LEVROID_TAB").ok().is_some_and(|v| v.trim().eq_ignore_ascii_case("usb")) {
        Tab::Usb
    } else {
        Tab::Wifi
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = unsafe { BeginPaint(hwnd, &mut ps) };
            STATE.with(|s| {
                if let Some(app) = s.borrow_mut().as_mut() {
                    app.paint(dc);
                }
            });
            let _ = unsafe { EndPaint(hwnd, &ps) };
            return LRESULT(0);
        }
        WM_PRINTCLIENT => {
            let dc = HDC(wp.0 as *mut c_void);
            STATE.with(|s| {
                if let Some(app) = s.borrow_mut().as_mut() {
                    app.paint(dc);
                }
            });
            return LRESULT(0);
        }
        WM_WAKE => {
            STATE.with(|s| {
                if let Some(app) = s.borrow_mut().as_mut() {
                    app.drain_messages();
                }
            });
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == TIMER_POLL_ADB => {
            STATE.with(|s| {
                if let Some(app) = s.borrow_mut().as_mut()
                    && app.tab == Tab::Usb
                {
                    app.poll_adb_devices();
                }
            });
            return LRESULT(0);
        }
        WM_SHOW_SELF => {
            bring_to_front(hwnd);
            return LRESULT(0);
        }
        WM_NCHITTEST => {
            let mut pt = POINT { x: (lp.0 & 0xffff) as i16 as i32, y: ((lp.0 >> 16) & 0xffff) as i16 as i32 };
            let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
            let is_drag = STATE.with(|s| {
                s.borrow().as_ref().is_some_and(|app| {
                    pt.y < app.s(50) && !app.hits.iter().any(|(r, _)| hit(r, pt.x, pt.y))
                })
            });
            if is_drag {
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
            STATE.with(|s| {
                if let Some(app) = s.borrow_mut().as_mut() {
                    let next = app.hits.iter().find(|(r, _)| hit(r, x, y)).map(|(_, h)| *h);
                    if next != app.hover {
                        app.hover = next;
                        app.redraw();
                    }
                    let cursor = if next.is_some() { IDC_HAND } else { IDC_ARROW };
                    unsafe {
                        if let Ok(c) = LoadCursorW(None, cursor) {
                            SetCursor(Some(c));
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            STATE.with(|s| {
                if let Some(app) = s.borrow_mut().as_mut()
                    && app.hover.take().is_some()
                {
                    app.redraw();
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (x, y) = ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
            STATE.with(|s| {
                if let Some(app) = s.borrow_mut().as_mut()
                    && let Some(h) = app.hits.iter().find(|(r, _)| hit(r, x, y)).map(|(_, h)| *h)
                {
                    app.click(h);
                }
            });
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            if (lp.0 & 0xffff) as u32 == HTCLIENT {
                let over = STATE.with(|s| s.borrow().as_ref().and_then(|a| a.hover).is_some());
                unsafe {
                    if let Ok(c) = LoadCursorW(None, if over { IDC_HAND } else { IDC_ARROW }) {
                        SetCursor(Some(c));
                    }
                }
                return LRESULT(1);
            }
        }
        WM_DESTROY => {
            let _ = unsafe { KillTimer(Some(hwnd), TIMER_POLL_ADB) };
            STATE.with(|s| {
                let _ = s.borrow_mut().take();
            });
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn main() {
    let allow_multi = std::env::var("LEVROID_MULTI").ok().as_deref() == Some("1");
    let _single_mutex = if !allow_multi {
        unsafe {
            let m = CreateMutexW(None, false, w!(r"Local\LevroidCast.SingleInstance"));
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if let Ok(existing) = FindWindowW(w!("LevroidCastWindow"), None) {
                    let _ = PostMessageW(Some(existing), WM_SHOW_SELF, WPARAM(0), LPARAM(0));
                }
                return;
            }
            m.ok()
        }
    } else {
        None
    };

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    gfx::startup();

    let hinst: HINSTANCE = unsafe { GetModuleHandleW(None).unwrap_or_default().into() };
    let cls = w!("LevroidCastWindow");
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
    let (ww, wh) = (WIN_W * dpi / 96, WIN_H * dpi / 96);
    let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let (wx, wy) = ((sw - ww) / 2, (sh - wh) / 2);

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_APPWINDOW,
            cls,
            w!("Levroid Cast"),
            WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU,
            wx,
            wy,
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
        let dark = BOOL(1);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), size_of_val(&dark) as u32);
        let _ = SetTimer(Some(hwnd), TIMER_POLL_ADB, 2500, None);
    }

    let dpi = unsafe { GetDpiForWindow(hwnd) as i32 }.max(96);
    let sc = |v: i32| v * dpi / 96;
    let (ui_tx, ui_rx) = mpsc::channel();
    let pc_name = local_pc_name();
    let init_ip = std::env::var("LEVROID_PREVIEW_IP")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(levroid_core::net::local_lan_ip);

    let mut app = App {
        hwnd,
        dpi,
        ar: is_arabic_default(),
        tab: initial_tab(),
        pc_name,
        lan_ip: init_ip,
        cast_port: DEFAULT_CAST_PORT,
        qr: None,
        wifi_ready: false,
        wifi_connected: None,
        wifi_err: None,
        _receiver: None,
        engine: adb::find_engine(),
        downloading_engine: false,
        devices: Vec::new(),
        polling_adb: false,
        opts: MirrorOptions::default(),
        notice: None,
        needs_fw: false,
        fixing_fw: false,
        ui_rx,
        ui_tx,
        hits: Vec::new(),
        hover: None,
        title_f: Font::new(sc(21), 700, false),
        h2_f: Font::new(sc(16), 600, false),
        bold_f: Font::new(sc(14), 600, false),
        ui_f: Font::new(sc(13), 400, false),
        small_f: Font::new(sc(12), 400, false),
        badge_f: Font::new(sc(11), 700, false),
        icon_f: Font::new(sc(11), 400, true),
    };

    app.rebuild_qr();
    app.start_wifi_receiver();
    app.start_firewall_check();
    if app.tab == Tab::Usb {
        app.poll_adb_devices();
    }

    STATE.with(|s| *s.borrow_mut() = Some(app));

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pc_name_fallback_is_clean() {
        assert_eq!(pc_display_name(Some("  Gaming-PC ")), "Gaming-PC");
        assert_eq!(pc_display_name(Some("")), "Levroid-PC");
        assert_eq!(pc_display_name(None), "Levroid-PC");
    }

    #[test]
    fn firewall_command_validates_paths() {
        let cmd = netcheck::firewall_command(r"C:\Program Files\LevroidCast\LevroidCast.exe");
        assert!(cmd.is_some());
        assert!(cmd.unwrap().contains("Levroid Cast"));
        assert!(netcheck::firewall_command(r"C:\bad&name\app.exe").is_none());
    }
}
