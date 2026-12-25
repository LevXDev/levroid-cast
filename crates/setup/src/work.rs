//! File extraction, shortcuts, Firewall rule, folder picker, and uninstall registration for Levroid Cast.
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    IPersistFile,
};
use windows::Win32::System::LibraryLoader::{FindResourceW, GetModuleHandleW, LoadResource, LockResource, SizeofResource};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
use windows::core::{HSTRING, Interface, PCWSTR, w};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\LevroidCast";

pub fn default_dest() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    base.join("Programs").join("LevroidCast")
}

pub fn pick_folder(owner: HWND, current: &Path) -> Option<PathBuf> {
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let res = (|| -> Option<PathBuf> {
            let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let opts = dlg.GetOptions().ok()?;
            dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
            if current.exists()
                && let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(current.as_os_str()), None)
            {
                let _ = dlg.SetFolder(&item);
            }
            dlg.Show(Some(owner)).ok()?;
            let chosen = dlg.GetResult().ok()?;
            let raw = chosen.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let s = raw.to_string().ok()?;
            CoTaskMemFree(Some(raw.0.cast()));
            Some(PathBuf::from(s))
        })();
        if com {
            CoUninitialize();
        }
        res
    }
}

fn embedded_payload() -> Result<&'static [u8], String> {
    unsafe {
        let hmod = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let hrsrc = FindResourceW(Some(hmod), PCWSTR(1usize as *const u16), PCWSTR(10usize as *const u16));
        if hrsrc.is_invalid() {
            return Err(String::from("Embedded LevroidCast.exe payload not found"));
        }
        let sz = SizeofResource(Some(hmod), hrsrc) as usize;
        let hglob = LoadResource(Some(hmod), hrsrc).map_err(|e| e.to_string())?;
        let ptr = LockResource(hglob);
        if ptr.is_null() || sz == 0 {
            return Err(String::from("Could not read embedded LevroidCast.exe"));
        }
        Ok(std::slice::from_raw_parts(ptr.cast::<u8>(), sz))
    }
}

fn known_dir(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = raw.to_string().ok()?;
        CoTaskMemFree(Some(raw.0.cast()));
        Some(PathBuf::from(s))
    }
}

fn create_shortcut(lnk: &Path, target: &Path, desc: &str) {
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        if let Ok(link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) {
            let _ = link.SetPath(&HSTRING::from(target.as_os_str()));
            if let Some(dir) = target.parent() {
                let _ = link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()));
            }
            let _ = link.SetDescription(&HSTRING::from(desc));
            let _ = link.SetIconLocation(&HSTRING::from(target.as_os_str()), 0);
            if let Ok(pf) = link.cast::<IPersistFile>() {
                let _ = pf.Save(&HSTRING::from(lnk.as_os_str()), true);
            }
        }
        if com {
            CoUninitialize();
        }
    }
}

fn add_firewall_rule(exe: &Path) {
    let exe_str = exe.to_string_lossy();
    if exe_str.chars().any(|c| matches!(c, '"' | '%' | '^' | '!' | '&' | '|' | '<' | '>' | '\r' | '\n')) {
        return;
    }
    let params = format!(
        "/d /s /c \"netsh advfirewall firewall delete rule name=\"Levroid Cast\" program=\"{exe_str}\" & netsh advfirewall firewall add rule name=\"Levroid Cast\" dir=in action=allow program=\"{exe_str}\" enable=yes profile=private,public protocol=any\""
    );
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
        if ShellExecuteExW(&mut info).is_ok() && !info.hProcess.is_invalid() {
            let _ = WaitForSingleObject(info.hProcess, 30_000);
            let _ = CloseHandle(info.hProcess);
        }
    }
}

fn set_reg_sz(hkey: HKEY, name: &str, val: &str) {
    let wname = HSTRING::from(name);
    let wval: Vec<u16> = val.encode_utf16().chain(Some(0)).collect();
    let bytes = unsafe { std::slice::from_raw_parts(wval.as_ptr().cast::<u8>(), wval.len() * 2) };
    unsafe {
        let _ = RegSetValueExW(hkey, PCWSTR(wname.as_ptr()), None, REG_SZ, Some(bytes));
    }
}

fn register_uninstall(dest: &Path, exe: &Path, uninst: &Path) {
    unsafe {
        let mut hkey = HKEY::default();
        if RegCreateKeyW(HKEY_CURRENT_USER, &HSTRING::from(UNINSTALL_KEY), &mut hkey).is_ok() {
            set_reg_sz(hkey, "DisplayName", "Levroid Cast");
            set_reg_sz(hkey, "DisplayVersion", VERSION);
            set_reg_sz(hkey, "Publisher", "Levser");
            set_reg_sz(hkey, "InstallLocation", &dest.to_string_lossy());
            set_reg_sz(hkey, "DisplayIcon", &exe.to_string_lossy());
            set_reg_sz(hkey, "UninstallString", &format!("\"{}\" --uninstall", uninst.display()));
            let _ = RegCloseKey(hkey);
        }
    }
}

pub fn install(dest: &Path, desktop: bool, start_menu: bool, firewall: bool, mut progress: impl FnMut(f32)) -> Result<PathBuf, String> {
    progress(0.15);
    std::fs::create_dir_all(dest).map_err(|e| format!("Cannot create install folder: {e}"))?;

    progress(0.35);
    let payload = embedded_payload()?;
    let exe = dest.join("LevroidCast.exe");
    std::fs::write(&exe, payload).map_err(|e| format!("Cannot write LevroidCast.exe: {e}"))?;

    // Copy self as uninstaller
    progress(0.55);
    let uninst = dest.join("Uninstall.exe");
    if let Ok(self_exe) = std::env::current_exe() {
        let _ = std::fs::copy(self_exe, &uninst);
    }

    progress(0.72);
    if desktop && let Some(d) = known_dir(&FOLDERID_Desktop) {
        create_shortcut(&d.join("Levroid Cast.lnk"), &exe, "Levroid Cast — Android 1080p 60fps Mirroring");
    }
    if start_menu && let Some(p) = known_dir(&FOLDERID_Programs) {
        create_shortcut(&p.join("Levroid Cast.lnk"), &exe, "Levroid Cast — Android 1080p 60fps Mirroring");
    }
    register_uninstall(dest, &exe, &uninst);

    progress(0.88);
    if firewall {
        add_firewall_rule(&exe);
    }
    progress(1.0);
    Ok(exe)
}

pub fn uninstall() -> Result<(), String> {
    if let Some(d) = known_dir(&FOLDERID_Desktop) {
        let _ = std::fs::remove_file(d.join("Levroid Cast.lnk"));
    }
    if let Some(p) = known_dir(&FOLDERID_Programs) {
        let _ = std::fs::remove_file(p.join("Levroid Cast.lnk"));
    }
    let dest = default_dest();
    let _ = std::fs::remove_file(dest.join("LevroidCast.exe"));
    unsafe {
        let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(UNINSTALL_KEY));
    }
    Ok(())
}

pub fn launch_exe(exe: &Path) {
    let wexe = HSTRING::from(exe.as_os_str());
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(wexe.as_ptr()), None, None, SW_SHOWNORMAL);
    }
}
