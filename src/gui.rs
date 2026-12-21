//! Interface graphique (Slint) et lien avec le moteur.
//!
//! La fenêtre n'existe que lorsqu'elle est ouverte : fermée, elle est détruite
//! pour rendre la mémoire, et il ne reste que l'icône de la zone de notification.
//! Les minuteries de l'interface ne tournent que pendant que la fenêtre est ouverte.
//!
//! Règle : on ne garde jamais `GUI` emprunté pendant une boîte de dialogue
//! (boucle modale), sinon une minuterie qui se déclenche pendant ce temps
//! trouverait l'état déjà emprunté.

use std::cell::RefCell;
use std::path::Path;
use std::ptr::null_mut;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{CloseRequestResponse, Color, ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;

use crate::config::{self, same_name, AutoRule, Store, DEFAULT_PROFILE};
use crate::dualsense::{Battery, Button, Power, BUTTON_COUNT};
use crate::engine::{self, BusStatus, Cmd, DsuStatus, EngineHandle, Event, PadStatus, Shared, SlotInfo, Snapshot};
use crate::hidhide::HideState;
use crate::profile::{
    default_action, Action, Binding, Curve, EffectKind, GyroActivation, GyroAxis, GyroMode, GyroTrigger, LightMode,
    LightPreset, Macro, MacroMode, MacroStep, MouseButton, MuteLed, OutputKind, PadButton, PlayerLeds, Profile,
    Special, StickOutput, StickSettings, TouchMode, TriggerSettings,
};
use crate::update::{self, Status as UpdateStatus};
use crate::{dualsense, keys, log, mapping, tray, util};

slint::include_modules!();

const TICK: Duration = Duration::from_millis(200);
const LIVE_PERIOD: Duration = Duration::from_millis(33);
const SAVE_DELAY: Duration = Duration::from_millis(700);
const PREFS_DELAY: Duration = Duration::from_millis(350);
const MESSAGE_TIME: Duration = Duration::from_secs(3);
const OUTPUTS: [OutputKind; 3] = [OutputKind::Xbox360, OutputKind::DualShock4, OutputKind::None];
/// Choix « Déconnecter une manette Bluetooth inactive », en minutes.
/// Noms courts des effets lumineux, dans l'ordre de `LightMode::ALL`.
const LIGHT_EFFECTS: [&str; 7] =
    ["Couleur fixe", "Selon la batterie", "Arc-en-ciel", "Respiration", "Dégradé", "Stroboscope", "Éteinte"];
const IDLE_CHOICES: [u32; 6] = [0, 5, 10, 15, 30, 60];
const PROFILE_FILTER: [(&str, &str); 2] = [("Profils DS4Rust (*.ini)", "*.ini"), ("Tous les fichiers (*.*)", "*.*")];

thread_local! {
    static GUI: RefCell<Option<Gui>> = const { RefCell::new(None) };
    static ENGINE: RefCell<Option<EngineHandle>> = const { RefCell::new(None) };
}

/// Exécute `f` sur l'état de l'interface (rien si l'état est indisponible).
fn with<R>(f: impl FnOnce(&mut Gui) -> R) -> Option<R> {
    GUI.with(|cell| match cell.try_borrow_mut() {
        Ok(mut guard) => guard.as_mut().map(f),
        Err(_) => {
            log_warn!("Interface occupée : action ignorée");
            None
        }
    })
}

/// Lance l'interface et la boucle d'évènements ; revient quand l'utilisateur quitte.
pub fn run(shared: Arc<Shared>, engine: EngineHandle, start_hidden: bool) {
    // Initialise Slint tout de suite : sans cela, les notifications du moteur
    // arrivées avant la première fenêtre seraient perdues.
    if let Err(e) = slint::BackendSelector::new().backend_name("winit".into()).renderer_name("software".into()).select()
    {
        log_error!("Initialisation de l'interface : {e}");
    }
    let tx = engine.sender();
    ENGINE.with(|e| *e.borrow_mut() = Some(engine));
    GUI.with(|g| *g.borrow_mut() = Some(Gui::new(shared.clone(), tx.clone())));

    // Le moteur prévient depuis ses fils : on regroupe les notifications.
    static PENDING: AtomicBool = AtomicBool::new(false);
    shared.set_notifier(|| {
        if !PENDING.swap(true, Ordering::AcqRel) {
            let posted = slint::invoke_from_event_loop(|| {
                PENDING.store(false, Ordering::Release);
                with(|g| g.engine_update());
            });
            if posted.is_err() {
                PENDING.store(false, Ordering::Release);
            }
        }
    });

    tray::create(
        tx,
        |action| {
            let _ = slint::invoke_from_event_loop(move || tray_action(action));
        },
        || {
            with(|g| g.flush_save());
            shutdown_engine();
        },
    );
    tray::set_hide_checked(config::settings().hide_controller);
    let update_tx = update::start(config::settings().auto_update, |status| {
        let _ = slint::invoke_from_event_loop(move || {
            with(|g| g.set_update(status));
        });
    });
    with(|g| g.update_tx = Some(update_tx));
    with(|g| g.engine_update());
    if !start_hidden {
        open_window();
    }

    if let Err(e) = slint::run_event_loop_until_quit() {
        log_error!("Boucle de l'interface : {e}");
    }

    with(|g| g.close_window());
    tray::remove();
    shutdown_engine();
    GUI.with(|g| g.borrow_mut().take());
}

/// Arrête le moteur (manettes virtuelles débranchées, HidHide restauré). Sans effet la deuxième fois.
fn shutdown_engine() {
    let engine = ENGINE.with(|e| e.try_borrow_mut().ok().and_then(|mut e| e.take()));
    if let Some(mut engine) = engine {
        engine.shutdown();
    }
}

fn tray_action(action: tray::Action) {
    match action {
        tray::Action::Open => open_window(),
        tray::Action::ToggleHide => {
            with(|g| g.toggle_hide());
        }
        tray::Action::Quit => quit(),
        tray::Action::ThemeChanged => {
            with(|g| g.apply_theme());
        }
    }
}

fn open_window() {
    if with(|g| g.open_window()) == Some(true) {
        // La fenêtre Windows n'existe qu'après un tour de boucle.
        Timer::single_shot(Duration::from_millis(40), || {
            with(|g| {
                if let Some(hwnd) = g.hwnd() {
                    unsafe { SetForegroundWindow(hwnd) };
                }
            });
        });
    }
}

fn quit() {
    log_info!("Fermeture de DS4Rust");
    with(|g| g.close_window());
    let _ = slint::quit_event_loop();
}

// ----- Boîtes de dialogue (hors emprunt de l'état) ------------------------------------

fn owner() -> HWND {
    with(|g| g.hwnd()).flatten().unwrap_or(null_mut())
}

fn import_profile() {
    let owner = owner();
    if let Some(path) = util::file_dialog(owner, "Importer un profil", &PROFILE_FILTER, None) {
        with(|g| g.import_from(&path));
    }
}

fn export_profile() {
    let owner = owner();
    let Some(name) = with(|g| {
        g.flush_save();
        g.edit_name.clone()
    }) else {
        return;
    };
    if let Some(path) =
        util::file_dialog(owner, "Exporter le profil", &PROFILE_FILTER[..1], Some(&format!("{name}.ini")))
    {
        with(|g| g.export_to(&name, &path));
    }
}

fn add_rule_file() {
    let owner = owner();
    let filter = [("Programmes (*.exe)", "*.exe"), ("Tous les fichiers (*.*)", "*.*")];
    if let Some(path) = util::file_dialog(owner, "Choisir un jeu ou un programme", &filter, None) {
        with(|g| g.add_rule(&path.to_string_lossy()));
    }
}

// ----- État de l'interface ------------------------------------------------------------

struct Models {
    slots: Rc<VecModel<SlotData>>,
    profiles: Rc<VecModel<SharedString>>,
    bindings: Rc<VecModel<BindingRow>>,
    rules: Rc<VecModel<RuleRow>>,
    log: Rc<VecModel<LogLine>>,
    pressed: Rc<VecModel<bool>>,
    presets: Rc<VecModel<PresetRow>>,
    macro_steps: Rc<VecModel<MacroRow>>,
}

struct Gui {
    shared: Arc<Shared>,
    tx: Sender<Cmd>,
    store: Store,
    m: Models,
    window: Option<MainWindow>,
    timer: Timer,
    live_timer: Timer,
    snapshot: Snapshot,
    profiles: Vec<String>,
    /// Profil ouvert dans l'éditeur, tel qu'appliqué aux manettes.
    edit_name: String,
    edit_profile: Profile,
    /// Dernières valeurs vues dans l'éditeur (pour détecter les changements).
    edit_data: ProfileData,
    edit_rows: Vec<BindingRow>,
    edit_macro: Vec<MacroRow>,
    save_at: Option<Instant>,
    prefs_at: Option<Instant>,
    message_until: Option<Instant>,
    log_version: u64,
    live_version: u64,
    live_slot: Option<usize>,
    ticks: u32,
    update_tx: Option<Sender<update::Cmd>>,
    update: UpdateStatus,
}

impl Gui {
    fn new(shared: Arc<Shared>, tx: Sender<Cmd>) -> Gui {
        let store = Store::open_default();
        let profiles = store.list();
        let edit_profile = store.load(DEFAULT_PROFILE);
        let gui = Gui {
            shared,
            tx,
            store,
            m: Models {
                slots: Rc::new(VecModel::default()),
                profiles: Rc::new(VecModel::default()),
                bindings: Rc::new(VecModel::default()),
                rules: Rc::new(VecModel::default()),
                log: Rc::new(VecModel::default()),
                pressed: Rc::new(VecModel::from(vec![false; BUTTON_COUNT])),
                presets: Rc::new(VecModel::default()),
                macro_steps: Rc::new(VecModel::default()),
            },
            window: None,
            timer: Timer::default(),
            live_timer: Timer::default(),
            snapshot: Snapshot::default(),
            profiles,
            edit_name: DEFAULT_PROFILE.to_string(),
            edit_data: to_data(&edit_profile),
            edit_rows: binding_rows(&edit_profile),
            edit_macro: macro_rows(&edit_profile.macro_seq),
            edit_profile,
            save_at: None,
            prefs_at: None,
            message_until: None,
            log_version: 0,
            live_version: 0,
            live_slot: None,
            ticks: 0,
            update_tx: None,
            update: UpdateStatus::Idle,
        };
        gui.m.profiles.set_vec(gui.profiles.iter().map(SharedString::from).collect::<Vec<_>>());
        gui
    }

    fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }

    fn hwnd(&self) -> Option<HWND> {
        let w = self.window.as_ref()?;
        let handle = w.window().window_handle();
        let handle = handle.window_handle().ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
            _ => None,
        }
    }

    // ----- Fenêtre ---------------------------------------------------------------------

    /// Crée (si besoin) et affiche la fenêtre. Renvoie `true` si elle est visible.
    fn open_window(&mut self) -> bool {
        if self.window.is_none() {
            match MainWindow::new() {
                Ok(w) => {
                    self.setup(&w);
                    self.window = Some(w);
                }
                Err(e) => {
                    log_error!("Impossible de créer la fenêtre : {e}");
                    return false;
                }
            }
        }
        let Some(w) = self.window.as_ref().map(|w| w.clone_strong()) else { return false };
        if let Err(e) = w.show() {
            log_error!("Impossible d'afficher la fenêtre : {e}");
            return false;
        }
        w.window().set_minimized(false);
        if !self.timer.running() {
            self.timer.start(TimerMode::Repeated, TICK, || {
                with(|g| g.tick());
            });
        }
        true
    }

    /// Ferme et détruit la fenêtre (la mémoire de l'interface est rendue).
    fn close_window(&mut self) {
        self.flush_save();
        if self.prefs_at.take().is_some() {
            self.apply_prefs();
        }
        self.timer.stop();
        self.live_timer.stop();
        if self.live_slot.take().is_some() {
            self.shared.watch(None);
        }
        if let Some(w) = self.window.take() {
            let _ = w.hide();
        }
    }

    fn setup(&mut self, w: &MainWindow) {
        w.set_dark_mode(dark_mode());
        w.window().on_close_requested(|| {
            let settings = config::settings();
            if settings.close_to_tray {
                if !settings.tray_hint_shown {
                    tray::balloon(
                        "DS4Rust continue en arrière-plan",
                        "Clique sur son icône pour rouvrir la fenêtre. Clic droit puis Quitter pour le fermer.",
                    );
                    config::update_settings(|s| s.tray_hint_shown = true);
                }
                Timer::single_shot(Duration::ZERO, || {
                    with(|g| g.close_window());
                });
            } else {
                Timer::single_shot(Duration::ZERO, quit);
            }
            CloseRequestResponse::HideWindow
        });

        let app = w.global::<App>();
        app.set_version(env!("CARGO_PKG_VERSION").into());
        app.set_slots(ModelRc::from(self.m.slots.clone()));
        app.set_profiles(ModelRc::from(self.m.profiles.clone()));
        app.set_page(0);
        app.set_live_slot(-1);
        app.on_navigate(|page| {
            with(|g| g.navigated(page));
        });
        app.on_set_slot_profile(|slot, index| {
            with(|g| g.set_slot_profile(slot, index));
        });
        app.on_test_rumble(|slot| {
            with(|g| g.send(Cmd::TestRumble(slot.max(0) as usize)));
        });
        app.on_recalibrate(|slot| {
            with(|g| g.send(Cmd::RecalibrateGyro(slot.max(0) as usize)));
        });
        app.on_disconnect(|slot| {
            with(|g| g.send(Cmd::Disconnect(slot.max(0) as usize)));
        });
        app.on_open_live(|slot| {
            with(|g| g.open_live(slot));
        });
        app.on_close_live(|| {
            with(|g| g.close_live());
        });
        app.on_edit_profile(|index| {
            with(|g| g.edit_profile_at(index));
        });
        app.on_open_url(|url| util::open(&url));

        let lists = w.global::<Lists>();
        lists.set_pad_buttons(strings(PadButton::ALL.iter().map(|p| p.label())));
        lists.set_keys(strings(keys::KEYS.iter().map(|k| k.label)));
        lists.set_mouse(strings(MouseButton::ALL.iter().map(|m| m.label())));
        lists.set_specials(strings(Special::ALL.iter().map(|s| s.label())));
        lists.set_gyro_triggers(strings(
            Button::ALL.iter().map(|b| b.label()).chain(std::iter::once("Doigt posé sur le pavé tactile")),
        ));

        w.global::<Live>().set_pressed(ModelRc::from(self.m.pressed.clone()));

        let ed = w.global::<Ed>();
        ed.set_bindings(ModelRc::from(self.m.bindings.clone()));
        ed.on_select(|index| {
            with(|g| g.select_profile(index));
        });
        ed.on_create(|| {
            with(|g| g.create_profile(false));
        });
        ed.on_duplicate(|| {
            with(|g| g.create_profile(true));
        });
        ed.on_rename(|name| {
            with(|g| g.rename_profile(&name));
        });
        ed.on_delete(|| {
            with(|g| g.delete_profile());
        });
        ed.on_import(import_profile);
        ed.on_export(export_profile);
        ed.on_reset(|| {
            with(|g| g.reset_profile());
        });
        ed.on_test_rumble(|| {
            with(|g| g.for_profile_slots(Cmd::TestRumble, "tester les vibrations"));
        });
        ed.set_presets(ModelRc::from(self.m.presets.clone()));
        ed.set_macro_steps(ModelRc::from(self.m.macro_steps.clone()));
        ed.on_add_macro_step(|| {
            with(|g| g.add_macro_step());
        });
        ed.on_remove_macro_step(|index| {
            with(|g| g.remove_macro_step(index));
        });
        ed.on_clear_macro(|| {
            with(|g| g.clear_macro());
        });
        w.global::<Live>().on_set_tester(|on| {
            with(|g| g.set_tester(on));
        });
        ed.on_apply_preset(|index| {
            with(|g| g.apply_preset(index));
        });
        ed.on_save_preset(|name| {
            with(|g| g.save_preset(&name));
        });
        ed.on_delete_preset(|index| {
            with(|g| g.delete_preset(index));
        });
        ed.on_recalibrate(|| {
            with(|g| g.for_profile_slots(Cmd::RecalibrateGyro, "recalibrer le gyroscope"));
        });

        let auto = w.global::<Auto>();
        auto.set_rules(ModelRc::from(self.m.rules.clone()));
        auto.on_toggled(|on| {
            with(|g| g.set_auto(on));
        });
        auto.on_add_file(add_rule_file);
        auto.on_add_text(|text| {
            with(|g| g.add_rule(&text));
        });
        auto.on_remove(|index| {
            with(|g| g.remove_rule(index));
        });
        auto.on_set_profile(|rule, index| {
            with(|g| g.set_rule_profile(rule, index));
        });

        let prefs = w.global::<Prefs>();
        prefs.on_changed(|| {
            with(|g| g.prefs_at = Some(Instant::now() + PREFS_DELAY));
        });
        prefs.on_open_profiles_folder(|| {
            if let Some(dir) = config::app_dir() {
                let _ = std::fs::create_dir_all(&dir);
                util::open(&dir.to_string_lossy());
            }
        });

        let updater = w.global::<Updater>();
        updater.on_check(|| {
            with(|g| g.send_update(update::Cmd::Check));
        });
        updater.on_restart(|| {
            log_info!("Redémarrage pour installer la mise à jour");
            update::request_restart();
            Timer::single_shot(Duration::ZERO, quit);
        });

        let journal = w.global::<Journal>();
        journal.set_lines(ModelRc::from(self.m.log.clone()));
        journal.on_open_file(|| {
            if let Some(path) = log::path() {
                util::open(&path.to_string_lossy());
            }
        });

        self.fill_window(w);
    }

    /// Remplit une fenêtre neuve avec l'état actuel.
    fn fill_window(&mut self, w: &MainWindow) {
        self.fill_prefs_of(w);
        self.fill_update_of(w);
        self.fill_rules();
        self.fill_presets();
        w.global::<Auto>().set_enabled(config::settings().auto_profiles);
        self.refresh_slots_into(w);
        self.log_version = 0;
        self.refresh_log();
        let ed = w.global::<Ed>();
        ed.set_selected(self.profile_index(&self.edit_name));
        ed.set_is_default(self.edit_name == DEFAULT_PROFILE);
        ed.set_p(self.edit_data.clone());
        ed.set_message("".into());
        set_curves(&ed, &self.edit_profile);
        self.m.bindings.set_vec(self.edit_rows.clone());
        self.m.macro_steps.set_vec(self.edit_macro.clone());
        self.update_macro_info();
        self.update_used_by_in(w);
    }

    fn tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        let now = Instant::now();
        let page = self.window.as_ref().map_or(-1, |w| w.global::<App>().get_page());
        let live = self.live_slot.is_some();
        if page == 1 && !live {
            self.poll_editor();
        }
        if self.save_at.is_some_and(|t| now >= t) {
            self.flush_save();
        }
        if self.prefs_at.is_some_and(|t| now >= t) {
            self.prefs_at = None;
            self.apply_prefs();
        }
        if self.message_until.is_some_and(|t| now >= t) {
            self.message_until = None;
            if let Some(w) = &self.window {
                w.global::<Ed>().set_message("".into());
            }
        }
        if page == 4 && !live {
            self.refresh_log();
        }
        if page == 0 && !live && self.ticks.is_multiple_of(5) {
            self.refresh_rates();
        }
    }

    fn navigated(&mut self, page: i32) {
        if page != 1 {
            self.flush_save();
        }
        if self.live_slot.is_some() {
            self.close_live();
        }
        match page {
            3 => {
                if let Some(w) = self.window.as_ref().map(|w| w.clone_strong()) {
                    self.fill_prefs_of(&w);
                }
            }
            4 => {
                self.log_version = 0;
                self.refresh_log();
            }
            _ => {}
        }
    }

    // ----- Moteur ----------------------------------------------------------------------

    fn engine_update(&mut self) {
        let snapshot = self.shared.snapshot();
        let events = self.shared.take_events();
        if config::settings().notifications {
            for e in &events {
                notify(e);
            }
        }
        if snapshot != self.snapshot {
            self.snapshot = snapshot;
            if let Some(w) = self.window.as_ref().map(|w| w.clone_strong()) {
                self.refresh_slots_into(&w);
            } else {
                self.refresh_slot_rows();
            }
        }
        self.update_tray();
    }

    fn update_tray(&self) {
        let mut tip = String::from("DS4Rust");
        let mut first: Option<&SlotInfo> = None;
        for (i, info) in self.snapshot.slots.iter().enumerate() {
            if let Some(info) = info {
                first.get_or_insert(info);
                tip.push_str(&format!("\nManette {} : {}", i + 1, battery_text(info.battery)));
                if matches!(info.battery, Some(Battery { power: Power::Charging, .. })) {
                    tip.push_str(" (en charge)");
                }
            }
        }
        if first.is_none() {
            tip.push_str(" : aucune manette");
        }
        tray::set_status(first.and_then(|s| s.battery), first.is_some(), &tip);
    }

    fn slot_rows(&self) -> Vec<SlotData> {
        let low = config::settings().low_battery;
        self.snapshot
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.as_ref().map(|info| self.slot_data(i, info, low)))
            .collect()
    }

    fn slot_data(&self, slot: usize, info: &SlotInfo, low: u8) -> SlotData {
        let (pad_text, pad_state) = pad_text(&info.pad);
        SlotData {
            slot: slot as i32,
            title: format!("Manette {}", slot + 1).into(),
            model: info.model.name().into(),
            bluetooth: info.link == dualsense::Link::Bluetooth,
            link: info.link.name().into(),
            battery: info.battery.map_or(-1, |b| b.percent as i32),
            battery_text: battery_text(info.battery).into(),
            charging: matches!(info.battery, Some(Battery { power: Power::Charging, .. })),
            battery_low: matches!(info.battery, Some(Battery { percent, power: Power::Discharging }) if percent <= low),
            profile_index: self.profile_index(&info.profile),
            auto_profile: info.auto_profile,
            pad_text: pad_text.into(),
            pad_state,
            light: Color::from_rgb_u8(info.color[0], info.color[1], info.color[2]),
            details: format!("Adresse {} · firmware {}", info.mac, info.firmware).into(),
            rate: self.shared.rate(slot) as i32,
        }
    }

    /// Met à jour le modèle des manettes sans le recréer (l'interface garde son état).
    fn refresh_slot_rows(&self) {
        let rows = self.slot_rows();
        let model = &self.m.slots;
        if model.row_count() == rows.len() {
            for (i, row) in rows.into_iter().enumerate() {
                if model.row_data(i).as_ref() != Some(&row) {
                    model.set_row_data(i, row);
                }
            }
        } else {
            model.set_vec(rows);
        }
    }

    fn refresh_slots_into(&mut self, w: &MainWindow) {
        self.refresh_slot_rows();
        let s = &self.snapshot;
        let app = w.global::<App>();
        app.set_bus_missing(matches!(s.bus, BusStatus::Missing | BusStatus::Error(_)));
        app.set_bus_error(match &s.bus {
            BusStatus::Error(e) => e.as_str().into(),
            _ => "".into(),
        });
        app.set_ds4windows(s.ds4windows);
        let (problem, text) = hide_problem(&s.hide, config::settings().hide_controller);
        app.set_hide_problem(problem);
        app.set_hide_text(text.into());
        w.global::<Prefs>().set_dsu_text(dsu_text(&s.dsu).into());
        if let Some(slot) = self.live_slot {
            if s.slots.get(slot).is_none_or(|x| x.is_none()) {
                self.close_live();
            }
        }
        self.update_used_by_in(w);
    }

    fn refresh_rates(&mut self) {
        let model = &self.m.slots;
        for i in 0..model.row_count() {
            if let Some(mut row) = model.row_data(i) {
                let rate = self.shared.rate(row.slot.max(0) as usize) as i32;
                if row.rate != rate {
                    row.rate = rate;
                    model.set_row_data(i, row);
                }
            }
        }
    }

    fn set_slot_profile(&mut self, slot: i32, index: i32) {
        if let Some(name) = self.profiles.get(index.max(0) as usize).cloned() {
            self.send(Cmd::SetSlotProfile { slot: slot.max(0) as usize, name });
        }
    }

    fn toggle_hide(&mut self) {
        let on = !config::settings().hide_controller;
        config::update_settings(|s| s.hide_controller = on);
        log_info!("Cacher la vraie manette : {}", if on { "oui" } else { "non" });
        self.send(Cmd::SetHide(on));
        tray::set_hide_checked(on);
        if let Some(w) = &self.window {
            w.global::<Prefs>().set_hide_controller(on);
        }
    }

    // ----- Entrées en direct -----------------------------------------------------------

    fn open_live(&mut self, slot: i32) {
        let slot = slot.max(0) as usize;
        let Some(Some(info)) = self.snapshot.slots.get(slot) else { return };
        let edge = info.model == dualsense::Model::DualSenseEdge;
        self.live_slot = Some(slot);
        self.live_version = 0;
        self.shared.watch(Some(slot));
        self.m.pressed.set_vec(vec![false; BUTTON_COUNT]);
        if let Some(w) = &self.window {
            let live = w.global::<Live>();
            live.set_title(format!("Manette {} · entrées en direct", slot + 1).into());
            live.set_edge(edge);
            live.set_d(LiveData::default());
            live.set_tester(false);
            w.global::<App>().set_live_slot(slot as i32);
        }
        self.live_timer.start(TimerMode::Repeated, LIVE_PERIOD, || {
            with(|g| g.poll_live());
        });
    }

    fn set_tester(&mut self, on: bool) {
        if self.live_slot.is_none() {
            return;
        }
        self.shared.set_tester(on);
        if let Some(w) = &self.window {
            w.global::<Live>().set_tester(on);
        }
    }

    fn close_live(&mut self) {
        self.live_timer.stop();
        if self.live_slot.take().is_some() {
            self.shared.watch(None);
        }
        if let Some(w) = &self.window {
            w.global::<App>().set_live_slot(-1);
        }
    }

    fn poll_live(&mut self) {
        let Some(slot) = self.live_slot else { return };
        let version = self.shared.live_version();
        if version == self.live_version {
            return;
        }
        self.live_version = version;
        let (Some(live), Some(w)) = (self.shared.live(), self.window.as_ref()) else { return };
        w.global::<Live>().set_d(live_data(&live, self.shared.rate(slot)));
        for (i, b) in Button::ALL.iter().enumerate() {
            let on = live.input.pressed(*b);
            if self.m.pressed.row_data(i) != Some(on) {
                self.m.pressed.set_row_data(i, on);
            }
        }
    }

    // ----- Profils ---------------------------------------------------------------------

    fn profile_index(&self, name: &str) -> i32 {
        self.profiles.iter().position(|p| same_name(p, name)).map_or(0, |i| i as i32)
    }

    fn reload_profiles(&mut self) {
        self.profiles = self.store.list();
        self.m.profiles.set_vec(self.profiles.iter().map(SharedString::from).collect::<Vec<_>>());
        self.refresh_slot_rows();
        self.fill_rules();
    }

    fn load_editor(&mut self, name: &str) {
        let profile = self.store.load(name);
        self.edit_name = self.profiles.iter().find(|p| same_name(p, name)).cloned().unwrap_or_else(|| name.to_string());
        self.edit_data = to_data(&profile);
        self.edit_rows = binding_rows(&profile);
        self.edit_macro = macro_rows(&profile.macro_seq);
        self.edit_profile = profile;
        self.save_at = None;
        self.m.bindings.set_vec(self.edit_rows.clone());
        self.m.macro_steps.set_vec(self.edit_macro.clone());
        self.update_macro_info();
        if let Some(w) = self.window.as_ref().map(|w| w.clone_strong()) {
            let ed = w.global::<Ed>();
            ed.set_selected(self.profile_index(&self.edit_name));
            ed.set_is_default(self.edit_name == DEFAULT_PROFILE);
            ed.set_p(self.edit_data.clone());
            set_curves(&ed, &self.edit_profile);
            self.update_used_by_in(&w);
        }
    }

    fn select_profile(&mut self, index: i32) {
        self.flush_save();
        if let Some(name) = self.profiles.get(index.max(0) as usize).cloned() {
            self.load_editor(&name);
        }
    }

    fn edit_profile_at(&mut self, index: i32) {
        self.select_profile(index);
        if let Some(w) = &self.window {
            w.global::<App>().set_page(1);
        }
        self.navigated(1);
    }

    /// Lit l'éditeur : applique tout de suite les changements aux manettes,
    /// et les enregistre un peu plus tard.
    fn poll_editor(&mut self) {
        let Some(w) = self.window.as_ref().map(|w| w.clone_strong()) else { return };
        let ed = w.global::<Ed>();
        let data = ed.get_p();
        let rows: Vec<BindingRow> = self.m.bindings.iter().collect();
        let macro_now: Vec<MacroRow> = self.m.macro_steps.iter().collect();
        if data == self.edit_data && rows == self.edit_rows && macro_now == self.edit_macro {
            return;
        }
        let mut macro_fixed = macro_now.clone();
        for (i, row) in macro_fixed.iter_mut().enumerate() {
            if self.edit_macro.get(i).is_some_and(|old| old.kind != row.kind) {
                row.value = 0;
            }
            let count = choice_count(row.kind + 2) as i32;
            if row.value < 0 || row.value >= count {
                row.value = 0;
            }
            row.kind = row.kind.clamp(0, 2);
            row.hold = row.hold.clamp(10, MacroStep::MAX_MS as i32);
            row.gap = row.gap.clamp(0, MacroStep::MAX_MS as i32);
            if i == 0 {
                row.together = false;
            }
        }
        for (i, (before, after)) in macro_now.iter().zip(&macro_fixed).enumerate() {
            if before != after {
                self.m.macro_steps.set_row_data(i, after.clone());
            }
        }
        let output = OUTPUTS.get(data.output.max(0) as usize).copied().unwrap_or_default();
        let mut fixed = rows.clone();
        for (i, row) in fixed.iter_mut().enumerate() {
            let Some(button) = Button::from_index(i) else { continue };
            let default = default_action(button, output);
            if self.edit_rows.get(i).is_some_and(|old| old.kind != row.kind) {
                // Nouveau type d'action : on part de la correspondance standard si possible.
                row.value = match (row.kind, default) {
                    (2, Action::Pad(p)) => position(&PadButton::ALL, p),
                    _ => 0,
                };
            }
            if row.value < 0 || row.value as usize >= choice_count(row.kind) {
                row.value = 0;
            }
            if row.kind == 1 {
                row.turbo = false;
            }
            let text = action_text(default);
            if row.default_text != text {
                row.default_text = text.into();
            }
        }
        for (i, (before, after)) in rows.iter().zip(&fixed).enumerate() {
            if before != after {
                self.m.bindings.set_row_data(i, after.clone());
            }
        }
        let mut profile = from_data(&data, &fixed, &self.edit_profile);
        profile.macro_seq.steps = macro_fixed.iter().map(macro_step).collect();
        self.edit_data = data;
        self.edit_rows = fixed;
        self.edit_macro = macro_fixed;
        if profile != self.edit_profile {
            set_curves(&ed, &profile);
            self.edit_profile = profile.clone();
            self.send(Cmd::ProfileEdited { name: self.edit_name.clone(), profile: Box::new(profile) });
            self.save_at = Some(Instant::now() + SAVE_DELAY);
            self.update_macro_info();
        }
    }

    fn flush_save(&mut self) {
        if self.save_at.take().is_none() {
            return;
        }
        match self.store.save(&self.edit_name, &self.edit_profile) {
            Ok(()) => self.flash("Enregistré"),
            Err(e) => {
                log_error!("Impossible d'enregistrer le profil « {} » : {e}", self.edit_name);
                self.flash(&format!("Impossible d'enregistrer : {e}"));
            }
        }
    }

    // ----- Macro -----------------------------------------------------------------------

    fn add_macro_step(&mut self) {
        if self.m.macro_steps.row_count() >= Macro::MAX_STEPS {
            return;
        }
        // Une nouvelle étape reprend l'entrée de la précédente, c'est souvent la même.
        let row = self.m.macro_steps.iter().last().map_or(
            MacroRow { kind: 0, value: 0, hold: 80, gap: 60, together: false },
            |last| MacroRow { together: false, ..last },
        );
        self.m.macro_steps.push(row);
        self.poll_editor();
    }

    fn remove_macro_step(&mut self, index: i32) {
        if index >= 0 && (index as usize) < self.m.macro_steps.row_count() {
            self.m.macro_steps.remove(index as usize);
            self.poll_editor();
        }
    }

    fn clear_macro(&mut self) {
        self.m.macro_steps.set_vec(Vec::new());
        self.poll_editor();
    }

    fn update_macro_info(&self) {
        let Some(w) = &self.window else { return };
        let m = &self.edit_profile.macro_seq;
        let text = match m.steps.len() {
            0 => String::new(),
            n => {
                let (_, total) = m.timeline();
                format!("{n} étape{} · {} ms par passage", if n > 1 { "s" } else { "" }, total)
            }
        };
        w.global::<Ed>().set_macro_info(text.into());
    }

    fn flash(&mut self, text: &str) {
        if let Some(w) = &self.window {
            w.global::<Ed>().set_message(text.into());
            self.message_until = Some(Instant::now() + MESSAGE_TIME);
        }
    }

    fn create_profile(&mut self, copy: bool) {
        self.flush_save();
        let (wanted, from) = if copy {
            (format!("{} (copie)", self.edit_name), self.edit_profile.clone())
        } else {
            ("Nouveau profil".to_string(), Profile::default())
        };
        match self.store.create(&wanted, &from) {
            Ok(name) => {
                log_info!("Profil « {name} » créé");
                self.reload_profiles();
                self.load_editor(&name);
            }
            Err(e) => self.flash(&e),
        }
    }

    fn rename_profile(&mut self, wanted: &str) {
        self.flush_save();
        let old = self.edit_name.clone();
        match self.store.rename(&old, wanted) {
            Ok(new) => {
                if new != old {
                    log_info!("Profil « {old} » renommé en « {new} »");
                    config::update_settings(|s| s.rename_profile(&old, &new));
                    self.send(Cmd::ProfileRenamed { old, new: new.clone() });
                }
                self.reload_profiles();
                self.load_editor(&new);
                self.flash("Profil renommé");
            }
            Err(e) => {
                self.reload_profiles();
                if let Some(w) = &self.window {
                    w.global::<Ed>().set_selected(self.profile_index(&self.edit_name));
                }
                self.flash(&e);
            }
        }
    }

    fn delete_profile(&mut self) {
        self.save_at = None;
        let name = self.edit_name.clone();
        match self.store.delete(&name) {
            Ok(()) => {
                log_info!("Profil « {name} » supprimé");
                config::update_settings(|s| s.forget_profile(&name));
                self.send(Cmd::ProfileDeleted { name });
                self.reload_profiles();
                self.load_editor(DEFAULT_PROFILE);
                self.flash("Profil supprimé");
            }
            Err(e) => self.flash(&e),
        }
    }

    // ----- Ambiances lumineuses ---------------------------------------------------------

    /// Ambiances fournies puis celles de l'utilisateur.
    fn all_presets(&self) -> Vec<LightPreset> {
        let mut all = LightPreset::builtin();
        all.extend(config::settings().light_presets);
        all
    }

    fn fill_presets(&self) {
        let builtin = LightPreset::builtin().len();
        let rows: Vec<PresetRow> = self
            .all_presets()
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let rgb = |c: [u8; 3]| Color::from_rgb_u8(c[0], c[1], c[2]);
                let two = matches!(p.mode, LightMode::Gradient | LightMode::Strobe);
                let (a, b) = match p.mode {
                    LightMode::Rainbow => (Color::from_rgb_u8(255, 0, 0), Color::from_rgb_u8(0, 0, 255)),
                    LightMode::Off => (Color::from_rgb_u8(20, 20, 20), Color::from_rgb_u8(20, 20, 20)),
                    _ => (rgb(p.color), if two { rgb(p.color2) } else { rgb(p.color) }),
                };
                PresetRow {
                    name: p.name.as_str().into(),
                    a,
                    b,
                    effect: LIGHT_EFFECTS[position(&LightMode::ALL, p.mode) as usize].into(),
                    custom: i >= builtin,
                }
            })
            .collect();
        self.m.presets.set_vec(rows);
    }

    /// Remplace le profil ouvert (déjà lu par `poll_editor`) et l'applique aux manettes.
    fn replace_edited(&mut self, profile: Profile) {
        self.edit_data = to_data(&profile);
        self.edit_profile = profile.clone();
        if let Some(w) = &self.window {
            w.global::<Ed>().set_p(self.edit_data.clone());
        }
        self.send(Cmd::ProfileEdited { name: self.edit_name.clone(), profile: Box::new(profile) });
        self.save_at = Some(Instant::now() + SAVE_DELAY);
    }

    fn apply_preset(&mut self, index: i32) {
        self.poll_editor();
        let Some(preset) = self.all_presets().get(index.max(0) as usize).cloned() else { return };
        let mut profile = self.edit_profile.clone();
        preset.apply(&mut profile.light);
        log_info!("Ambiance « {} » appliquée au profil « {} »", preset.name, self.edit_name);
        self.replace_edited(profile);
    }

    fn save_preset(&mut self, name: &str) {
        let name: String = name.trim().replace('|', " ").chars().take(40).collect();
        if name.is_empty() {
            return;
        }
        self.poll_editor();
        let preset = LightPreset::from_light(&name, &self.edit_profile.light);
        config::update_settings(|s| match s.light_presets.iter_mut().find(|p| same_name(&p.name, &name)) {
            Some(existing) => *existing = preset,
            None => s.light_presets.push(preset),
        });
        self.fill_presets();
        self.flash(&format!("Ambiance « {name} » enregistrée"));
    }

    fn delete_preset(&mut self, index: i32) {
        let Some(custom) = (index.max(0) as usize).checked_sub(LightPreset::builtin().len()) else { return };
        config::update_settings(|s| {
            if custom < s.light_presets.len() {
                s.light_presets.remove(custom);
            }
        });
        self.fill_presets();
    }

    fn reset_profile(&mut self) {
        let profile = Profile::default();
        self.edit_data = to_data(&profile);
        self.edit_rows = binding_rows(&profile);
        self.edit_macro = macro_rows(&profile.macro_seq);
        self.edit_profile = profile.clone();
        self.m.bindings.set_vec(self.edit_rows.clone());
        self.m.macro_steps.set_vec(self.edit_macro.clone());
        self.update_macro_info();
        if let Some(w) = &self.window {
            let ed = w.global::<Ed>();
            ed.set_p(self.edit_data.clone());
            set_curves(&ed, &profile);
        }
        self.send(Cmd::ProfileEdited { name: self.edit_name.clone(), profile: Box::new(profile) });
        self.save_at = Some(Instant::now());
        self.flush_save();
    }

    fn import_from(&mut self, path: &Path) {
        self.flush_save();
        match self.store.import(path) {
            Ok(name) => {
                log_info!("Profil « {name} » importé depuis {}", path.display());
                self.reload_profiles();
                self.load_editor(&name);
                self.flash("Profil importé");
            }
            Err(e) => self.flash(&e),
        }
    }

    fn export_to(&mut self, name: &str, path: &Path) {
        match self.store.export(name, path) {
            Ok(()) => self.flash("Profil exporté"),
            Err(e) => self.flash(&e),
        }
    }

    /// Envoie une commande à chaque manette qui utilise le profil ouvert.
    fn for_profile_slots(&mut self, cmd: fn(usize) -> Cmd, what: &str) {
        let slots: Vec<usize> = self
            .snapshot
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.as_ref().is_some_and(|s| same_name(&s.profile, &self.edit_name)))
            .map(|(i, _)| i)
            .collect();
        if slots.is_empty() {
            self.flash(&format!("Aucune manette n'utilise ce profil : impossible de {what}."));
        }
        for slot in slots {
            self.send(cmd(slot));
        }
    }

    fn update_used_by_in(&self, w: &MainWindow) {
        let users: Vec<String> = self
            .snapshot
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let s = s.as_ref().filter(|s| same_name(&s.profile, &self.edit_name))?;
                Some(if s.auto_profile {
                    format!("manette {} (automatique)", i + 1)
                } else {
                    format!("manette {}", i + 1)
                })
            })
            .collect();
        let text = if users.is_empty() {
            "Aucune manette connectée n'utilise ce profil pour l'instant.".to_string()
        } else {
            format!("Utilisé par : {}", users.join(", "))
        };
        w.global::<Ed>().set_used_by(text.into());
    }

    // ----- Profils automatiques --------------------------------------------------------

    fn fill_rules(&self) {
        let rules = config::settings().auto_rules;
        let rows: Vec<RuleRow> = rules
            .iter()
            .map(|r| RuleRow { program: r.program.as_str().into(), profile_index: self.profile_index(&r.profile) })
            .collect();
        self.m.rules.set_vec(rows);
    }

    fn settings_changed(&self, changed: bool) {
        if changed {
            self.send(Cmd::SettingsChanged);
        }
    }

    fn set_auto(&mut self, on: bool) {
        let changed = config::update_settings(|s| s.auto_profiles = on);
        self.settings_changed(changed);
    }

    fn add_rule(&mut self, program: &str) {
        let program = program.trim().trim_matches('"').trim().to_string();
        if program.is_empty() {
            return;
        }
        // Par défaut, le premier profil personnalisé (sinon le profil par défaut).
        let profile = self.profiles.get(1).cloned().unwrap_or_else(|| DEFAULT_PROFILE.to_string());
        let changed = config::update_settings(|s| {
            if !s.auto_rules.iter().any(|r| same_name(&r.program, &program)) {
                s.auto_rules.push(AutoRule { program: program.clone(), profile });
            }
        });
        if changed {
            log_info!("Profil automatique ajouté pour {program}");
        }
        self.fill_rules();
        self.settings_changed(changed);
    }

    fn remove_rule(&mut self, index: i32) {
        let changed = config::update_settings(|s| {
            if index >= 0 && (index as usize) < s.auto_rules.len() {
                s.auto_rules.remove(index as usize);
            }
        });
        self.fill_rules();
        self.settings_changed(changed);
    }

    fn set_rule_profile(&mut self, rule: i32, index: i32) {
        let Some(name) = self.profiles.get(index.max(0) as usize).cloned() else { return };
        let changed = config::update_settings(|s| {
            if let Some(r) = s.auto_rules.get_mut(rule.max(0) as usize) {
                r.profile = name;
            }
        });
        self.settings_changed(changed);
    }

    // ----- Réglages --------------------------------------------------------------------

    fn fill_prefs_of(&self, w: &MainWindow) {
        let s = config::settings();
        let p = w.global::<Prefs>();
        p.set_autostart(util::autostart_enabled());
        p.set_start_minimized(s.start_minimized);
        p.set_close_to_tray(s.close_to_tray);
        p.set_notifications(s.notifications);
        p.set_low_battery(s.low_battery as f32);
        p.set_hide_controller(s.hide_controller);
        p.set_idle_index(IDLE_CHOICES.iter().position(|&m| m == s.bt_idle_minutes).unwrap_or(0) as i32);
        p.set_dsu(s.dsu_enabled);
        p.set_dsu_port(s.dsu_port as i32);
        p.set_dsu_text(dsu_text(&self.snapshot.dsu).into());
        p.set_theme(position(&config::Theme::ALL, s.theme));
        p.set_auto_update(s.auto_update);
    }

    fn apply_prefs(&mut self) {
        let Some(w) = self.window.as_ref().map(|w| w.clone_strong()) else { return };
        let p = w.global::<Prefs>();
        let autostart = p.get_autostart();
        if autostart != util::autostart_enabled() {
            match util::set_autostart(autostart) {
                Ok(()) => log_info!("Démarrage avec Windows : {}", if autostart { "oui" } else { "non" }),
                Err(e) => {
                    log_error!("Impossible de changer le démarrage avec Windows : {e}");
                    p.set_autostart(!autostart);
                }
            }
        }
        let before = config::settings();
        let hide = p.get_hide_controller();
        let theme = config::Theme::ALL[index(p.get_theme(), config::Theme::ALL.len())];
        let changed = config::update_settings(|s| {
            s.start_minimized = p.get_start_minimized();
            s.close_to_tray = p.get_close_to_tray();
            s.notifications = p.get_notifications();
            s.low_battery = (p.get_low_battery().round() as i32).clamp(5, 50) as u8;
            s.hide_controller = hide;
            s.bt_idle_minutes = IDLE_CHOICES[index(p.get_idle_index(), IDLE_CHOICES.len())];
            s.dsu_enabled = p.get_dsu();
            s.dsu_port = p.get_dsu_port().clamp(1024, 65535) as u16;
            s.theme = theme;
            s.auto_update = p.get_auto_update();
        });
        if p.get_auto_update() != before.auto_update {
            self.send_update(update::Cmd::SetAuto(p.get_auto_update()));
        }
        if hide != before.hide_controller {
            self.send(Cmd::SetHide(hide));
            tray::set_hide_checked(hide);
        }
        if theme != before.theme {
            self.apply_theme();
        }
        self.settings_changed(changed);
        if changed {
            // Seuil de batterie : les indications « faible » changent.
            self.refresh_slots_into(&w);
        }
    }

    // ----- Mises à jour -----------------------------------------------------------------

    fn send_update(&self, cmd: update::Cmd) {
        if let Some(tx) = &self.update_tx {
            let _ = tx.send(cmd);
        }
    }

    fn set_update(&mut self, status: UpdateStatus) {
        if let UpdateStatus::Ready(v) = &status {
            if !matches!(self.update, UpdateStatus::Ready(_)) && config::settings().notifications {
                tray::balloon(
                    &format!("DS4Rust {v} est prêt"),
                    "La mise à jour s'installe quand tu quittes DS4Rust, ou tout de suite avec « Redémarrer maintenant ».",
                );
            }
        }
        self.update = status;
        if let Some(w) = self.window.as_ref().map(|w| w.clone_strong()) {
            self.fill_update_of(&w);
        }
    }

    fn fill_update_of(&self, w: &MainWindow) {
        let (state, version, text) = match &self.update {
            UpdateStatus::Idle => (0, "", "Pas encore vérifié.".to_string()),
            UpdateStatus::Checking => (1, "", "Recherche d'une nouvelle version…".to_string()),
            UpdateStatus::UpToDate => (2, "", "Tu as la dernière version.".to_string()),
            UpdateStatus::Downloading(v) => (3, v.as_str(), format!("Téléchargement de la version {v}…")),
            UpdateStatus::Ready(v) => {
                (4, v.as_str(), format!("La version {v} est prête : elle s'installe quand tu quittes DS4Rust."))
            }
            UpdateStatus::Failed(e) => (5, "", format!("Vérification impossible : {e}")),
        };
        let u = w.global::<Updater>();
        u.set_state(state);
        u.set_version(version.into());
        u.set_text(text.into());
    }

    fn apply_theme(&mut self) {
        if let Some(w) = &self.window {
            w.set_dark_mode(dark_mode());
        }
    }

    // ----- Journal ---------------------------------------------------------------------

    fn refresh_log(&mut self) {
        let version = log::version();
        if version == self.log_version {
            return;
        }
        self.log_version = version;
        let lines: Vec<LogLine> = log::recent().iter().rev().map(|l| log_line(l)).collect();
        self.m.log.set_vec(lines);
    }
}

