//! Client ViGEmBus minimal : branche des manettes virtuelles Xbox 360 ou
//! DualShock 4 (avec gyroscope et pavé tactile) et reçoit les vibrations et
//! la couleur demandées par les jeux.
//!
//! Remplace la bibliothèque `vigem-client` : moins de dépendances, gestion
//! correcte des entrées/sorties asynchrones et rapport DS4 étendu.

use std::ffi::c_void;
use std::fmt;
use std::mem::{size_of, zeroed};
use std::ptr::{addr_of, null, null_mut};
use std::sync::Arc;

use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_IO_PENDING, GENERIC_READ,
    GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_NO_BUFFERING, FILE_FLAG_OVERLAPPED, FILE_FLAG_WRITE_THROUGH,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
};
use windows_sys::Win32::System::IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED};

use crate::mapping::XState;

const GUID_DEVINTERFACE_VIGEM: GUID = GUID::from_u128(0x96E42B22_F5E9_42F8_B043_ED0F932F014F);

const IOCTL_PLUGIN_TARGET: u32 = 0x2AA004;
const IOCTL_UNPLUG_TARGET: u32 = 0x2AA008;
const IOCTL_CHECK_VERSION: u32 = 0x2AA00C;
const IOCTL_WAIT_DEVICE_READY: u32 = 0x2AA010;
const IOCTL_XUSB_REQUEST_NOTIFICATION: u32 = 0x2AE804;
const IOCTL_XUSB_SUBMIT_REPORT: u32 = 0x2AA808;
const IOCTL_DS4_SUBMIT_REPORT: u32 = 0x2AA80C;
const IOCTL_DS4_REQUEST_NOTIFICATION: u32 = 0x2AE810;
const IOCTL_XUSB_GET_USER_INDEX: u32 = 0x2AE81C;

const BUS_VERSION: u32 = 1;
/// Numéros de série essayés pour une nouvelle manette (les autres
/// programmes, comme DS4Windows, peuvent en occuper quelques-uns).
const MAX_SERIAL: u32 = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// ViGEmBus n'est pas installé.
    BusNotFound,
    /// Le pilote refuse l'accès.
    BusAccessDenied,
    /// Pilote trop ancien ou incompatible.
    VersionMismatch,
    /// Impossible de trouver un numéro libre pour la manette virtuelle.
    NoFreeSlot,
    Win32(u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::BusNotFound => write!(f, "ViGEmBus n'est pas installé"),
            Error::BusAccessDenied => write!(f, "accès à ViGEmBus refusé"),
            Error::VersionMismatch => write!(f, "version de ViGEmBus incompatible"),
            Error::NoFreeSlot => write!(f, "plus de place pour une manette virtuelle"),
            Error::Win32(code) => write!(f, "erreur Windows {code}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Xbox360,
    DualShock4,
}

impl TargetKind {
    fn ids(self) -> (i32, u16, u16) {
        match self {
            TargetKind::Xbox360 => (0, 0x045E, 0x028E),
            TargetKind::DualShock4 => (2, 0x054C, 0x05C4),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            TargetKind::Xbox360 => "Xbox 360",
            TargetKind::DualShock4 => "DualShock 4",
        }
    }
}

/// Retour du jeu vers la manette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notification {
    /// `led` : numéro de joueur XInput (0 à 3) choisi par Windows.
    Xbox {
        large: u8,
        small: u8,
        led: u8,
    },
    Ds4 {
        large: u8,
        small: u8,
        color: [u8; 3],
    },
}

/// Évènement Windows à réinitialisation manuelle, fermé automatiquement.
struct Event(HANDLE);

