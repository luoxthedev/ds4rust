//! Intégration HidHide : masque la vraie DualSense aux jeux pour qu'ils ne
//! voient que la manette Xbox virtuelle (sinon : doubles entrées).
//!
//! Règles de prudence :
//! - DS4Rust s'ajoute à la liste des applications autorisées (sinon il ne
//!   verrait plus la manette si elle est déjà masquée).
//! - DS4Rust n'ajoute la manette à la liste de masquage que si l'option est
//!   active, se souvient de ce qu'il a ajouté et le retire à la fermeture.
//! - La configuration HidHide existante de l'utilisateur n'est jamais retirée.

use std::fmt;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND,
    ERROR_SHARING_VIOLATION, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::config;
use crate::paths::{contains_ignore_case, eq_ignore_case, from_multi_sz, to_multi_sz};
use crate::util::{current_exe_dos_device_path, wide};

/// CTL_CODE(32769, fonction, METHOD_BUFFERED, FILE_READ_DATA)
const fn ioctl(function: u32) -> u32 {
    (32769 << 16) | (0x0001 << 14) | (function << 2)
}
const IOCTL_GET_WHITELIST: u32 = ioctl(2048);
const IOCTL_SET_WHITELIST: u32 = ioctl(2049);
const IOCTL_GET_BLACKLIST: u32 = ioctl(2050);
const IOCTL_SET_BLACKLIST: u32 = ioctl(2051);
const IOCTL_GET_ACTIVE: u32 = ioctl(2052);
const IOCTL_SET_ACTIVE: u32 = ioctl(2053);
const IOCTL_GET_WLINVERSE: u32 = ioctl(2054);

/// État du masquage, affiché dans l'interface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum HideState {
    #[default]
    Unknown,
    NotInstalled,
    Disabled,
    Waiting,
    Hidden,
    HiddenByUser,
    Busy,
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NotInstalled,
    /// Le périphérique de contrôle est déjà ouvert (HidHide Configuration Client ouvert ?).
    Busy,
    Win32(u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotInstalled => write!(f, "HidHide n'est pas installé"),
            Error::Busy => write!(f, "HidHide est occupé (HidHide Configuration Client ouvert ?)"),
            Error::Win32(code) => write!(f, "erreur Windows {code}"),
        }
    }
}

/// Accès au périphérique de contrôle `\\.\HidHide`. HidHide n'accepte qu'un
/// seul accès à la fois : on l'ouvre, on fait l'opération, on le referme.
struct Control(HANDLE);

impl Control {
    fn open() -> Result<Control, Error> {
        let name = wide(r"\\.\HidHide");
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(match unsafe { GetLastError() } {
                ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Error::NotInstalled,
                ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION => Error::Busy,
                code => Error::Win32(code),
            });
        }
        Ok(Control(handle))
    }

    fn get_list(&self, code: u32) -> Result<Vec<String>, Error> {
        // Premier appel : taille nécessaire. Sinon, un tampon largement suffisant.
        let mut needed = 0u32;
        let ok = unsafe { DeviceIoControl(self.0, code, null(), 0, null_mut(), 0, &mut needed, null_mut()) } != 0;
        let mut sizes = Vec::with_capacity(2);
        if ok && needed > 0 {
            sizes.push(needed as usize);
        }
        sizes.push(128 * 1024);
        let mut last_error = 0;
        for size in sizes {
            let mut buf = vec![0u16; size / 2 + 2];
            let mut returned = 0u32;
            let ok = unsafe {
                DeviceIoControl(
                    self.0,
                    code,
                    null(),
                    0,
                    buf.as_mut_ptr().cast(),
                    (buf.len() * 2) as u32,
                    &mut returned,
                    null_mut(),
                )
            } != 0;
            if ok {
                let len = (returned as usize / 2).min(buf.len());
                return Ok(from_multi_sz(&buf[..len]));
            }
            last_error = unsafe { GetLastError() };
        }
        Err(Error::Win32(last_error))
    }

    fn set_list(&self, code: u32, items: &[String]) -> Result<(), Error> {
        let buf = to_multi_sz(items);
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                self.0,
                code,
                buf.as_ptr().cast(),
                (buf.len() * 2) as u32,
                null_mut(),
                0,
                &mut returned,
                null_mut(),
            )
        } != 0;
        if ok {
            Ok(())
        } else {
            Err(Error::Win32(unsafe { GetLastError() }))
        }
    }

    fn get_bool(&self, code: u32) -> Result<bool, Error> {
        let mut value = 0u8;
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(self.0, code, null(), 0, (&mut value as *mut u8).cast(), 1, &mut returned, null_mut())
        } != 0;
        if ok {
            Ok(value != 0)
        } else {
            Err(Error::Win32(unsafe { GetLastError() }))
        }
    }

    fn set_bool(&self, code: u32, value: bool) -> Result<(), Error> {
        let value = value as u8;
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(self.0, code, (&value as *const u8).cast(), 1, null_mut(), 0, &mut returned, null_mut())
        } != 0;
        if ok {
            Ok(())
        } else {
            Err(Error::Win32(unsafe { GetLastError() }))
        }
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Gère le masquage de la manette pendant que DS4Rust tourne.
pub struct HideManager {
    enabled: bool,
    installed: bool,
}

impl HideManager {
    pub fn new() -> Self {
        HideManager { enabled: config::settings().hide_controller, installed: true }
    }