// ----- Conversions ----------------------------------------------------------------------

fn strings<'a>(items: impl Iterator<Item = &'a str>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(items.map(SharedString::from).collect::<Vec<_>>()))
}

fn position<T: PartialEq>(all: &[T], value: T) -> i32 {
    all.iter().position(|x| *x == value).unwrap_or(0) as i32
}

/// Indice valide dans une liste de `len` éléments.
fn index(i: i32, len: usize) -> usize {
    (i.max(0) as usize).min(len.saturating_sub(1))
}

fn dark_mode() -> bool {
    match config::settings().theme {
        config::Theme::System => !util::apps_use_light_theme(),
        config::Theme::Dark => true,
        config::Theme::Light => false,
    }
}

fn notify(e: &Event) {
    match e {
        Event::Connected { slot, model, link } => {
            tray::balloon(&format!("Manette {} connectée", slot + 1), &format!("{} en {}", model.name(), link.name()))
        }
        Event::Disconnected { slot } => tray::balloon(&format!("Manette {} déconnectée", slot + 1), "À bientôt !"),
        Event::LowBattery { slot, percent } => {
            tray::balloon("Batterie faible", &format!("Manette {} : {percent} %. Pense à la recharger.", slot + 1))
        }
        Event::ProfileSwitched { slot, profile } => {
            tray::balloon(&format!("Profil « {profile} »"), &format!("Manette {}", slot + 1))
        }
    }
}

