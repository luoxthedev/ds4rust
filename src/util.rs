//! Fonctions Windows diverses.

use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows_sys::Win32::Devices::Bluetooth::{
    BluetoothFindFirstRadio, BluetoothFindNextRadio, BluetoothFindRadioClose, BLUETOOTH_FIND_RADIO_PARAMS,
};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_Interface_PropertyW, CR_BUFFER_SMALL, CR_SUCCESS,
};
use windows_sys::Win32::Devices::Properties::{DEVPKEY_Device_InstanceId, DEVPROPTYPE};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows_sys::Win32::System::Console::AllocConsole;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST,
    OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, SW_SHOWNORMAL};

use crate::paths;

/// Chaîne UTF-16 terminée par un zéro, pour les API Windows.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Lit une chaîne UTF-16 jusqu'au premier zéro.
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Copie `s` dans un tableau UTF-16 fixe (tronqué si besoin, toujours terminé par un zéro).
pub fn copy_wide<const N: usize>(dst: &mut [u16; N], s: &str) {
    let mut i = 0;
    for c in s.encode_utf16() {
        if i + 1 >= N {
            break;
        }
        dst[i] = c;
        i += 1;
    }
    dst[i] = 0;
}

pub fn alloc_console() {
    unsafe { AllocConsole() };
}

/// Renvoie `false` si DS4Rust tourne déjà (après avoir attendu jusqu'à `wait` qu'il se ferme).
pub fn acquire_single_instance(wait: Duration) -> bool {
    let name = wide("Local\\DS4Rust-instance-unique");
    let deadline = Instant::now() + wait;
    loop {
        let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
        if handle.is_null() || unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
            // Le mutex reste ouvert jusqu'à la fin du processus.
            return true;
        }
        unsafe { CloseHandle(handle) };
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Chemin de l'exécutable au format attendu par HidHide :
/// `\Device\HarddiskVolume3\Projets\DS4Rust\ds4rust.exe`.
pub fn current_exe_dos_device_path() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let exe = exe.to_str()?;
    let exe = exe.strip_prefix(r"\\?\").unwrap_or(exe);
    let (drive, rest) = paths::split_drive(exe)?;
    let mut buf = [0u16; 1024];
    let n = unsafe { QueryDosDeviceW(wide(drive).as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
    if n == 0 {
        return None;
    }
    let device = from_wide(&buf);
    (!device.is_empty()).then(|| format!("{device}{rest}"))
}

/// Identifiant d'instance (`HID\VID_054C&PID_0CE6&...`) à partir du chemin
/// d'interface renvoyé par hidapi.
pub fn device_instance_id(interface_path: &str) -> Option<String> {
    let path = wide(interface_path);
    let mut prop_type: DEVPROPTYPE = 0;
    let mut size: u32 = 0;
    let cr = unsafe {
        CM_Get_Device_Interface_PropertyW(
            path.as_ptr(),
            &DEVPKEY_Device_InstanceId,
            &mut prop_type,
            null_mut(),
            &mut size,
            0,
        )
    };
    if cr == CR_BUFFER_SMALL && size >= 2 {
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        let cr = unsafe {
            CM_Get_Device_Interface_PropertyW(
                path.as_ptr(),
                &DEVPKEY_Device_InstanceId,
                &mut prop_type,
                buf.as_mut_ptr().cast(),
                &mut size,
                0,
            )
        };
        if cr == CR_SUCCESS {
            let id = from_wide(&buf);
            if !id.is_empty() {
                return Some(id);
            }
        }
    }
    paths::instance_id_from_interface_path(interface_path)
}

/// Un processus portant ce nom d'exécutable est-il lancé ?
pub fn is_process_running(exe_name: &str) -> bool {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return false;
        }
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                if from_wide(&entry.szExeFile).eq_ignore_ascii_case(exe_name) {
                    found = true;
                    break;
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
        found
    }
}

/// La barre des tâches est-elle claire ? (sinon sombre, le défaut de Windows)
pub fn taskbar_is_light() -> bool {
    personalize_flag("SystemUsesLightTheme", false)
}

/// Les applications sont-elles en mode clair dans les paramètres de Windows ?
pub fn apps_use_light_theme() -> bool {
    personalize_flag("AppsUseLightTheme", true)
}

fn personalize_flag(name: &str, default: bool) -> bool {
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let value = wide(name);
    let mut data: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut data as *mut u32).cast(),
            &mut size,
        )
    };
    if err == 0 {
        data != 0
    } else {
        default
    }
}

