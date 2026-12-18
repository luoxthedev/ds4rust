//! Icône de la zone de notification, et fenêtre cachée qui reçoit les messages
//! de Windows : branchement d'un périphérique, changement de thème, fin de
//! session, et la demande d'une deuxième instance d'afficher la fenêtre.
//!
//! La procédure de fenêtre ne touche jamais l'interface Slint directement :
//! elle transmet des `Action` que l'interface traite dans sa boucle.

use std::cell::{Cell, RefCell};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::mpsc::Sender;

use windows_sys::Win32::Devices::HumanInterfaceDevice::GUID_DEVINTERFACE_HID;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_NOSOUND, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, FindWindowW, GetCursorPos, GetWindowThreadProcessId, PostMessageW, RegisterClassExW,
    RegisterDeviceNotificationW, RegisterWindowMessageW, SetForegroundWindow, SetMenuDefaultItem, TrackPopupMenu,
    DBT_DEVICEARRIVAL, DBT_DEVTYP_DEVICEINTERFACE, DEVICE_NOTIFY_WINDOW_HANDLE, DEV_BROADCAST_DEVICEINTERFACE_W,
    DEV_BROADCAST_HDR, HICON, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DEVICECHANGE, WM_ENDSESSION, WM_LBUTTONDBLCLK, WM_LBUTTONUP,
    WM_NULL, WM_QUERYENDSESSION, WM_RBUTTONUP, WM_SETTINGCHANGE, WNDCLASSEXW, WS_OVERLAPPED,
};

use crate::dualsense::Battery;
use crate::engine::Cmd;
use crate::icon;
use crate::util::{copy_wide, taskbar_is_light, wide};

const CLASS_NAME: &str = "DS4RustTray";
const WM_APP_TRAY: u32 = WM_APP + 2;
const WM_APP_SHOW: u32 = WM_APP + 3;
const TRAY_ID: u32 = 1;
const ID_OPEN: usize = 1001;
const ID_HIDE: usize = 1002;
const ID_QUIT: usize = 1003;

/// Ce que l'icône demande à l'interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    ToggleHide,
    Quit,
    /// Le thème de Windows a changé (clair / sombre).
    ThemeChanged,
}

struct Tray {
    hwnd: HWND,
    engine: Sender<Cmd>,
    on_action: Box<dyn Fn(Action)>,
    on_end_session: Box<dyn Fn()>,
    app_icon: HICON,
    taskbar_created: u32,
    added: Cell<bool>,
    /// Icône de batterie dessinée (null : icône de l'application).
    icon: Cell<HICON>,
    battery: Cell<Option<Battery>>,
    connected: Cell<bool>,
    tooltip: RefCell<String>,
    light: Cell<bool>,
    hide_checked: Cell<bool>,
}

thread_local! {
    static TRAY: RefCell<Option<Rc<Tray>>> = const { RefCell::new(None) };
}

fn tray() -> Option<Rc<Tray>> {
    TRAY.with(|t| t.borrow().clone())
}

/// Une autre instance tourne déjà : on lui demande d'afficher sa fenêtre.
pub fn activate_existing_instance() {
    let class = wide(CLASS_NAME);
    unsafe {
        let hwnd = FindWindowW(class.as_ptr(), null());
        if !hwnd.is_null() {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            AllowSetForegroundWindow(pid);
            PostMessageW(hwnd, WM_APP_SHOW, 0, 0);
        }
    }
}

/// Crée la fenêtre cachée et l'icône. `on_action` est appelé depuis la procédure
/// de fenêtre : il doit seulement transmettre l'action à la boucle de l'interface.
/// `on_end_session` est appelé quand Windows ferme la session (tout arrêter, vite).
pub fn create(engine: Sender<Cmd>, on_action: impl Fn(Action) + 'static, on_end_session: impl Fn() + 'static) -> bool {
    unsafe {
        let hinstance = GetModuleHandleW(null());
        let class = wide(CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: icon::app_icon(false),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
            hIconSm: icon::app_icon(true),
        };
        if RegisterClassExW(&wc) == 0 {
            log_error!("Impossible d'enregistrer la classe de la fenêtre de notification");
            return false;
        }
        // Fenêtre de premier niveau jamais affichée (une fenêtre « message only »
        // ne recevrait ni TaskbarCreated ni les changements de thème).
        let title = wide("DS4Rust");
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinstance,
            null(),
        );
        if hwnd.is_null() {
            log_error!("Impossible de créer la fenêtre de notification");
            return false;
        }
        let tray = Rc::new(Tray {
            hwnd,
            engine,
            on_action: Box::new(on_action),
            on_end_session: Box::new(on_end_session),
            app_icon: icon::app_icon(true),
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            added: Cell::new(false),
            icon: Cell::new(null_mut()),
            battery: Cell::new(None),
            connected: Cell::new(false),
            tooltip: RefCell::new("DS4Rust".into()),
            light: Cell::new(taskbar_is_light()),
            hide_checked: Cell::new(false),
        });
        TRAY.with(|t| *t.borrow_mut() = Some(tray.clone()));
        tray.add();
        tray.register_device_notifications();
        true
    }
}