fn battery_text(b: Option<Battery>) -> String {
    match b {
        None => "—".into(),
        Some(Battery { power: Power::Full, .. }) => "100 %".into(),
        Some(Battery { power: Power::Error, .. }) => "Erreur".into(),
        Some(Battery { percent, .. }) => format!("{percent} %"),
    }
}

fn pad_text(p: &PadStatus) -> (String, i32) {
    match p {
        PadStatus::Waiting => ("Préparation de la manette virtuelle…".into(), 0),
        PadStatus::Off => ("Pas de manette virtuelle : clavier et souris seulement".into(), 2),
        PadStatus::Active { kind, player } => {
            let text = match player {
                Some(n) => format!("Manette {} virtuelle · joueur {n}", kind.name()),
                None => format!("Manette {} virtuelle", kind.name()),
            };
            (text, 1)
        }
        PadStatus::BusMissing => ("ViGEmBus manquant : les jeux ne voient pas de manette".into(), 3),
        PadStatus::Error(e) => (format!("Manette virtuelle : {e}"), 3),
    }
}

fn hide_problem(h: &HideState, wanted: bool) -> (i32, String) {
    if !wanted {
        return (0, String::new());
    }
    match h {
        HideState::NotInstalled => (1, String::new()),
        HideState::Busy => (
            2,
            "HidHide est utilisé par un autre programme (HidHide Configuration Client ?) : la vraie manette reste visible pour l'instant."
                .into(),
        ),
        HideState::Error(e) => (3, format!("HidHide : {e}")),
        _ => (0, String::new()),
    }
}