impl Event {
    fn new() -> Result<Event, Error> {
        let h = unsafe { CreateEventW(null(), 1, 0, null()) };
        if h.is_null() {
            Err(Error::Win32(unsafe { GetLastError() }))
        } else {
            Ok(Event(h))
        }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

// Un évènement peut être signalé depuis n'importe quel fil.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

/// Connexion au pilote ViGEmBus, partagée par toutes les manettes virtuelles.
/// Fermer la connexion débranche toutes les manettes qu'elle a créées.
pub struct Bus {
    handle: HANDLE,
}

unsafe impl Send for Bus {}
unsafe impl Sync for Bus {}

impl Drop for Bus {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}

impl Bus {
    pub fn connect() -> Result<Arc<Bus>, Error> {
        let paths = interface_paths();
        if paths.is_empty() {
            return Err(Error::BusNotFound);
        }
        let mut error = Error::BusNotFound;
        for path in paths {
            let handle = unsafe {
                CreateFileW(
                    path.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    null(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL | FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH | FILE_FLAG_OVERLAPPED,
                    null_mut(),
                )
            };
            if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                let code = unsafe { GetLastError() };
                error = if code == ERROR_ACCESS_DENIED { Error::BusAccessDenied } else { Error::Win32(code) };
                continue;
            }
            let bus = Bus { handle };
            let Ok(event) = Event::new() else { continue };
            let check = [8u32, BUS_VERSION];
            match bus.ioctl(&event, IOCTL_CHECK_VERSION, as_bytes(&check), null_mut(), 0) {
                Ok(_) => return Ok(Arc::new(bus)),
                Err(_) => error = Error::VersionMismatch,
            }
        }
        Err(error)
    }

    /// Envoie une commande au pilote et attend sa réponse.
    fn ioctl(&self, event: &Event, code: u32, input: &[u8], output: *mut c_void, output_len: u32) -> Result<u32, u32> {
        unsafe {
            let mut ov: OVERLAPPED = zeroed();
            ov.hEvent = event.0;
            let mut transferred = 0u32;
            let ok = DeviceIoControl(
                self.handle,
                code,
                input.as_ptr().cast(),
                input.len() as u32,
                output,
                output_len,
                &mut transferred,
                &mut ov,
            );
            if ok != 0 {
                return Ok(transferred);
            }
            let err = GetLastError();
            if err != ERROR_IO_PENDING {
                return Err(err);
            }
            if GetOverlappedResult(self.handle, &ov, &mut transferred, 1) == 0 {
                return Err(GetLastError());
            }
            Ok(transferred)
        }
    }
}

/// Chemins des interfaces ViGEmBus présentes (UTF-16 terminés par un zéro).
fn interface_paths() -> Vec<Vec<u16>> {
    let mut paths = Vec::new();
    unsafe {
        let set =
            SetupDiGetClassDevsW(&GUID_DEVINTERFACE_VIGEM, null(), null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set == -1 || set == 0 {
            return paths;
        }
        for index in 0..16 {
            let mut data: SP_DEVICE_INTERFACE_DATA = zeroed();
            data.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(set, null(), &GUID_DEVINTERFACE_VIGEM, index, &mut data) == 0 {
                break;
            }
            let mut required = 0u32;
            SetupDiGetDeviceInterfaceDetailW(set, &data, null_mut(), 0, &mut required, null_mut());
            if (required as usize) < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() {
                continue;
            }
            // Tampon aligné sur 8 octets pour la structure de détail.
            let mut buf = vec![0u64; (required as usize).div_ceil(8)];
            let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &data, detail, required, null_mut(), null_mut()) == 0 {
                continue;
            }
            let start = addr_of!((*detail).DevicePath) as *const u16;
            let offset = start as usize - detail as usize;
            let max = (required as usize).saturating_sub(offset) / 2;
            let chars = std::slice::from_raw_parts(start, max);
            let end = chars.iter().position(|&c| c == 0).unwrap_or(max);
            if end > 0 {
                let mut path = chars[..end].to_vec();
                path.push(0);
                paths.push(path);
            }
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    paths
}

fn as_bytes<T: Copy>(v: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts((v as *const T).cast::<u8>(), size_of::<T>()) }
}

/// Une manette virtuelle branchée. La débrancher en la libérant.
pub struct Target {
    bus: Arc<Bus>,
    kind: TargetKind,
    serial: u32,
    event: Event,
    /// Le pilote accepte le rapport DS4 complet (gyroscope, pavé tactile).
    ds4_extended: bool,
    listener: Option<Arc<Event>>,
}

// Utilisée par un seul fil à la fois.
unsafe impl Send for Target {}

impl Target {
    pub fn plug(bus: &Arc<Bus>, kind: TargetKind) -> Result<Target, Error> {
        let event = Event::new()?;
        let (target_type, vendor, product) = kind.ids();
        let mut last_error = 0;
        for serial in 1..=MAX_SERIAL {
            let mut plugin = [0u8; 16];
            plugin[0..4].copy_from_slice(&16u32.to_le_bytes());
            plugin[4..8].copy_from_slice(&serial.to_le_bytes());
            plugin[8..12].copy_from_slice(&target_type.to_le_bytes());
            plugin[12..14].copy_from_slice(&vendor.to_le_bytes());
            plugin[14..16].copy_from_slice(&product.to_le_bytes());
            match bus.ioctl(&event, IOCTL_PLUGIN_TARGET, &plugin, null_mut(), 0) {
                Ok(_) => {
                    let target = Target {
                        bus: bus.clone(),
                        kind,
                        serial,
                        event,
                        ds4_extended: kind == TargetKind::DualShock4,
                        listener: None,
                    };
                    // Attend que Windows ait installé la manette. Les pilotes
                    // antérieurs à 1.17 ne connaissent pas cette commande.
                    let wait = [8u32, serial];
                    return match target.bus.ioctl(
                        &target.event,
                        IOCTL_WAIT_DEVICE_READY,
                        as_bytes(&wait),
                        null_mut(),
                        0,
                    ) {
                        Ok(_) | Err(ERROR_INVALID_PARAMETER) => Ok(target),
                        Err(code) => Err(Error::Win32(code)), // `target` débranchée en sortant
                    };
                }
                // Numéro déjà pris (par nous ou un autre programme) : suivant.
                Err(code) => last_error = code,
            }
        }
        if last_error == ERROR_INVALID_PARAMETER {
            Err(Error::NoFreeSlot)
        } else {
            Err(Error::Win32(last_error))
        }
    }

    pub fn kind(&self) -> TargetKind {
        self.kind
    }

    pub fn update_xbox(&self, s: &XState) -> Result<(), Error> {
        let mut r = [0u8; 20];
        r[0..4].copy_from_slice(&20u32.to_le_bytes());
        r[4..8].copy_from_slice(&self.serial.to_le_bytes());
        r[8..10].copy_from_slice(&s.buttons.to_le_bytes());
        r[10] = s.left_trigger;
        r[11] = s.right_trigger;
        r[12..14].copy_from_slice(&s.lx.to_le_bytes());
        r[14..16].copy_from_slice(&s.ly.to_le_bytes());
        r[16..18].copy_from_slice(&s.rx.to_le_bytes());
        r[18..20].copy_from_slice(&s.ry.to_le_bytes());
        self.bus.ioctl(&self.event, IOCTL_XUSB_SUBMIT_REPORT, &r, null_mut(), 0).map(|_| ()).map_err(Error::Win32)
    }

    /// `report` : rapport d'entrée DS4 USB sans son identifiant (63 octets).
    pub fn update_ds4(&mut self, report: &[u8; 63]) -> Result<(), Error> {
        if self.ds4_extended {
            let mut r = [0u8; 71];
            r[0..4].copy_from_slice(&71u32.to_le_bytes());
            r[4..8].copy_from_slice(&self.serial.to_le_bytes());
            r[8..].copy_from_slice(report);
            match self.bus.ioctl(&self.event, IOCTL_DS4_SUBMIT_REPORT, &r, null_mut(), 0) {
                Ok(_) => return Ok(()),
                // Pilote ancien : rapport simple, sans gyroscope ni pavé tactile.
                Err(ERROR_INVALID_PARAMETER) => {
                    self.ds4_extended = false;
                    crate::log_warn!("ViGEmBus ancien : la manette DS4 virtuelle n'aura ni gyroscope ni pavé tactile");
                }
                Err(code) => return Err(Error::Win32(code)),
            }
        }
        let mut r = [0u8; 20];
        r[0..4].copy_from_slice(&20u32.to_le_bytes());
        r[4..8].copy_from_slice(&self.serial.to_le_bytes());
        r[8..17].copy_from_slice(&report[..9]);
        self.bus.ioctl(&self.event, IOCTL_DS4_SUBMIT_REPORT, &r, null_mut(), 0).map(|_| ()).map_err(Error::Win32)
    }

    /// Numéro de joueur XInput (0 à 3), attribué par Windows peu après le branchement.
    pub fn user_index(&self) -> Option<u32> {
        if self.kind != TargetKind::Xbox360 {
            return None;
        }
        let input = [12u32, self.serial, 0];
        let mut output = [0u32; 3];
        self.bus
            .ioctl(&self.event, IOCTL_XUSB_GET_USER_INDEX, as_bytes(&input), output.as_mut_ptr().cast(), 12)
            .ok()
            .map(|_| output[2])
    }

    /// Lance un fil qui attend les retours du jeu (vibrations, numéro de
    /// joueur, couleur) et appelle `on_notify` pour chacun.
    pub fn listen(&mut self, on_notify: impl FnMut(Notification) + Send + 'static) -> Result<(), Error> {
        if self.listener.is_some() {
            return Ok(());
        }
        let cancel = Arc::new(Event::new()?);
        let io_event = Event::new()?;
        let bus = self.bus.clone();
        let (serial, kind) = (self.serial, self.kind);
        let thread_cancel = cancel.clone();
        std::thread::Builder::new()
            .name("vigem-retour".into())
            .spawn(move || notification_loop(bus, kind, serial, io_event, thread_cancel, on_notify))
            .map_err(|_| Error::Win32(0))?;
        self.listener = Some(cancel);
        Ok(())
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        if let Some(cancel) = self.listener.take() {
            unsafe { SetEvent(cancel.0) };
        }
        let unplug = [8u32, self.serial];
        let _ = self.bus.ioctl(&self.event, IOCTL_UNPLUG_TARGET, as_bytes(&unplug), null_mut(), 0);
    }
}

fn notification_loop(
    bus: Arc<Bus>,
    kind: TargetKind,
    serial: u32,
    io_event: Event,
    cancel: Arc<Event>,
    mut on_notify: impl FnMut(Notification),
) {
    let (code, size) = match kind {
        TargetKind::Xbox360 => (IOCTL_XUSB_REQUEST_NOTIFICATION, 12usize),
        TargetKind::DualShock4 => (IOCTL_DS4_REQUEST_NOTIFICATION, 16usize),
    };
    loop {
        if unsafe { WaitForSingleObject(cancel.0, 0) } == WAIT_OBJECT_0 {
            return;
        }
        let mut request = [0u8; 16];
        request[0..4].copy_from_slice(&(size as u32).to_le_bytes());
        request[4..8].copy_from_slice(&serial.to_le_bytes());
        let mut answer = [0u8; 16];
        unsafe {
            let mut ov: OVERLAPPED = zeroed();
            ov.hEvent = io_event.0;
            let mut transferred = 0u32;
            let ok = DeviceIoControl(
                bus.handle,
                code,
                request.as_ptr().cast(),
                size as u32,
                answer.as_mut_ptr().cast(),
                size as u32,
                &mut transferred,
                &mut ov,
            );
            if ok == 0 {
                if GetLastError() != ERROR_IO_PENDING {
                    return; // manette débranchée
                }
                let handles = [io_event.0, cancel.0];
                let woke = WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE);
                if woke != WAIT_OBJECT_0 {
                    // Arrêt demandé : annule la demande en cours et attend sa fin
                    // avant de libérer `ov`.
                    CancelIoEx(bus.handle, &ov);
                    GetOverlappedResult(bus.handle, &ov, &mut transferred, 1);
                    return;
                }
                if GetOverlappedResult(bus.handle, &ov, &mut transferred, 1) == 0 {
                    return;
                }
            }
        }
        let notification = match kind {
            TargetKind::Xbox360 => Notification::Xbox { large: answer[8], small: answer[9], led: answer[10] },
            TargetKind::DualShock4 => {
                Notification::Ds4 { small: answer[8], large: answer[9], color: [answer[10], answer[11], answer[12]] }
            }
        };
        on_notify(notification);
    }
}
