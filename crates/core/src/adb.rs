//! USB & Wireless ADB + scrcpy engine integration for Levroid Cast (Zero-App 1080p 60fps Android Mirroring).
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const SCRCPY_RELEASE_URL: &str =
    "https://github.com/Genymobile/scrcpy/releases/download/v5.2/scrcpy-win64-v5.2.zip";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Usb,
    Wifi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceState {
    Ready,
    Unauthorized,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AndroidDevice {
    pub serial: String,
    pub model: String,
    pub transport: Transport,
    pub state: DeviceState,
    pub battery: Option<u8>,
    pub android_ver: Option<String>,
}

#[derive(Debug, Clone)]
pub struct EnginePaths {
    pub adb: PathBuf,
    pub scrcpy: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorOptions {
    pub max_size: u32,
    pub max_fps: u32,
    pub bitrate_mbps: u32,
    pub audio: bool,
    pub turn_screen_off: bool,
    pub always_on_top: bool,
    pub record_file: Option<PathBuf>,
}

impl Default for MirrorOptions {
    fn default() -> Self {
        Self {
            max_size: 1920,
            max_fps: 60,
            bitrate_mbps: 12,
            audio: true,
            turn_screen_off: false,
            always_on_top: false,
            record_file: None,
        }
    }
}

pub fn user_engine_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("LevroidCast").join("engine")
}

pub fn find_engine() -> Option<EnginePaths> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        dirs.push(parent.join("engine"));
        dirs.push(parent.to_path_buf());
    }
    dirs.push(user_engine_dir());

    for dir in dirs {
        let adb = dir.join("adb.exe");
        let scrcpy = dir.join("scrcpy.exe");
        if adb.is_file() && scrcpy.is_file() {
            return Some(EnginePaths { adb, scrcpy });
        }
    }
    None
}

fn run_adb(adb: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(adb)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Failed to launch adb: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if out.status.success() {
        Ok(stdout)
    } else {
        let msg = if stderr.trim().is_empty() { stdout } else { stderr };
        Err(msg.trim().to_owned())
    }
}

pub fn parse_adb_devices(output: &str) -> Vec<AndroidDevice> {
    let mut out = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("List of devices") || trimmed.starts_with('*') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(serial) = parts.next() else { continue };
        let Some(raw_state) = parts.next() else { continue };
        let state = match raw_state {
            "device" => DeviceState::Ready,
            "unauthorized" => DeviceState::Unauthorized,
            _ => DeviceState::Offline,
        };
        let mut model = String::new();
        for tok in parts {
            if let Some(val) = tok.strip_prefix("model:") {
                model = val.replace('_', " ");
            }
        }
        if model.is_empty() {
            model = serial.to_owned();
        }
        let transport = if serial.contains(':') || serial.contains("_adb-tls-connect") {
            Transport::Wifi
        } else {
            Transport::Usb
        };
        out.push(AndroidDevice {
            serial: serial.to_owned(),
            model,
            transport,
            state,
            battery: None,
            android_ver: None,
        });
    }
    out
}

pub fn parse_battery_level(dumpsys: &str) -> Option<u8> {
    for line in dumpsys.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("level:")
            && let Ok(v) = rest.trim().parse::<u8>()
            && v <= 100
        {
            return Some(v);
        }
    }
    None
}

pub fn parse_wlan_ip(output: &str) -> Option<String> {
    for line in output.lines() {
        let t = line.trim();
        // Matches `inet 192.168.1.45/24 ...`
        if let Some(rest) = t.strip_prefix("inet ")
            && let Some(cidr) = rest.split_whitespace().next()
        {
            let ip = cidr.split('/').next().unwrap_or("");
            if is_lan_ipv4(ip) {
                return Some(ip.to_owned());
            }
        }
        // Matches `... src 192.168.1.45 ...` from `ip route`
        if let Some(idx) = t.find("src ") {
            let after = &t[idx + 4..];
            if let Some(ip) = after.split_whitespace().next()
                && is_lan_ipv4(ip)
            {
                return Some(ip.to_owned());
            }
        }
    }
    None
}