fn dsu_text(d: &DsuStatus) -> String {
    match d {
        DsuStatus::Off => "Serveur arrêté.".into(),
        DsuStatus::Listening(port) => format!("À l'écoute sur 127.0.0.1:{port}"),
        DsuStatus::Error(e) => format!("Erreur : {e}"),
    }
}

fn log_line(line: &str) -> LogLine {
    // « 2026-12-17 18:42:10.123 [INFO] texte »
    let (head, rest) = line.split_once(" [").unwrap_or(("", line));
    let (level, text) = rest.split_once("] ").unwrap_or(("INFO", rest));
    let time = head.split(' ').nth(1).unwrap_or(head);
    let time = time.split('.').next().unwrap_or(time);
    LogLine {
        time: time.into(),
        level: match level {
            "WARN" => 1,
            "ERREUR" => 2,
            _ => 0,
        },
        text: text.into(),
    }
}

fn live_data(live: &engine::Live, rate: u32) -> LiveData {
    let i = &live.input;
    let axis = |v: u8| ((v as f32 - 128.0) / 127.0).clamp(-1.0, 1.0);
    let touch = |n: usize| {
        let t = &i.touch[n];
        (t.active, t.x as f32 / 1919.0, t.y as f32 / 1079.0)
    };
    let (t1, t1x, t1y) = touch(0);
    let (t2, t2x, t2y) = touch(1);
    LiveData {
        lx: axis(i.lx),
        ly: -axis(i.ly),
        rx: axis(i.rx),
        ry: -axis(i.ry),
        out_lx: live.pad.lx,
        out_ly: live.pad.ly,
        out_rx: live.pad.rx,
        out_ry: live.pad.ry,
        l2: i.l2 as f32 / 255.0,
        r2: i.r2 as f32 / 255.0,
        out_l2: live.pad.lt,
        out_r2: live.pad.rt,
        t1,
        t1x,
        t1y,
        t2,
        t2x,
        t2y,
        gyro_x: live.gyro[0],
        gyro_y: live.gyro[1],
        gyro_z: live.gyro[2],
        accel_x: live.accel[0],
        accel_y: live.accel[1],
        accel_z: live.accel[2],
        gyro_active: live.gyro_active,
        has_motion: i.motion.is_some(),
        rate: rate as i32,
    }
}