    /// Ajoute DS4Rust aux applications autorisées par HidHide (une seule fois).
    pub fn allow_self(&mut self) {
        let Some(me) = current_exe_dos_device_path() else {
            crate::log_warn!("HidHide : chemin de l'exécutable introuvable, autorisation ignorée");
            return;
        };
        let ctl = match Control::open() {
            Ok(c) => c,
            Err(Error::NotInstalled) => {
                self.installed = false;
                crate::log_info!("HidHide non installé : la vraie manette restera visible par les jeux");
                return;
            }
            Err(e) => {
                crate::log_warn!("HidHide : impossible d'autoriser DS4Rust ({e})");
                return;
            }
        };
        self.installed = true;
        if ctl.get_bool(IOCTL_GET_WLINVERSE).unwrap_or(false) {
            crate::log_warn!("HidHide est en mode « liste inversée » : liste des applications laissée telle quelle");
            return;
        }
        match ctl.get_list(IOCTL_GET_WHITELIST) {
            Ok(mut list) if !contains_ignore_case(&list, &me) => {
                list.push(me.clone());
                match ctl.set_list(IOCTL_SET_WHITELIST, &list) {
                    Ok(()) => crate::log_info!("HidHide : DS4Rust ajouté aux applications autorisées ({me})"),
                    Err(e) => crate::log_warn!("HidHide : impossible d'autoriser DS4Rust ({e})"),
                }
            }
            Ok(_) => crate::log_info!("HidHide : DS4Rust déjà autorisé"),
            Err(e) => crate::log_warn!("HidHide : lecture des applications autorisées impossible ({e})"),
        }
    }

    /// État à afficher quand aucune manette n'est connectée.
    pub fn idle_state(&self) -> HideState {
        if !self.installed {
            HideState::NotInstalled
        } else if self.enabled {
            HideState::Waiting
        } else {
            HideState::Disabled
        }
    }

    /// Applique le réglage à la manette qui vient de se connecter.
    pub fn apply(&mut self, instance_id: Option<&str>) -> HideState {
        let ctl = match Control::open() {
            Ok(c) => {
                self.installed = true;
                c
            }
            Err(Error::NotInstalled) => {
                self.installed = false;
                return HideState::NotInstalled;
            }
            Err(Error::Busy) => return HideState::Busy,
            Err(e) => return HideState::Error(e.to_string()),
        };
        let Some(id) = instance_id else {
            return if self.enabled {
                HideState::Error("identifiant de la manette introuvable".into())
            } else {
                HideState::Disabled
            };
        };
        match self.apply_with(&ctl, id) {
            Ok(state) => state,
            Err(e) => {
                crate::log_warn!("HidHide : {e}");
                HideState::Error(e.to_string())
            }
        }
    }

    fn apply_with(&mut self, ctl: &Control, id: &str) -> Result<HideState, Error> {
        let mut blacklist = ctl.get_list(IOCTL_GET_BLACKLIST)?;
        let active = ctl.get_bool(IOCTL_GET_ACTIVE)?;
        let listed = contains_ignore_case(&blacklist, id);
        let ours = contains_ignore_case(&config::settings().hidhide_added, id);

        if !self.enabled {
            return Ok(if listed && active && !ours { HideState::HiddenByUser } else { HideState::Disabled });
        }
        if !listed {
            blacklist.push(id.to_string());
            ctl.set_list(IOCTL_SET_BLACKLIST, &blacklist)?;
            config::update_settings(|s| s.hidhide_added.push(id.to_string()));
            crate::log_info!("HidHide : manette masquée aux jeux ({id})");
        }
        if !active {
            ctl.set_bool(IOCTL_SET_ACTIVE, true)?;
            config::update_settings(|s| s.hidhide_activated = true);
            crate::log_info!("HidHide : masquage activé");
        }
        Ok(if listed && !ours { HideState::HiddenByUser } else { HideState::Hidden })
    }

    /// L'utilisateur coche ou décoche « Masquer la manette ». `ids` : manettes connectées.
    pub fn set_enabled(&mut self, enabled: bool, ids: &[Option<String>]) -> HideState {
        self.enabled = enabled;
        if !enabled {
            self.restore();
        }
        let mut state = self.idle_state();
        for id in ids {
            state = self.apply(id.as_deref());
        }
        state
    }

    /// Retire tout ce que DS4Rust a ajouté à HidHide (à la fermeture, ou quand
    /// l'option est décochée). Sans effet si rien n'a été ajouté.
    pub fn restore(&mut self) {
        let saved = config::settings();
        if saved.hidhide_added.is_empty() && !saved.hidhide_activated {
            return;
        }
        let ctl = match Control::open() {
            Ok(c) => c,
            Err(e) => {
                crate::log_warn!(
                    "HidHide : impossible de restaurer la configuration ({e}), nouvel essai à la prochaine fermeture"
                );
                return;
            }
        };
        if !saved.hidhide_added.is_empty() {
            match ctl.get_list(IOCTL_GET_BLACKLIST) {
                Ok(mut list) => {
                    list.retain(|entry| !saved.hidhide_added.iter().any(|ours| eq_ignore_case(ours, entry)));
                    match ctl.set_list(IOCTL_SET_BLACKLIST, &list) {
                        Ok(()) => {
                            config::update_settings(|s| s.hidhide_added.clear());
                            crate::log_info!("HidHide : manette de nouveau visible par les jeux");
                        }
                        Err(e) => crate::log_warn!("HidHide : impossible de retirer la manette de la liste ({e})"),
                    }
                }
                Err(e) => crate::log_warn!("HidHide : lecture de la liste impossible ({e})"),
            }
        }
        if saved.hidhide_activated {
            match ctl.set_bool(IOCTL_SET_ACTIVE, false) {
                Ok(()) => {
                    config::update_settings(|s| s.hidhide_activated = false);
                    crate::log_info!("HidHide : masquage remis dans son état d'origine (désactivé)");
                }
                Err(e) => crate::log_warn!("HidHide : impossible de désactiver le masquage ({e})"),
            }
        }
    }
}