fn is_lan_ipv4(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() != 4 || s.starts_with("127.") {
        return false;
    }
    parts.iter().all(|p| p.parse::<u8>().is_ok())
}

pub fn list_devices(adb: &Path) -> Result<Vec<AndroidDevice>, String> {
    let raw = run_adb(adb, &["devices", "-l"])?;
    let mut devs = parse_adb_devices(&raw);
    for d in &mut devs {
        if d.state == DeviceState::Ready {
            if let Ok(ver) = run_adb(adb, &["-s", &d.serial, "shell", "getprop", "ro.build.version.release"]) {
                let v = ver.trim();
                if !v.is_empty() {
                    d.android_ver = Some(v.to_owned());
                }
            }
            if let Ok(batt) = run_adb(adb, &["-s", &d.serial, "shell", "dumpsys", "battery"]) {
                d.battery = parse_battery_level(&batt);
            }
        }
    }
    Ok(devs)
}

pub fn build_scrcpy_args(dev: &AndroidDevice, opts: &MirrorOptions) -> Vec<String> {
    let mut args = vec![
        String::from("-s"),
        dev.serial.clone(),
        format!("--max-size={}", opts.max_size),
        format!("--max-fps={}", opts.max_fps),
        format!("--video-bit-rate={}M", opts.bitrate_mbps),
        String::from("--audio-bit-rate=128K"),
        String::from("--stay-awake"),
        format!("--window-title=Levroid Cast — {}", dev.model),
    ];
    if !opts.audio {
        args.push(String::from("--no-audio"));
    }
    if opts.turn_screen_off {
        args.push(String::from("--turn-screen-off"));
    }
    if opts.always_on_top {
        args.push(String::from("--always-on-top"));
    }
    if let Some(path) = &opts.record_file {
        args.push(format!("--record={}", path.display()));
    }
    args
}