fn key_index(vk: u16) -> i32 {
    keys::KEYS.iter().position(|k| k.vk == vk).unwrap_or(0) as i32
}

fn key_vk(i: i32) -> u16 {
    keys::KEYS[index(i, keys::KEYS.len())].vk
}

fn key_label(vk: u16) -> String {
    keys::label(vk)
}

/// Nombre de choix pour un type d'action (voir `Lists.action-kinds`).
fn choice_count(kind: i32) -> usize {
    match kind {
        2 => PadButton::ALL.len(),
        3 => keys::KEYS.len(),
        4 => MouseButton::ALL.len(),
        5 => Special::ALL.len(),
        _ => 1,
    }
}

fn action_text(a: Action) -> String {
    match a {
        Action::Default => String::new(),
        Action::Disabled => "Ne fait rien".into(),
        Action::Pad(p) => p.label().into(),
        Action::Key(vk) => format!("Touche {}", key_label(vk)),
        Action::Mouse(m) => m.label().into(),
        Action::Special(s) => s.label().into(),
        Action::Macro => "Joue la macro du profil (onglet Macro)".into(),
    }
}

fn binding_rows(p: &Profile) -> Vec<BindingRow> {
    Button::ALL
        .iter()
        .map(|&b| {
            let binding = p.binding(b);
            let (kind, value) = match binding.action {
                Action::Default => (0, 0),
                Action::Disabled => (1, 0),
                Action::Pad(x) => (2, position(&PadButton::ALL, x)),
                Action::Key(vk) => (3, key_index(vk)),
                Action::Mouse(m) => (4, position(&MouseButton::ALL, m)),
                Action::Special(s) => (5, position(&Special::ALL, s)),
                Action::Macro => (6, 0),
            };
            BindingRow {
                button: b.label().into(),
                kind,
                value,
                turbo: binding.turbo,
                default_text: action_text(default_action(b, p.output)).into(),
            }
        })
        .collect()
}