/// Chemin complet de l'exécutable de la fenêtre au premier plan.
pub fn foreground_exe() -> Option<String> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }
        let process: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(process);
        (ok != 0 && len > 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "DS4Rust";

fn autostart_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let exe = exe.to_str()?;
    let exe = exe.strip_prefix(r"\\?\").unwrap_or(exe);
    Some(format!("\"{exe}\" --tray"))
}

/// DS4Rust est-il lancé au démarrage de Windows (avec cet exécutable) ?
pub fn autostart_enabled() -> bool {
    let key = wide(RUN_KEY);
    let value = wide(RUN_VALUE);
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    err == 0 && autostart_command().is_some_and(|cmd| from_wide(&buf).eq_ignore_ascii_case(&cmd))
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let key = wide(RUN_KEY);
    let value = wide(RUN_VALUE);
    let err = if enabled {
        let Some(cmd) = autostart_command() else { return Err("chemin de l'exécutable introuvable".into()) };
        let data = wide(&cmd);
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            )
        }
    } else {
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr()) } {
            2 => 0, // déjà absent
            e => e,
        }
    };
    if err == 0 {
        Ok(())
    } else {
        Err(format!("erreur Windows {err}"))
    }
}

/// Ouvre un lien ou un fichier avec le programme par défaut.
pub fn open(target: &str) {
    let op = wide("open");
    let file = wide(target);
    unsafe { ShellExecuteW(null_mut(), op.as_ptr(), file.as_ptr(), null(), null(), SW_SHOWNORMAL) };
}

/// Déconnecte une manette Bluetooth (adresse : octet de poids faible en premier).
pub fn bluetooth_disconnect(mac: [u8; 6]) -> bool {
    const IOCTL_BTH_DISCONNECT_DEVICE: u32 = 0x0041_000C;
    let mut addr_bytes = [0u8; 8];
    addr_bytes[..6].copy_from_slice(&mac);
    let addr = u64::from_le_bytes(addr_bytes);
    let mut done = false;
    unsafe {
        let params = BLUETOOTH_FIND_RADIO_PARAMS { dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32 };
        let mut radio: HANDLE = null_mut();
        let find = BluetoothFindFirstRadio(&params, &mut radio);
        if find.is_null() {
            return false;
        }
        loop {
            let mut returned = 0u32;
            let ok = DeviceIoControl(
                radio,
                IOCTL_BTH_DISCONNECT_DEVICE,
                (&addr as *const u64).cast(),
                8,
                null_mut(),
                0,
                &mut returned,
                null_mut(),
            );
            CloseHandle(radio);
            if ok != 0 {
                done = true;
                break;
            }
            if BluetoothFindNextRadio(find, &mut radio) == 0 {
                break;
            }
        }
        BluetoothFindRadioClose(find);
    }
    done
}

/// Boîte de dialogue « Ouvrir » ou « Enregistrer sous ».
/// `filter` : paires (description, motif), par ex. `[("Profils", "*.ini")]`.
pub fn file_dialog(owner: HWND, title: &str, filter: &[(&str, &str)], save_as: Option<&str>) -> Option<PathBuf> {
    let mut filter_w: Vec<u16> = Vec::new();
    for (name, pattern) in filter {
        filter_w.extend(name.encode_utf16());
        filter_w.push(0);
        filter_w.extend(pattern.encode_utf16());
        filter_w.push(0);
    }
    filter_w.push(0);
    let title_w = wide(title);
    let mut file = [0u16; 1024];
    if let Some(name) = save_as {
        copy_wide(&mut file, name);
    }
    let ext = wide("ini");
    let mut ofn: OPENFILENAMEW = unsafe { zeroed() };
    ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter_w.as_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = file.as_mut_ptr();
    ofn.nMaxFile = file.len() as u32;
    ofn.lpstrTitle = title_w.as_ptr();
    let ok = unsafe {
        if save_as.is_some() {
            ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
            ofn.lpstrDefExt = ext.as_ptr();
            GetSaveFileNameW(&mut ofn)
        } else {
            ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
            GetOpenFileNameW(&mut ofn)
        }
    };
    (ok != 0).then(|| PathBuf::from(from_wide(&file)))
}