pub fn launch_mirror(engine: &EnginePaths, dev: &AndroidDevice, opts: &MirrorOptions) -> Result<Child, String> {
    let args = build_scrcpy_args(dev, opts);
    let work_dir = engine.scrcpy.parent().unwrap_or_else(|| Path::new("."));
    Command::new(&engine.scrcpy)
        .current_dir(work_dir)
        .args(&args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to start mirroring: {e}"))
}

pub fn switch_usb_to_wifi(adb: &Path, usb_serial: &str) -> Result<String, String> {
    let ip_raw = run_adb(adb, &["-s", usb_serial, "shell", "ip", "-f", "inet", "addr", "show", "wlan0"])
        .or_else(|_| run_adb(adb, &["-s", usb_serial, "shell", "ip", "route"]))?;
    let ip = parse_wlan_ip(&ip_raw)
        .ok_or_else(|| String::from("Connect your Android phone to the same Wi-Fi network first."))?;
    let _ = run_adb(adb, &["-s", usb_serial, "tcpip", "5555"])?;
    std::thread::sleep(std::time::Duration::from_millis(900));
    let target = format!("{ip}:5555");
    let out = run_adb(adb, &["connect", &target])?;
    if out.to_lowercase().contains("connected to") {
        Ok(target)
    } else {
        Err(format!("Could not connect over Wi-Fi ({target}): {}", out.trim()))
    }
}

pub fn pair_wireless(adb: &Path, pair_endpoint: &str, code: &str) -> Result<String, String> {
    let out = run_adb(adb, &["pair", pair_endpoint.trim(), code.trim()])?;
    if out.to_lowercase().contains("successfully paired") {
        Ok(out.trim().to_owned())
    } else {
        Err(out.trim().to_owned())
    }
}

pub fn connect_wireless(adb: &Path, endpoint: &str) -> Result<String, String> {
    let out = run_adb(adb, &["connect", endpoint.trim()])?;
    if out.to_lowercase().contains("connected to") {
        Ok(out.trim().to_owned())
    } else {
        Err(out.trim().to_owned())
    }
}

/// Downloads official Genymobile/scrcpy (Apache-2.0) win64 bundle into `%LOCALAPPDATA%\LevroidCast\engine`.
pub fn download_official_engine() -> Result<EnginePaths, String> {
    let dest = user_engine_dir();
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let zip_path = dest.join("scrcpy-win64.zip");
    let stage = dest.join("_stage");
    let _ = std::fs::remove_dir_all(&stage);

    let script = format!(
        "$ErrorActionPreference='Stop'; \
         [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; \
         Invoke-WebRequest -Uri '{url}' -OutFile '{zip}' -UseBasicParsing; \
         Expand-Archive -Path '{zip}' -DestinationPath '{stage}' -Force; \
         $inner = Get-ChildItem '{stage}' -Directory | Select-Object -First 1; \
         $src = if ($inner) {{ $inner.FullName }} else {{ '{stage}' }}; \
         Copy-Item \"$src\\*\" '{dest}' -Recurse -Force; \
         Remove-Item '{zip}' -Force -ErrorAction SilentlyContinue; \
         Remove-Item '{stage}' -Recurse -Force -ErrorAction SilentlyContinue",
        url = SCRCPY_RELEASE_URL,
        zip = zip_path.display(),
        stage = stage.display(),
        dest = dest.display(),
    );

    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("PowerShell download failed: {e}"))?;

    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    find_engine().ok_or_else(|| String::from("Engine files missing after extraction"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_usb_and_wifi_adb_devices() {
        let sample = "\
List of devices attached
R5CW30ABCDE            device product:dm1qxxx model:SM_S911B device:dm1q transport_id:1
192.168.1.44:5555      device product:husky model:Pixel_8_Pro device:husky transport_id:2
ZY22558899             unauthorized transport_id:3
";
        let devs = parse_adb_devices(sample);
        assert_eq!(devs.len(), 3);
        assert_eq!(devs[0].model, "SM S911B");
        assert_eq!(devs[0].transport, Transport::Usb);
        assert_eq!(devs[0].state, DeviceState::Ready);
        assert_eq!(devs[1].model, "Pixel 8 Pro");
        assert_eq!(devs[1].transport, Transport::Wifi);
        assert_eq!(devs[2].state, DeviceState::Unauthorized);
    }

    #[test]
    fn parses_wlan_ip_and_battery() {
        let addr = "31: wlan0: <BROADCAST,MULTICAST,UP>\n    inet 192.168.1.77/24 brd 192.168.1.255 scope global wlan0\n";
        assert_eq!(parse_wlan_ip(addr).as_deref(), Some("192.168.1.77"));
        let route = "192.168.1.0/24 dev wlan0 proto kernel scope link src 192.168.1.88\n";
        assert_eq!(parse_wlan_ip(route).as_deref(), Some("192.168.1.88"));
        let batt = "Current Battery Service state:\n  AC powered: false\n  level: 84\n  scale: 100\n";
        assert_eq!(parse_battery_level(batt), Some(84));
    }

    #[test]
    fn default_scrcpy_args_enforce_1080p_60fps() {
        let dev = AndroidDevice {
            serial: String::from("ABC123"),
            model: String::from("Galaxy S24"),
            transport: Transport::Usb,
            state: DeviceState::Ready,
            battery: Some(90),
            android_ver: Some(String::from("15")),
        };
        let args = build_scrcpy_args(&dev, &MirrorOptions::default());
        assert!(args.contains(&String::from("--max-size=1920")));
        assert!(args.contains(&String::from("--max-fps=60")));
        assert!(args.contains(&String::from("--video-bit-rate=12M")));
        assert!(!args.contains(&String::from("--no-audio")));
    }
}