fn stick_data(s: &StickSettings) -> StickData {
    StickData {
        output: position(&StickOutput::ALL, s.output),
        deadzone: s.deadzone * 100.0,
        anti_deadzone: s.anti_deadzone * 100.0,
        max_zone: s.max_zone * 100.0,
        sensitivity: s.sensitivity * 100.0,
        curve: position(&Curve::ALL, s.curve),
        invert_x: s.invert_x,
        invert_y: s.invert_y,
        mouse_speed: s.mouse_speed,
        key_up: key_index(s.keys[0]),
        key_down: key_index(s.keys[1]),
        key_left: key_index(s.keys[2]),
        key_right: key_index(s.keys[3]),
    }
}

fn trigger_data(t: &TriggerSettings) -> TriggerData {
    TriggerData {
        deadzone: t.deadzone * 100.0,
        anti_deadzone: t.anti_deadzone * 100.0,
        max_zone: t.max_zone * 100.0,
        sensitivity: t.sensitivity * 100.0,
        curve: position(&Curve::ALL, t.curve),
        effect: position(&EffectKind::ALL, t.effect.kind),
        start: t.effect.start as f32,
        end: t.effect.end as f32,
        strength: t.effect.strength as f32,
        frequency: t.effect.frequency as f32,
    }
}

