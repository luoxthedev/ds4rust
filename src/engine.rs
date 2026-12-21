//! Moteur : détecte les manettes, leur attribue un emplacement (jusqu'à 4),
//! gère HidHide, ViGEmBus, le serveur DSU et les profils automatiques.
//! Chaque manette a son propre fil (voir `controller.rs`).
//!
//! Économe : sans manette, le moteur dort en attendant une notification de
//! branchement de Windows (vérification de secours toutes les 15 s).

use std::collections::HashMap;
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hidapi::{BusType, HidApi};

use crate::config::{self, same_name, Store, MAX_SLOTS};
use crate::controller::{self, CtrlCmd, Options};
use crate::dualsense::{self, Battery, Input, Link, Model};
use crate::hidhide::{HideManager, HideState};
use crate::mapping;
use crate::profile::{Profile, Special};
use crate::vigem::{self, Bus, TargetKind};
use crate::{dsu, util};

const RESCAN: Duration = Duration::from_secs(15);
const DEVICE_SETTLE: Duration = Duration::from_millis(400);
const AUTO_PROFILE_POLL: Duration = Duration::from_secs(1);
const DS4WINDOWS_POLL: Duration = Duration::from_secs(5);
const OPEN_RETRY: Duration = Duration::from_secs(10);

/// État de la manette virtuelle d'un emplacement.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PadStatus {
    #[default]
    Waiting,
    /// Pas de manette virtuelle (profil clavier / souris).
    Off,
    Active {
        kind: TargetKind,
        player: Option<u32>,
    },
    BusMissing,
    Error(String),
}

