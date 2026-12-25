//! Lightweight Windows Firewall check & 1-click elevated allow helper for Levroid Cast.
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::NetworkManagement::WindowsFirewall::{
    INetFwPolicy2, INetFwRule, NET_FW_ACTION_ALLOW, NET_FW_PROFILE2_PRIVATE, NET_FW_PROFILE2_PUBLIC,
    NET_FW_RULE_DIR_IN, NetFwPolicy2,
};
use windows::Win32::Networking::NetworkListManager::{
    INetworkListManager, NLM_ENUM_NETWORK_CONNECTED, NLM_NETWORK_CATEGORY_PUBLIC, NetworkListManager,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch,
};
use windows::Win32::System::Ole::IEnumVARIANT;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::System::Variant::VariantClear;
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, Interface, PCWSTR};

const RULE_NAME: &str = "Levroid Cast";
const PROTO_ANY: i32 = 256;
const PROTO_TCP: i32 = 6;
const PROTO_UDP: i32 = 17;

struct ComGuard(bool);
impl ComGuard {
    fn new() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() })
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn same_path(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.trim().trim_matches('"').replace('/', "\\").to_lowercase();
    !a.trim().is_empty() && norm(a) == norm(b)
}

pub fn needs_firewall_rule() -> bool {
    let _com = ComGuard::new();
    let exe = std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    if exe.is_empty() {
        return false;
    }
    let public = is_public_network().unwrap_or(false);
    !is_firewall_allowed(&exe, public).unwrap_or(true)
}

fn is_public_network() -> Result<bool, String> {
    unsafe {
        let mgr: INetworkListManager = CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        let list = mgr.GetNetworks(NLM_ENUM_NETWORK_CONNECTED).map_err(|e| e.to_string())?;
        loop {
            let mut item = [None];
            let mut fetched = 0u32;
            if list.Next(&mut item, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(net) = item[0].take() else { break };
            if matches!(net.GetCategory(), Ok(c) if c == NLM_NETWORK_CATEGORY_PUBLIC) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn is_firewall_allowed(exe: &str, check_public: bool) -> Result<bool, String> {
    unsafe {
        let policy: INetFwPolicy2 = CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        let target_profile = if check_public { NET_FW_PROFILE2_PUBLIC } else { NET_FW_PROFILE2_PRIVATE };
        let enabled = policy.get_FirewallEnabled(target_profile).map(|b| b.as_bool()).unwrap_or(true);
        if !enabled {
            return Ok(true);
        }
        let rules = policy.Rules().map_err(|e| e.to_string())?;
        let enumerator: IEnumVARIANT = rules._NewEnum().and_then(|u| u.cast()).map_err(|e| e.to_string())?;
        let (mut tcp, mut udp) = (false, false);
        loop {
            let mut item = [Default::default()];
            let mut fetched = 0u32;
            if enumerator.Next(&mut item, &mut fetched).0 != 0 || fetched == 0 {
                break;
            }
            let dispatch: Option<IDispatch> = (*item[0].Anonymous.Anonymous).Anonymous.pdispVal.as_ref().cloned();
            let _ = VariantClear(&mut item[0]);
            let Some(rule) = dispatch.and_then(|d| d.cast::<INetFwRule>().ok()) else { continue };
            let app = rule.ApplicationName().map(|b| b.to_string()).unwrap_or_default();
            if !same_path(&app, exe) {
                continue;
            }
            let active = rule.Enabled().map(|b| b.as_bool()).unwrap_or(false);
            let inbound = rule.Direction().is_ok_and(|d| d == NET_FW_RULE_DIR_IN);
            let profiles = rule.Profiles().unwrap_or(0);
            if !active || !inbound || (profiles & target_profile.0) == 0 {
                continue;
            }
            let allow = rule.Action().is_ok_and(|a| a == NET_FW_ACTION_ALLOW);
            let proto = rule.Protocol().unwrap_or(PROTO_ANY);
            if !allow && matches!(proto, PROTO_ANY | PROTO_TCP | PROTO_UDP) {
                return Ok(false);
            }
            if allow {
                tcp |= matches!(proto, PROTO_ANY | PROTO_TCP);
                udp |= matches!(proto, PROTO_ANY | PROTO_UDP);
            }
        }
        Ok(tcp && udp)
    }
}

pub fn firewall_command(exe: &str) -> Option<String> {
    if exe.is_empty() || exe.chars().any(|c| matches!(c, '"' | '%' | '^' | '!' | '&' | '|' | '<' | '>' | '\r' | '\n')) {
        return None;
    }
    Some(format!(
        "/d /s /c \"netsh advfirewall firewall delete rule name=\"{RULE_NAME}\" program=\"{exe}\" & netsh advfirewall firewall add rule name=\"{RULE_NAME}\" dir=in action=allow program=\"{exe}\" enable=yes profile=private,public protocol=any\""
    ))
}

pub fn allow_in_firewall() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe_str = exe.to_string_lossy();
    let Some(params) = firewall_command(&exe_str) else { return false };

    let verb = HSTRING::from("runas");
    let file = HSTRING::from("cmd.exe");
    let args = HSTRING::from(params);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut info).is_err() {
            return false;
        }
        if !info.hProcess.is_invalid() {
            let _ = WaitForSingleObject(info.hProcess, 30_000);
            let _ = CloseHandle(info.hProcess);
        }
    }
    true
}