fn to_data(p: &Profile) -> ProfileData {
    let l = &p.light;
    let t = &p.touch;
    let g = &p.gyro;
    ProfileData {
        output: position(&OUTPUTS, p.output),
        ls: stick_data(&p.left_stick),
        rs: stick_data(&p.right_stick),
        l2: trigger_data(&p.l2),
        r2: trigger_data(&p.r2),
        light_mode: position(&LightMode::ALL, l.mode),
        red: l.color[0] as f32,
        green: l.color[1] as f32,
        blue: l.color[2] as f32,
        low_red: l.low_color[0] as f32,
        low_green: l.low_color[1] as f32,
        low_blue: l.low_color[2] as f32,
        red2: l.color2[0] as f32,
        green2: l.color2[1] as f32,
        blue2: l.color2[2] as f32,
        brightness: l.brightness as f32,
        rainbow_seconds: l.rainbow_seconds,
        flash_low: l.flash_low_battery,
        game_color: l.game_color,
        player_leds: position(&PlayerLeds::ALL, l.player_leds),
        mute_led: position(&MuteLed::ALL, l.mute_led),
        rumble: p.rumble.enabled,
        rumble_strength: p.rumble.strength as f32,
        touch_mode: (t.mode == TouchMode::Mouse) as i32,
        touch_sens: t.sensitivity * 100.0,
        tap_click: t.tap_click,
        two_finger_scroll: t.two_finger_scroll,
        scroll_speed: t.scroll_speed * 100.0,
        invert_scroll: t.invert_scroll,
        gyro_mode: position(&GyroMode::ALL, g.mode),
        gyro_activation: position(&GyroActivation::ALL, g.activation),
        gyro_trigger: match g.trigger {
            GyroTrigger::Button(b) => b.index() as i32,
            GyroTrigger::Touch => BUTTON_COUNT as i32,
        },
        gyro_sens_x: g.sens_x * 100.0,
        gyro_sens_y: g.sens_y * 100.0,
        gyro_invert_x: g.invert_x,
        gyro_invert_y: g.invert_y,
        gyro_axis: position(&GyroAxis::ALL, g.axis),
        gyro_smoothing: g.smoothing * 100.0,
        gyro_deadzone: g.deadzone,
        gyro_stick_range: g.stick_range,
        gyro_anti: g.stick_anti_deadzone * 100.0,
        macro_mode: position(&MacroMode::ALL, p.macro_seq.mode),
    }
}