/// Met à jour l'icône (batterie de la première manette) et l'info-bulle.
pub fn set_status(battery: Option<Battery>, connected: bool, tooltip: &str) {
    if let Some(t) = tray() {
        let same = t.battery.get() == battery && t.connected.get() == connected && *t.tooltip.borrow() == tooltip;
        if same {
            return;
        }
        t.battery.set(battery);
        t.connected.set(connected);
        *t.tooltip.borrow_mut() = tooltip.to_string();
        t.refresh();
    }
}

/// État de la case « Cacher la vraie manette » du menu.
pub fn set_hide_checked(on: bool) {
    if let Some(t) = tray() {
        t.hide_checked.set(on);
    }
}

/// Bulle de notification (silencieuse).
pub fn balloon(title: &str, text: &str) {
    if let Some(t) = tray() {
        if !t.added.get() {
            return;
        }
        let mut nid = t.data();
        nid.uFlags = NIF_INFO;
        copy_wide(&mut nid.szInfoTitle, title);
        copy_wide(&mut nid.szInfo, text);
        nid.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND;
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
    }
}

/// Retire l'icône et détruit la fenêtre cachée.
pub fn remove() {
    if let Some(t) = TRAY.with(|t| t.borrow_mut().take()) {
        t.remove_icon();
        let icon = t.icon.replace(null_mut());
        unsafe {
            if !icon.is_null() {
                DestroyIcon(icon);
            }
            DestroyWindow(t.hwnd);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match tray().and_then(|t| t.handle(msg, wparam, lparam)) {
        Some(result) => result,
        None => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

impl Tray {
    fn handle(&self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_APP_TRAY => {
                match (lparam as u32) & 0xFFFF {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => (self.on_action)(Action::Open),
                    WM_RBUTTONUP | WM_CONTEXTMENU => self.show_menu(),
                    _ => {}
                }
                Some(0)
            }
            WM_APP_SHOW => {
                (self.on_action)(Action::Open);
                Some(0)
            }
            WM_DEVICECHANGE => {
                if wparam == DBT_DEVICEARRIVAL as usize && is_sony_interface(lparam) {
                    let _ = self.engine.send(Cmd::DeviceChange);
                }
                Some(1)
            }
            WM_SETTINGCHANGE => {
                if setting_name(lparam).as_deref() == Some("ImmersiveColorSet") {
                    let light = taskbar_is_light();
                    if light != self.light.replace(light) {
                        self.refresh();
                    }
                    (self.on_action)(Action::ThemeChanged);
                }
                None
            }
            WM_QUERYENDSESSION => Some(1),
            WM_ENDSESSION => {
                if wparam != 0 {
                    log_info!("Fin de la session Windows");
                    (self.on_end_session)();
                    self.remove_icon();
                }
                Some(0)
            }
            WM_CLOSE => {
                // Demande de fermeture venue d'ailleurs (installateur…) : on quitte proprement.
                (self.on_action)(Action::Quit);
                Some(0)
            }
            _ if msg == self.taskbar_created && msg != 0 => {
                // L'Explorateur a redémarré : l'icône a disparu, on la remet.
                self.added.set(false);
                self.add();
                Some(0)
            }
            _ => None,
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = TRAY_ID;
        nid
    }

    fn current_icon(&self) -> HICON {
        let icon = self.icon.get();
        if icon.is_null() {
            self.app_icon
        } else {
            icon
        }
    }

    fn add(&self) {
        let mut nid = self.data();
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = self.current_icon();
        copy_wide(&mut nid.szTip, &self.tooltip.borrow());
        if unsafe { Shell_NotifyIconW(NIM_ADD, &nid) } != 0 {
            self.added.set(true);
        } else {
            log_warn!("Impossible d'ajouter l'icône dans la zone de notification");
        }
    }

    /// Redessine l'icône de batterie et met à jour l'info-bulle.
    fn refresh(&self) {
        let new_icon =
            if self.connected.get() { icon::battery_icon(self.battery.get(), self.light.get()) } else { None };
        let old_icon = self.icon.replace(new_icon.unwrap_or(null_mut()));
        if self.added.get() {
            let mut nid = self.data();
            nid.uFlags = NIF_ICON | NIF_TIP;
            nid.hIcon = self.current_icon();
            copy_wide(&mut nid.szTip, &self.tooltip.borrow());
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
        } else {
            self.add();
        }
        if !old_icon.is_null() {
            unsafe { DestroyIcon(old_icon) };
        }
    }

    fn remove_icon(&self) {
        if self.added.replace(false) {
            let nid = self.data();
            unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
        }
    }

    fn register_device_notifications(&self) {
        unsafe {
            let mut filter: DEV_BROADCAST_DEVICEINTERFACE_W = zeroed();
            filter.dbcc_size = size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32;
            filter.dbcc_devicetype = DBT_DEVTYP_DEVICEINTERFACE;
            filter.dbcc_classguid = GUID_DEVINTERFACE_HID;
            let handle = RegisterDeviceNotificationW(
                self.hwnd,
                (&filter as *const DEV_BROADCAST_DEVICEINTERFACE_W).cast(),
                DEVICE_NOTIFY_WINDOW_HANDLE,
            );
            if handle.is_null() {
                log_warn!("Notifications de branchement indisponibles : vérification toutes les 15 s");
            }
        }
    }

    fn show_menu(&self) {
        unsafe {
            let menu = CreatePopupMenu();
            let open = wide("Ouvrir DS4Rust");
            let hide = wide("Cacher la vraie manette aux jeux");
            let quit = wide("Quitter");
            let hide_flag = if self.hide_checked.get() { MF_CHECKED } else { MF_UNCHECKED };
            AppendMenuW(menu, MF_STRING, ID_OPEN, open.as_ptr());
            AppendMenuW(menu, MF_STRING | hide_flag, ID_HIDE, hide.as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, ID_QUIT, quit.as_ptr());
            SetMenuDefaultItem(menu, ID_OPEN as u32, 0);
            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            // Nécessaire pour que le menu se ferme quand on clique ailleurs.
            SetForegroundWindow(self.hwnd);
            let cmd =
                TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, pt.x, pt.y, 0, self.hwnd, null());
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
            match cmd as usize {
                ID_OPEN => (self.on_action)(Action::Open),
                ID_HIDE => (self.on_action)(Action::ToggleHide),
                ID_QUIT => (self.on_action)(Action::Quit),
                _ => {}
            }
        }
    }
}

/// Nom du réglage modifié dans un WM_SETTINGCHANGE (« ImmersiveColorSet » pour le thème).
fn setting_name(lparam: LPARAM) -> Option<String> {
    if lparam == 0 {
        return None;
    }
    unsafe {
        let p = lparam as *const u16;
        let len = (0..256).take_while(|&i| *p.add(i) != 0).count();
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)))
    }
}

/// La notification de branchement concerne-t-elle un périphérique Sony ?
fn is_sony_interface(lparam: LPARAM) -> bool {
    if lparam == 0 {
        return false;
    }
    unsafe {
        let header = &*(lparam as *const DEV_BROADCAST_HDR);
        if header.dbch_devicetype != DBT_DEVTYP_DEVICEINTERFACE {
            return false;
        }
        let iface = lparam as *const DEV_BROADCAST_DEVICEINTERFACE_W;
        let name = std::ptr::addr_of!((*iface).dbcc_name) as *const u16;
        let max_len = (header.dbch_size as usize).saturating_sub(size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() - 2) / 2;
        let len = (0..max_len.min(2048)).take_while(|&i| *name.add(i) != 0).count();
        let name = String::from_utf16_lossy(std::slice::from_raw_parts(name, len)).to_ascii_lowercase();
        name.contains("054c")
    }
}