/// Une manette connectée, vue par l'interface.
#[derive(Clone, Debug, PartialEq)]
pub struct SlotInfo {
    pub model: Model,
    pub link: Link,
    pub mac: String,
    pub battery: Option<Battery>,
    pub profile: String,
    /// Profil choisi par une règle automatique.
    pub auto_profile: bool,
    pub pad: PadStatus,
    /// Couleur de la barre lumineuse choisie dans le profil.
    pub color: [u8; 3],
    pub firmware: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum BusStatus {
    #[default]
    Unknown,
    Ready,
    Missing,
    Error(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DsuStatus {
    #[default]
    Off,
    Listening(u16),
    Error(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub slots: [Option<SlotInfo>; MAX_SLOTS],
    pub bus: BusStatus,
    pub hide: HideState,
    pub dsu: DsuStatus,
    pub ds4windows: bool,
}

/// Évènements affichés en bulle de notification.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Connected { slot: usize, model: Model, link: Link },
    Disconnected { slot: usize },
    LowBattery { slot: usize, percent: u8 },
    ProfileSwitched { slot: usize, profile: String },
}

/// Entrées en direct d'une manette, pour la page de test.
#[derive(Clone, Copy, Debug, Default)]
pub struct Live {
    pub input: Input,
    /// Ce que reçoit la manette virtuelle.
    pub pad: mapping::PadState,
    /// Vitesse angulaire corrigée (°/s) et accélération (g).
    pub gyro: [f32; 3],
    pub accel: [f32; 3],
    pub gyro_active: bool,
}

/// État partagé entre le moteur, les fils des manettes et l'interface.
pub struct Shared {
    snap: Mutex<Snapshot>,
    version: AtomicU64,
    events: Mutex<Vec<Event>>,
    live: Mutex<Option<Live>>,
    live_version: AtomicU64,
    /// Emplacement observé par la page de test (+1), 0 = aucun.
    watch: AtomicUsize,
    /// Mode testeur : la manette observée n'envoie plus rien aux jeux.
    tester: AtomicBool,
    /// Rapports reçus par seconde, par emplacement.
    rates: [AtomicU32; MAX_SLOTS],
    notifier: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Shared {
    pub fn new() -> Arc<Shared> {
        Arc::new(Shared {
            snap: Mutex::new(Snapshot::default()),
            version: AtomicU64::new(1),
            events: Mutex::new(Vec::new()),
            live: Mutex::new(None),
            live_version: AtomicU64::new(0),
            watch: AtomicUsize::new(0),
            tester: AtomicBool::new(false),
            rates: Default::default(),
            notifier: OnceLock::new(),
        })
    }

    /// Fonction appelée (depuis n'importe quel fil) quand l'état change.
    pub fn set_notifier(&self, f: impl Fn() + Send + Sync + 'static) {
        let _ = self.notifier.set(Box::new(f));
    }

    fn notify(&self) {
        if let Some(f) = self.notifier.get() {
            f();
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snap.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Modifie l'état ; prévient l'interface seulement s'il a vraiment changé.
    pub fn update(&self, f: impl FnOnce(&mut Snapshot)) {
        let changed = match self.snap.lock() {
            Ok(mut s) => {
                let before = s.clone();
                f(&mut s);
                *s != before
            }
            Err(_) => false,
        };
        if changed {
            self.version.fetch_add(1, Ordering::Release);
            self.notify();
        }
    }

    pub fn update_slot(&self, slot: usize, f: impl FnOnce(&mut SlotInfo)) {
        self.update(|s| {
            if let Some(Some(info)) = s.slots.get_mut(slot) {
                f(info);
            }
        });
    }

    pub fn push_event(&self, e: Event) {
        if let Ok(mut events) = self.events.lock() {
            events.push(e);
        }
        self.notify();
    }

    pub fn take_events(&self) -> Vec<Event> {
        self.events.lock().map(|mut e| std::mem::take(&mut *e)).unwrap_or_default()
    }

    /// L'interface observe cet emplacement (ou plus aucun).
    pub fn watch(&self, slot: Option<usize>) {
        // Changer de manette observée (ou fermer la page) coupe toujours le mode testeur.
        self.set_tester(false);
        self.watch.store(slot.map_or(0, |s| s + 1), Ordering::Release);
        if slot.is_none() {
            if let Ok(mut l) = self.live.lock() {
                *l = None;
            }
        }
    }

    pub fn watching(&self, slot: usize) -> bool {
        self.watch.load(Ordering::Acquire) == slot + 1
    }

    pub fn set_tester(&self, on: bool) {
        if self.tester.swap(on, Ordering::AcqRel) != on {
            log_info!("Mode testeur {}", if on { "activé : les jeux ne reçoivent plus rien" } else { "désactivé" });
        }
    }

    /// Cette manette est-elle en mode testeur (observée, entrées non transmises) ?
    pub fn testing(&self, slot: usize) -> bool {
        self.tester.load(Ordering::Acquire) && self.watching(slot)
    }

    pub fn set_live(&self, live: Live) {
        if let Ok(mut l) = self.live.lock() {
            *l = Some(live);
        }
        self.live_version.fetch_add(1, Ordering::Release);
    }

    pub fn live(&self) -> Option<Live> {
        self.live.lock().ok().and_then(|l| *l)
    }

    pub fn live_version(&self) -> u64 {
        self.live_version.load(Ordering::Acquire)
    }

    pub fn set_rate(&self, slot: usize, per_second: u32) {
        if let Some(r) = self.rates.get(slot) {
            r.store(per_second, Ordering::Relaxed);
        }
    }

    pub fn rate(&self, slot: usize) -> u32 {
        self.rates.get(slot).map_or(0, |r| r.load(Ordering::Relaxed))
    }
}

/// Commandes envoyées au moteur (par l'interface ou par les fils des manettes).
pub enum Cmd {
    /// Windows signale un nouveau périphérique : relancer la recherche.
    DeviceChange,
    SetHide(bool),
    /// L'utilisateur choisit le profil d'un emplacement (enregistré).
    SetSlotProfile {
        slot: usize,
        name: String,
    },
    /// Un profil a été modifié dans l'éditeur.
    ProfileEdited {
        name: String,
        profile: Box<Profile>,
    },
    ProfileRenamed {
        old: String,
        new: String,
    },
    ProfileDeleted {
        name: String,
    },
    /// Les réglages ont changé (DSU, Bluetooth, batterie, profils auto…).
    SettingsChanged,
    Disconnect(usize),
    TestRumble(usize),
    RecalibrateGyro(usize),
    Quit,
    /// Envoyées par les fils des manettes.
    Ended {
        slot: usize,
    },
    Special {
        slot: usize,
        special: Special,
    },
}

pub struct EngineHandle {
    tx: Sender<Cmd>,
    thread: Option<JoinHandle<()>>,
}

impl EngineHandle {
    pub fn sender(&self) -> Sender<Cmd> {
        self.tx.clone()
    }

    /// Arrête tout proprement (manettes virtuelles débranchées, HidHide restauré).
    pub fn shutdown(&mut self) {
        let _ = self.tx.send(Cmd::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub fn start(shared: Arc<Shared>) -> EngineHandle {
    let (tx, rx) = mpsc::channel();
    let engine_tx = tx.clone();
    let thread = std::thread::Builder::new()
        .name("moteur".into())
        .spawn(move || {
            let mut engine = Engine::new(shared, engine_tx);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engine.run(&rx)));
            if result.is_err() {
                log_error!("Le moteur a planté : arrêt des manettes");
            }
            engine.shutdown();
        })
        .map_err(|e| log_error!("Impossible de démarrer le moteur : {e}"))
        .ok();
    EngineHandle { tx, thread }
}

struct Found {
    path: CString,
    model: Model,
    link: Link,
}

struct Slot {
    path: CString,
    tx: Sender<CtrlCmd>,
    thread: Option<JoinHandle<()>>,
    instance_id: Option<String>,
    profile: String,
    auto: bool,
}

struct Engine {
    shared: Arc<Shared>,
    tx: Sender<Cmd>,
    api: Option<HidApi>,
    bus: Option<Arc<Bus>>,
    bus_warned: bool,
    hide: HideManager,
    dsu: Option<Arc<dsu::Server>>,
    dsu_port: u16,
    store: Store,
    settings: config::Settings,
    slots: [Option<Slot>; MAX_SLOTS],
    open_failed: HashMap<CString, Instant>,
    full_warned: bool,
    /// Profil imposé par une règle automatique, et le programme qui l'a déclenché.
    auto_profile: Option<String>,
    foreground: String,
    next_scan: Instant,
    next_auto: Instant,
    next_ds4windows: Instant,
    quit: bool,
}

impl Engine {
    fn new(shared: Arc<Shared>, tx: Sender<Cmd>) -> Engine {
        let now = Instant::now();
        Engine {
            shared,
            tx,
            api: None,
            bus: None,
            bus_warned: false,
            hide: HideManager::new(),
            dsu: None,
            dsu_port: 0,
            store: Store::open_default(),
            settings: config::settings(),
            slots: Default::default(),
            open_failed: HashMap::new(),
            full_warned: false,
            auto_profile: None,
            foreground: String::new(),
            next_scan: now,
            next_auto: now,
            next_ds4windows: now,
            quit: false,
        }
    }

    fn run(&mut self, rx: &Receiver<Cmd>) {
        log_info!("Moteur démarré");
        self.hide.allow_self();
        let idle = self.hide.idle_state();
        self.shared.update(|s| s.hide = idle);
        self.connect_bus();
        self.apply_dsu();

        while !self.quit {
            let now = Instant::now();
            let deadline = self.next_scan.min(self.next_auto).min(self.next_ds4windows);
            match rx.recv_timeout(deadline.saturating_duration_since(now)) {
                Ok(cmd) => self.handle(cmd),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => self.quit = true,
            }
            if self.quit {
                break;
            }
            let now = Instant::now();
            if now >= self.next_scan {
                self.next_scan = now + RESCAN;
                self.scan();
            }
            if now >= self.next_auto {
                self.next_auto = now + AUTO_PROFILE_POLL;
                self.check_auto_profile();
            }
            if now >= self.next_ds4windows {
                self.next_ds4windows = now + DS4WINDOWS_POLL;
                let running = util::is_process_running("DS4Windows.exe");
                if running && !self.shared.snapshot().ds4windows {
                    log_warn!("DS4Windows est ouvert : risque de doubles entrées");
                }
                self.shared.update(|s| s.ds4windows = running);
            }
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::DeviceChange => self.next_scan = Instant::now() + DEVICE_SETTLE,
            Cmd::SetHide(on) => {
                let ids: Vec<Option<String>> = self.slots.iter().flatten().map(|s| s.instance_id.clone()).collect();
                let state = self.hide.set_enabled(on, &ids);
                self.shared.update(|s| s.hide = state);
            }
            Cmd::SetSlotProfile { slot, name } => {
                if slot >= MAX_SLOTS {
                    return;
                }
                config::update_settings(|s| s.slot_profiles[slot] = name.clone());
                self.settings = config::settings();
                self.switch_profile(slot, &name, false);
            }
            Cmd::ProfileEdited { name, profile } => {
                for slot in self.slots.iter().flatten().filter(|s| same_name(&s.profile, &name)) {
                    let _ = slot.tx.send(CtrlCmd::SetProfile {
                        name: slot.profile.clone(),
                        profile: profile.clone(),
                        auto: slot.auto,
                    });
                }
            }
            Cmd::ProfileRenamed { old, new } => {
                self.settings = config::settings();
                if self.auto_profile.as_deref().is_some_and(|p| same_name(p, &old)) {
                    self.auto_profile = Some(new.clone());
                }
                for i in 0..MAX_SLOTS {
                    if self.slots[i].as_ref().is_some_and(|s| same_name(&s.profile, &old)) {
                        let auto = self.slots[i].as_ref().is_some_and(|s| s.auto);
                        self.switch_profile(i, &new, auto);
                    }
                }
            }
            Cmd::ProfileDeleted { name } => {
                self.settings = config::settings();
                if self.auto_profile.as_deref().is_some_and(|p| same_name(p, &name)) {
                    self.auto_profile = None;
                }
                for i in 0..MAX_SLOTS {
                    if self.slots[i].as_ref().is_some_and(|s| same_name(&s.profile, &name)) {
                        let fallback = self.settings.slot_profile(i).to_string();
                        self.switch_profile(i, &fallback, false);
                    }
                }
            }
            Cmd::SettingsChanged => {
                let before = std::mem::replace(&mut self.settings, config::settings());
                self.apply_dsu();
                let options = self.options();
                for slot in self.slots.iter().flatten() {
                    let _ = slot.tx.send(CtrlCmd::Options(options));
                }
                let auto_off = !self.settings.auto_profiles && before.auto_profiles;
                if auto_off || self.settings.auto_rules != before.auto_rules {
                    // Règles modifiées : on repart de zéro au prochain contrôle.
                    self.foreground.clear();
                    if auto_off {
                        self.leave_auto_profile();
                    }
                }
            }
            Cmd::Disconnect(slot) => self.send_slot(slot, CtrlCmd::Disconnect),
            Cmd::TestRumble(slot) => self.send_slot(slot, CtrlCmd::TestRumble),
            Cmd::RecalibrateGyro(slot) => self.send_slot(slot, CtrlCmd::RecalibrateGyro),
            Cmd::Quit => self.quit = true,
            Cmd::Ended { slot } => self.slot_ended(slot),
            Cmd::Special { slot, special } => self.special(slot, special),
        }
    }

    fn send_slot(&self, slot: usize, cmd: CtrlCmd) {
        if let Some(Some(s)) = self.slots.get(slot) {
            let _ = s.tx.send(cmd);
        }
    }

    fn options(&self) -> Options {
        Options { low_battery: self.settings.low_battery, bt_idle_minutes: self.settings.bt_idle_minutes }
    }

    // ----- ViGEmBus et DSU ------------------------------------------------------------

    fn connect_bus(&mut self) {
        if self.bus.is_some() {
            return;
        }
        match Bus::connect() {
            Ok(bus) => {
                log_info!("ViGEmBus prêt");
                self.bus = Some(bus.clone());
                self.shared.update(|s| s.bus = BusStatus::Ready);
                for slot in self.slots.iter().flatten() {
                    let _ = slot.tx.send(CtrlCmd::SetBus(Some(bus.clone())));
                }
            }
            Err(vigem::Error::BusNotFound) => {
                self.shared.update(|s| s.bus = BusStatus::Missing);
                if !self.bus_warned {
                    self.bus_warned = true;
                    log_error!("ViGEmBus n'est pas installé : pas de manette virtuelle");
                }
            }
            Err(e) => {
                if !self.bus_warned {
                    self.bus_warned = true;
                    log_error!("Connexion à ViGEmBus impossible : {e}");
                }
                self.shared.update(|s| s.bus = BusStatus::Error(e.to_string()));
            }
        }
    }

    fn apply_dsu(&mut self) {
        let wanted = self.settings.dsu_enabled.then_some(self.settings.dsu_port);
        let running = self.dsu.as_ref().map(|_| self.dsu_port);
        if wanted == running {
            return;
        }
        if let Some(old) = self.dsu.take() {
            old.stop();
            log_info!("Serveur DSU arrêté");
        }
        let status = match wanted {
            None => DsuStatus::Off,
            Some(port) => match dsu::Server::start("127.0.0.1", port) {
                Ok(server) => {
                    log_info!("Serveur DSU à l'écoute sur 127.0.0.1:{port}");
                    self.dsu = Some(server);
                    self.dsu_port = port;
                    DsuStatus::Listening(port)
                }
                Err(e) => {
                    log_error!("Serveur DSU impossible sur le port {port} : {e}");
                    DsuStatus::Error(e.to_string())
                }
            },
        };
        self.shared.update(|s| s.dsu = status);
        for slot in self.slots.iter().flatten() {
            let _ = slot.tx.send(CtrlCmd::SetDsu(self.dsu.clone()));
        }
    }

    // ----- Détection des manettes ------------------------------------------------------

    fn enumerate(&mut self) -> Vec<Found> {
        if self.api.is_none() {
            match HidApi::new() {
                Ok(api) => self.api = Some(api),
                Err(e) => {
                    log_error!("Initialisation HID impossible : {e}");
                    return Vec::new();
                }
            }
        }
        let Some(api) = self.api.as_mut() else { return Vec::new() };
        if let Err(e) = api.reset_devices().and_then(|_| api.add_devices(dualsense::SONY_VID, 0)) {
            log_warn!("Recherche des manettes impossible : {e}");
            return Vec::new();
        }
        let mut found: Vec<Found> = Vec::new();
        for info in api.device_list() {
            let Some(model) = Model::from_pid(info.product_id()) else { continue };
            // Une seule collection « manette » (page 0x01, usage 0x05) par DualSense.
            if info.usage_page() != 0 && !(info.usage_page() == 0x01 && info.usage() == 0x05) {
                continue;
            }
            let path = info.path().to_owned();
            if found.iter().any(|f| f.path == path) {
                continue;
            }
            let lower = path.to_string_lossy().to_ascii_lowercase();
            let bt_path = lower.contains("00001124-0000-1000-8000-00805f9b34fb");
            let link =
                if matches!(info.bus_type(), BusType::Bluetooth) || bt_path { Link::Bluetooth } else { Link::Usb };
            found.push(Found { path, model, link });
        }
        // USB d'abord : si la même manette apparaît deux fois, le câble gagne.
        found.sort_by_key(|f| f.link == Link::Bluetooth);
        found
    }

    fn scan(&mut self) {
        let found = self.enumerate();
        self.open_failed.retain(|_, t| t.elapsed() < OPEN_RETRY);
        for dev in found {
            if self.slots.iter().flatten().any(|s| s.path == dev.path) || self.open_failed.contains_key(&dev.path) {
                continue;
            }
            let Some(slot) = self.slots.iter().position(Option::is_none) else {
                if !self.full_warned {
                    self.full_warned = true;
                    log_warn!("Déjà {MAX_SLOTS} manettes connectées : les suivantes sont ignorées");
                }
                break;
            };
            self.start_controller(slot, dev);
        }
    }

    fn start_controller(&mut self, slot: usize, dev: Found) {
        let Some(api) = self.api.as_ref() else { return };
        let device = match api.open_path(&dev.path) {
            Ok(d) => d,
            Err(first) => {
                // Peut-être masquée par HidHide sans que DS4Rust soit autorisé : on réessaie.
                self.hide.allow_self();
                match self.api.as_ref().map(|api| api.open_path(&dev.path)) {
                    Some(Ok(d)) => d,
                    Some(Err(e)) => {
                        log_warn!("Manette détectée mais impossible à ouvrir : {first} / {e}");
                        self.open_failed.insert(dev.path, Instant::now());
                        return;
                    }
                    None => return,
                }
            }
        };
        if self.bus.is_none() {
            self.connect_bus();
        }
        let (profile_name, auto) = match &self.auto_profile {
            Some(p) => (p.clone(), true),
            None => (self.settings.slot_profile(slot).to_string(), false),
        };
        let profile_name = if self.store.exists(&profile_name) { profile_name } else { config::DEFAULT_PROFILE.into() };
        let profile = self.store.load(&profile_name);
        let (tx, rx) = mpsc::channel();
        let path_text = dev.path.to_string_lossy().into_owned();
        let ctx = controller::Context {
            slot,
            device,
            model: dev.model,
            link: dev.link,
            profile_name: profile_name.clone(),
            profile,
            auto,
            bus: self.bus.clone(),
            dsu: self.dsu.clone(),
            shared: self.shared.clone(),
            engine: self.tx.clone(),
            rx,
            options: self.options(),
        };
        let thread = std::thread::Builder::new()
            .name(format!("manette-{}", slot + 1))
            .spawn(move || controller::run(ctx))
            .map_err(|e| log_error!("Impossible de démarrer le fil de la manette : {e}"))
            .ok();
        if thread.is_none() {
            return;
        }
        let instance_id = util::device_instance_id(&path_text);
        self.slots[slot] =
            Some(Slot { path: dev.path, tx, thread, instance_id: instance_id.clone(), profile: profile_name, auto });
        let state = self.hide.apply(instance_id.as_deref());
        self.shared.update(|s| s.hide = state);
    }

    fn slot_ended(&mut self, slot: usize) {
        let Some(Some(mut s)) = self.slots.get_mut(slot).map(Option::take) else { return };
        if let Some(t) = s.thread.take() {
            let _ = t.join();
        }
        self.full_warned = false;
        self.shared.set_rate(slot, 0);
        self.shared.update(|snap| snap.slots[slot] = None);
        if self.slots.iter().all(Option::is_none) {
            let idle = self.hide.idle_state();
            self.shared.update(|snap| snap.hide = idle);
        }
        // Une autre manette attend peut-être (reconnexion rapide, plus de 4 manettes).
        self.next_scan = Instant::now() + DEVICE_SETTLE;
    }

    // ----- Profils ---------------------------------------------------------------------

    fn switch_profile(&mut self, slot: usize, name: &str, auto: bool) {
        let name = if self.store.exists(name) { name.to_string() } else { config::DEFAULT_PROFILE.to_string() };
        let profile = Box::new(self.store.load(&name));
        if let Some(Some(s)) = self.slots.get_mut(slot) {
            s.profile = name.clone();
            s.auto = auto;
            let _ = s.tx.send(CtrlCmd::SetProfile { name, profile, auto });
        }
    }

    /// Profil suivant / précédent (bouton spécial de la manette).
    fn special(&mut self, slot: usize, special: Special) {
        let step: isize = match special {
            Special::NextProfile => 1,
            Special::PrevProfile => -1,
            _ => return,
        };
        let Some(Some(current)) = self.slots.get(slot).map(|s| s.as_ref().map(|s| s.profile.clone())) else { return };
        let names = self.store.list();
        if names.len() < 2 {
            return;
        }
        let index = names.iter().position(|n| same_name(n, &current)).unwrap_or(0) as isize;
        let next = names[(index + step).rem_euclid(names.len() as isize) as usize].clone();
        config::update_settings(|s| s.slot_profiles[slot] = next.clone());
        self.settings = config::settings();
        self.switch_profile(slot, &next, false);
        log_info!("Manette {} : profil « {next} »", slot + 1);
        self.shared.push_event(Event::ProfileSwitched { slot, profile: next });
    }

    fn check_auto_profile(&mut self) {
        let active = self.settings.auto_profiles && !self.settings.auto_rules.is_empty();
        if !active || self.slots.iter().all(Option::is_none) {
            return;
        }
        let Some(exe) = util::foreground_exe() else { return };
        if exe == self.foreground {
            return;
        }
        self.foreground = exe.clone();
        // La fenêtre de DS4Rust au premier plan ne change rien.
        let own = std::env::current_exe().ok().and_then(|p| p.to_str().map(str::to_lowercase));
        if own.is_some_and(|own| own == exe.to_lowercase()) {
            return;
        }
        match config::match_auto_rule(&self.settings.auto_rules, &exe).map(str::to_string) {
            Some(profile) => {
                if self.auto_profile.as_deref().is_some_and(|p| same_name(p, &profile)) {
                    return;
                }
                if !self.store.exists(&profile) {
                    log_warn!("Profil automatique « {profile} » introuvable");
                    return;
                }
                log_info!("Profil automatique « {profile} » pour {exe}");
                self.auto_profile = Some(profile.clone());
                for slot in 0..MAX_SLOTS {
                    if self.slots[slot].is_some() {
                        self.switch_profile(slot, &profile, true);
                        self.shared.push_event(Event::ProfileSwitched { slot, profile: profile.clone() });
                    }
                }
            }
            None => self.leave_auto_profile(),
        }
    }

    /// Retour aux profils choisis par l'utilisateur.
    fn leave_auto_profile(&mut self) {
        if self.auto_profile.take().is_none() {
            return;
        }
        log_info!("Fin du profil automatique");
        for slot in 0..MAX_SLOTS {
            if self.slots[slot].as_ref().is_some_and(|s| s.auto) {
                let name = self.settings.slot_profile(slot).to_string();
                self.switch_profile(slot, &name, false);
                self.shared.push_event(Event::ProfileSwitched { slot, profile: name });
            }
        }
    }

    fn shutdown(&mut self) {
        for slot in self.slots.iter().flatten() {
            let _ = slot.tx.send(CtrlCmd::Quit);
        }
        for slot in self.slots.iter_mut().flatten() {
            if let Some(t) = slot.thread.take() {
                let _ = t.join();
            }
        }
        self.slots = Default::default();
        if let Some(dsu) = self.dsu.take() {
            dsu.stop();
        }
        self.hide.restore();
        self.bus = None;
        log_info!("Moteur arrêté");
    }
}