/// Pourcentage de l'interface (arrondi à l'unité) vers une fraction bornée.
fn pct(v: f32, min: f32, max: f32) -> f32 {
    (v.round() / 100.0).clamp(min, max)
}

fn byte(v: f32, min: u8, max: u8) -> u8 {
    (v.round() as i32).clamp(min as i32, max as i32) as u8
}

fn stick_from(d: &StickData, s: &mut StickSettings) {
    s.output = StickOutput::ALL[index(d.output, StickOutput::ALL.len())];
    s.deadzone = pct(d.deadzone, 0.0, 0.5);
    s.anti_deadzone = pct(d.anti_deadzone, 0.0, 0.5);
    s.max_zone = pct(d.max_zone, 0.5, 1.0);
    s.sensitivity = pct(d.sensitivity, 0.1, 3.0);
    s.curve = Curve::ALL[index(d.curve, Curve::ALL.len())];
    s.invert_x = d.invert_x;
    s.invert_y = d.invert_y;
    s.mouse_speed = ((d.mouse_speed / 50.0).round() * 50.0).clamp(100.0, 5000.0);
    s.keys = [key_vk(d.key_up), key_vk(d.key_down), key_vk(d.key_left), key_vk(d.key_right)];
}

fn trigger_from(d: &TriggerData, t: &mut TriggerSettings) {
    t.deadzone = pct(d.deadzone, 0.0, 0.5);
    t.anti_deadzone = pct(d.anti_deadzone, 0.0, 0.5);
    t.max_zone = pct(d.max_zone, 0.5, 1.0);
    t.sensitivity = pct(d.sensitivity, 0.1, 3.0);
    t.curve = Curve::ALL[index(d.curve, Curve::ALL.len())];
    t.effect.kind = EffectKind::ALL[index(d.effect, EffectKind::ALL.len())];
    t.effect.start = byte(d.start, 0, 9);
    t.effect.end = byte(d.end, 1, 9);
    t.effect.strength = byte(d.strength, 1, 8);
    t.effect.frequency = byte(d.frequency, 1, 80);
}

fn from_data(d: &ProfileData, rows: &[BindingRow], base: &Profile) -> Profile {
    let mut p = base.clone();
    p.output = OUTPUTS[index(d.output, OUTPUTS.len())];
    for (i, row) in rows.iter().enumerate().take(BUTTON_COUNT) {
        let action = match row.kind {
            1 => Action::Disabled,
            2 => Action::Pad(PadButton::ALL[index(row.value, PadButton::ALL.len())]),
            3 => Action::Key(key_vk(row.value)),
            4 => Action::Mouse(MouseButton::ALL[index(row.value, MouseButton::ALL.len())]),
            5 => Action::Special(Special::ALL[index(row.value, Special::ALL.len())]),
            6 => Action::Macro,
            _ => Action::Default,
        };
        p.bindings[i] = Binding { action, turbo: row.turbo && row.kind != 1 };
    }
    stick_from(&d.ls, &mut p.left_stick);
    stick_from(&d.rs, &mut p.right_stick);
    trigger_from(&d.l2, &mut p.l2);
    trigger_from(&d.r2, &mut p.r2);

    let l = &mut p.light;
    l.mode = LightMode::ALL[index(d.light_mode, LightMode::ALL.len())];
    l.color = [byte(d.red, 0, 255), byte(d.green, 0, 255), byte(d.blue, 0, 255)];
    l.low_color = [byte(d.low_red, 0, 255), byte(d.low_green, 0, 255), byte(d.low_blue, 0, 255)];
    l.brightness = byte(d.brightness, 0, 100);
    l.color2 = [byte(d.red2, 0, 255), byte(d.green2, 0, 255), byte(d.blue2, 0, 255)];
    l.rainbow_seconds = ((d.rainbow_seconds * 10.0).round() / 10.0).clamp(0.2, 120.0);
    l.flash_low_battery = d.flash_low;
    l.game_color = d.game_color;
    l.player_leds = PlayerLeds::ALL[index(d.player_leds, PlayerLeds::ALL.len())];
    l.mute_led = MuteLed::ALL[index(d.mute_led, MuteLed::ALL.len())];

    p.rumble.enabled = d.rumble;
    p.rumble.strength = byte(d.rumble_strength, 0, 200);

    let t = &mut p.touch;
    t.mode = if d.touch_mode == 1 { TouchMode::Mouse } else { TouchMode::Disabled };
    t.sensitivity = pct(d.touch_sens, 0.1, 4.0);
    t.tap_click = d.tap_click;
    t.two_finger_scroll = d.two_finger_scroll;
    t.scroll_speed = pct(d.scroll_speed, 0.1, 4.0);
    t.invert_scroll = d.invert_scroll;

    let g = &mut p.gyro;
    g.mode = GyroMode::ALL[index(d.gyro_mode, GyroMode::ALL.len())];
    g.activation = GyroActivation::ALL[index(d.gyro_activation, GyroActivation::ALL.len())];
    g.trigger = match Button::from_index(d.gyro_trigger.max(0) as usize) {
        Some(b) => GyroTrigger::Button(b),
        None => GyroTrigger::Touch,
    };
    g.sens_x = pct(d.gyro_sens_x, 0.1, 5.0);
    g.sens_y = pct(d.gyro_sens_y, 0.1, 5.0);
    g.invert_x = d.gyro_invert_x;
    g.invert_y = d.gyro_invert_y;
    g.axis = GyroAxis::ALL[index(d.gyro_axis, GyroAxis::ALL.len())];
    g.smoothing = pct(d.gyro_smoothing, 0.0, 1.0);
    g.deadzone = ((d.gyro_deadzone * 10.0).round() / 10.0).clamp(0.0, 10.0);
    g.stick_range = d.gyro_stick_range.round().clamp(20.0, 720.0);
    g.stick_anti_deadzone = pct(d.gyro_anti, 0.0, 0.5);
    p.macro_seq.mode = MacroMode::ALL[index(d.macro_mode, MacroMode::ALL.len())];
    p
}

fn macro_rows(m: &Macro) -> Vec<MacroRow> {
    m.steps
        .iter()
        .map(|s| {
            let (kind, value) = match s.action {
                Action::Key(vk) => (1, key_index(vk)),
                Action::Mouse(b) => (2, position(&MouseButton::ALL, b)),
                Action::Pad(p) => (0, position(&PadButton::ALL, p)),
                _ => (0, 0),
            };
            MacroRow { kind, value, hold: s.hold_ms as i32, gap: s.gap_ms as i32, together: s.with_previous }
        })
        .collect()
}

fn macro_step(r: &MacroRow) -> MacroStep {
    let action = match r.kind {
        1 => Action::Key(key_vk(r.value)),
        2 => Action::Mouse(MouseButton::ALL[index(r.value, MouseButton::ALL.len())]),
        _ => Action::Pad(PadButton::ALL[index(r.value, PadButton::ALL.len())]),
    };
    MacroStep {
        action,
        hold_ms: r.hold.clamp(10, MacroStep::MAX_MS as i32) as u32,
        gap_ms: r.gap.clamp(0, MacroStep::MAX_MS as i32) as u32,
        with_previous: r.together,
    }
}

fn set_curves(ed: &Ed, p: &Profile) {
    let stick = |s: &StickSettings| {
        let s = *s;
        mapping::response_path(move |x| {
            mapping::response(x, s.deadzone, s.anti_deadzone, s.max_zone, s.sensitivity, s.curve)
        })
    };
    let trigger = |t: &TriggerSettings| {
        let t = *t;
        mapping::response_path(move |x| {
            mapping::response(x, t.deadzone, t.anti_deadzone, t.max_zone, t.sensitivity, t.curve)
        })
    };
    ed.set_ls_curve(stick(&p.left_stick).into());
    ed.set_rs_curve(stick(&p.right_stick).into());
    ed.set_l2_curve(trigger(&p.l2).into());
    ed.set_r2_curve(trigger(&p.r2).into());
}
