//! Fil d'une manette : lit ses rapports, applique le profil, alimente la
//! manette virtuelle, le clavier / la souris et le serveur DSU, et renvoie
//! lumières, vibrations et effets de gâchettes à la DualSense.
//!
//! Aucune boucle active : le fil attend les rapports de la manette (environ
//! 250 par seconde) et n'envoie à Windows ou à la manette que les changements.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hidapi::HidDevice;

use crate::dualsense::{
    self, trigger, Battery, Calibration, Input, Link, Model, OutputState, Power, Report, ReportKind,
    FEATURE_CALIBRATION, FEATURE_FIRMWARE, FEATURE_PAIRING,
};
use crate::engine::{Cmd, Event, Live, PadStatus, Shared, SlotInfo};
use crate::input_sim::InputSim;
use crate::mapping::{self, Ds4Extras, Frame, Processor, XState};
use crate::profile::{LightMode, OutputKind, Profile, Special};
use crate::vigem::{Bus, Notification, Target, TargetKind};
use crate::{dsu, lights, util};

const READ_TIMEOUT_MS: i32 = 100;
/// Durée pendant laquelle des erreurs de lecture sont tolérées avant de lâcher la manette.
const READ_ERROR_GRACE: Duration = Duration::from_secs(2);
const BT_SIMPLE_MODE_GRACE: Duration = Duration::from_millis(1500);
/// Délai avant d'afficher une erreur de la manette virtuelle (refus persistants).
const PAD_ERROR_GRACE: Duration = Duration::from_secs(3);
const TEST_RUMBLE: Duration = Duration::from_millis(1200);
const LIVE_PERIOD: Duration = Duration::from_millis(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub low_battery: u8,
    pub bt_idle_minutes: u32,
}

pub enum CtrlCmd {
    SetProfile { name: String, profile: Box<Profile>, auto: bool },
    SetBus(Option<Arc<Bus>>),
    SetDsu(Option<Arc<dsu::Server>>),
    Options(Options),
    TestRumble,
    RecalibrateGyro,
    Disconnect,
    Quit,
}

pub struct Context {
    pub slot: usize,
    pub device: HidDevice,
    pub model: Model,
    pub link: Link,
    pub profile_name: String,
    pub profile: Profile,
    pub auto: bool,
    pub bus: Option<Arc<Bus>>,
    pub dsu: Option<Arc<dsu::Server>>,
    pub shared: Arc<Shared>,
    pub engine: Sender<Cmd>,
    pub rx: Receiver<CtrlCmd>,
    pub options: Options,
}

pub fn run(ctx: Context) {
    let slot = ctx.slot;
    let engine = ctx.engine.clone();
    let shared = ctx.shared.clone();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || Controller::new(ctx).run()));
    if result.is_err() {
        log_error!("Manette {} : le fil a planté", slot + 1);
        shared.update(|s| s.slots[slot] = None);
    }
    let _ = engine.send(Cmd::Ended { slot });
}

/// Retours du jeu (vibrations, couleur, numéro de joueur), écrits par le fil de ViGEm.
#[derive(Default)]
struct Feedback {
    /// Gros moteur << 8 | petit moteur.
    rumble: AtomicU32,
    /// 0x1RRGGBB quand le jeu a choisi une couleur, 0 sinon.
    color: AtomicU32,
    /// Numéro de joueur XInput + 1 (0 = inconnu).
    player: AtomicU32,
}

struct Controller {
    slot: usize,
    device: HidDevice,
    model: Model,
    link: Link,
    shared: Arc<Shared>,
    engine: Sender<Cmd>,
    rx: Receiver<CtrlCmd>,
    profile_name: String,
    profile: Profile,
    auto: bool,
    bus: Option<Arc<Bus>>,
    dsu: Option<Arc<dsu::Server>>,
    options: Options,

    cal: Calibration,
    mac: Option<[u8; 6]>,
    vibration_v2: bool,
    firmware: Option<u16>,
    processor: Processor,
    input_sim: InputSim,

    target: Option<Target>,
    pad: PadStatus,
    feedback: Arc<Feedback>,
    last_x: Option<XState>,
    unsent: bool,
    failing_since: Option<Instant>,
    error_shown: bool,
    ds4_counter: u8,
    plugged_at: Instant,
    player_checked: bool,

    out_state: Option<OutputState>,
    out_seq: u8,
    out_error_logged: bool,
    battery: Option<Battery>,
    low_warned: bool,
    test_until: Option<Instant>,

    started: Instant,
    last_activity: Instant,
    disconnect_requested: Option<Instant>,
    simple_since: Option<Instant>,
    full_mode_requested: bool,
    rate_count: u32,
    rate_since: Instant,
    last_live: Instant,
    motion_us: u64,
    last_motion_ts: Option<u32>,
    announced: bool,
    quit: bool,
}

impl Controller {
    fn new(ctx: Context) -> Controller {
        let now = Instant::now();
        Controller {
            slot: ctx.slot,
            device: ctx.device,
            model: ctx.model,
            link: ctx.link,
            shared: ctx.shared,
            engine: ctx.engine,
            rx: ctx.rx,
            profile_name: ctx.profile_name,
            profile: ctx.profile,
            auto: ctx.auto,
            bus: ctx.bus,
            dsu: ctx.dsu,
            options: ctx.options,
            cal: Calibration::default(),
            mac: None,
            vibration_v2: false,
            firmware: None,
            processor: Processor::new(),
            input_sim: InputSim::new(),
            target: None,
            pad: PadStatus::Waiting,
            feedback: Arc::new(Feedback::default()),
            last_x: None,
            unsent: false,
            failing_since: None,
            error_shown: false,
            ds4_counter: 0,
            plugged_at: now,
            player_checked: false,
            out_state: None,
            out_seq: 0,
            out_error_logged: false,
            battery: None,
            low_warned: false,
            test_until: None,
            started: now,
            last_activity: now,
            disconnect_requested: None,
            simple_since: None,
            full_mode_requested: false,
            rate_count: 0,
            rate_since: now,
            last_live: now,
            motion_us: 0,
            last_motion_ts: None,
            announced: false,
            quit: false,
        }
    }

    fn name(&self) -> String {
        format!("Manette {}", self.slot + 1)
    }

    fn run(mut self) {
        self.read_features();
        if self.wait_if_duplicate() {
            return;
        }
        self.announce();
        self.send_setup();
        self.plug_target();

        let mut buf = [0u8; 128];
        // Erreurs de lecture d'affilée : une erreur isolée (Bluetooth chargé, Windows qui
        // annule une lecture) ne doit pas déconnecter la manette ; seule une erreur qui dure
        // veut dire qu'elle est vraiment partie.
        let mut errors: Option<(Instant, u32)> = None;
        while !self.quit {
            self.handle_commands();
            if self.quit {
                break;
            }
            let n = match self.device.read_timeout(&mut buf, READ_TIMEOUT_MS) {
                Ok(n) => {
                    if let Some((since, count)) = errors.take() {
                        log_info!(
                            "{} : lecture rétablie après {count} erreur(s) en {} ms",
                            self.name(),
                            since.elapsed().as_millis()
                        );
                    }
                    n
                }
                Err(e) => {
                    let (since, count) = errors.get_or_insert((Instant::now(), 0));
                    *count += 1;
                    if *count == 1 {
                        log_warn!("{} : erreur de lecture ({e}), nouvel essai", self.name());
                    }
                    if since.elapsed() >= READ_ERROR_GRACE {
                        log_warn!(
                            "{} : lecture impossible depuis {} s ({e}) : manette considérée comme débranchée",
                            self.name(),
                            READ_ERROR_GRACE.as_secs()
                        );
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
            };
            if n == 0 {
                // Pas de rapport depuis 100 ms : on garde les lumières et le tir auto à jour.
                self.update_output();
                continue;
            }
            if let Some(report) = dualsense::parse_report(&buf[..n], self.link) {
                self.on_report(&report);
            }
        }
        self.cleanup();
    }

    // ----- Connexion -------------------------------------------------------------------

    fn read_feature(&self, id: u8) -> Option<Vec<u8>> {
        // Tampon plus grand que le rapport : Windows l'accepte toujours.
        let mut buf = [0u8; 64];
        buf[0] = id;
        match self.device.get_feature_report(&mut buf) {
            Ok(n) if n > 0 => Some(buf[..n].to_vec()),
            Ok(_) => None,
            Err(e) => {
                log_warn!("{} : lecture du rapport 0x{id:02X} impossible ({e})", self.name());
                None
            }
        }
    }

    fn read_features(&mut self) {
        // En Bluetooth, lire la calibration fait aussi passer la manette en rapports complets.
        match self.read_feature(FEATURE_CALIBRATION).as_deref().and_then(dualsense::parse_calibration) {
            Some(cal) => self.cal = cal,
            None => log_warn!("{} : calibration du gyroscope absente, valeurs standard", self.name()),
        }
        self.firmware = self.read_feature(FEATURE_FIRMWARE).as_deref().and_then(dualsense::parse_update_version);
        self.vibration_v2 = self.firmware.is_some_and(dualsense::supports_vibration_v2);
        self.mac = self.read_feature(FEATURE_PAIRING).as_deref().and_then(dualsense::parse_mac);
    }

    /// Même manette déjà connectée par l'autre lien (USB + Bluetooth) : on attend
    /// que la première disparaisse. Renvoie `true` s'il faut quitter.
    fn wait_if_duplicate(&mut self) -> bool {
        let Some(mac) = self.mac.map(|m| dualsense::format_mac(&m)) else { return false };
        let mut logged = false;
        loop {
            let snap = self.shared.snapshot();
            let duplicate =
                snap.slots.iter().enumerate().any(|(i, s)| i != self.slot && s.as_ref().is_some_and(|s| s.mac == mac));
            if !duplicate {
                return false;
            }
            if !logged {
                logged = true;
                log_info!("{} : déjà connectée par un autre lien, en attente", self.name());
            }
            match self.rx.recv_timeout(Duration::from_millis(500)) {
                Ok(CtrlCmd::Quit) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return true,
                _ => {}
            }
            // Vide les rapports en attente pour détecter une déconnexion.
            let mut buf = [0u8; 128];
            if self.device.read_timeout(&mut buf, 0).is_err() {
                return true;
            }
        }
    }

    fn announce(&mut self) {
        let mac = self.mac.map(|m| dualsense::format_mac(&m)).unwrap_or_default();
        let firmware = self.firmware.map(|v| format!("{:X}.{:02X}", v >> 8, v & 0xFF)).unwrap_or_default();
        log_info!(
            "{} : {} en {} (micrologiciel {}, {})",
            self.name(),
            self.model.name(),
            self.link.name(),
            if firmware.is_empty() { "?" } else { &firmware },
            if mac.is_empty() { "adresse inconnue" } else { &mac }
        );
        let info = SlotInfo {
            model: self.model,
            link: self.link,
            mac,
            battery: None,
            profile: self.profile_name.clone(),
            auto_profile: self.auto,
            pad: PadStatus::Waiting,
            color: display_color(&self.profile),
            firmware,
        };
        let slot = self.slot;
        self.shared.update(|s| s.slots[slot] = Some(info));
        self.shared.push_event(Event::Connected { slot, model: self.model, link: self.link });
        self.announced = true;
        self.update_dsu_info();
    }

    fn send_setup(&mut self) {
        let packet = dualsense::setup_report(self.link, self.out_seq);
        self.out_seq = (self.out_seq + 1) & 0x0F;
        if let Err(e) = self.device.write(packet.bytes()) {
            log_warn!("{} : rapport d'initialisation refusé ({e})", self.name());
        }
        self.update_output();
    }

    // ----- Manette virtuelle -----------------------------------------------------------

    fn set_pad(&mut self, pad: PadStatus) {
        if pad != self.pad {
            self.pad = pad.clone();
            self.shared.update_slot(self.slot, |s| s.pad = pad);
        }
    }

    fn plug_target(&mut self) {
        self.target = None;
        self.last_x = None;
        self.feedback.rumble.store(0, Ordering::Relaxed);
        self.feedback.color.store(0, Ordering::Relaxed);
        self.feedback.player.store(0, Ordering::Relaxed);
        let kind = match self.profile.output {
            OutputKind::None => {
                self.set_pad(PadStatus::Off);
                return;
            }
            OutputKind::Xbox360 => TargetKind::Xbox360,
            OutputKind::DualShock4 => TargetKind::DualShock4,
        };
        let Some(bus) = self.bus.clone() else {
            self.set_pad(PadStatus::BusMissing);
            return;
        };
        match Target::plug(&bus, kind) {
            Ok(mut target) => {
                let feedback = self.feedback.clone();
                let listen = target.listen(move |n| match n {
                    Notification::Xbox { large, small, led } => {
                        feedback.rumble.store((large as u32) << 8 | small as u32, Ordering::Relaxed);
                        feedback.player.store(led as u32 + 1, Ordering::Relaxed);
                    }
                    Notification::Ds4 { large, small, color } => {
                        feedback.rumble.store((large as u32) << 8 | small as u32, Ordering::Relaxed);
                        let rgb = (color[0] as u32) << 16 | (color[1] as u32) << 8 | color[2] as u32;
                        feedback.color.store(0x0100_0000 | rgb, Ordering::Relaxed);
                    }
                });
                if let Err(e) = listen {
                    log_warn!("{} : retour des vibrations indisponible ({e})", self.name());
                }
                log_info!("{} : manette {} virtuelle branchée", self.name(), kind.name());
                self.target = Some(target);
                self.plugged_at = Instant::now();
                self.player_checked = false;
                self.failing_since = None;
                self.error_shown = false;
                self.set_pad(PadStatus::Active { kind, player: None });
            }
            Err(e) => {
                log_error!("{} : création de la manette {} virtuelle impossible : {e}", self.name(), kind.name());
                self.set_pad(PadStatus::Error(e.to_string()));
            }
        }
    }

    /// Envoie `frame` à la manette virtuelle (`testing` : gyroscope et pavé tactile neutres).
    fn submit(&mut self, frame: &Frame, report: &Report, testing: bool) {
        let Some(kind) = self.target.as_ref().map(Target::kind) else { return };
        let result = match kind {
            TargetKind::Xbox360 => {
                let x = mapping::to_xbox(&frame.pad);
                if Some(x) == self.last_x && !self.unsent {
                    return;
                }
                self.last_x = Some(x);
                self.target.as_ref().map(|t| t.update_xbox(&x))
            }
            TargetKind::DualShock4 => {
                let battery = report.battery.or(self.battery);
                let extras = Ds4Extras {
                    touch: if testing { Default::default() } else { report.input.touch },
                    motion: if testing { None } else { report.input.motion },
                    battery_percent: battery.map_or(100, |b| b.percent),
                    cable: self.link == Link::Usb || battery.is_some_and(|b| b.power != Power::Discharging),
                    counter: self.ds4_counter,
                    touch_counter: self.ds4_counter,
                };
                self.ds4_counter = (self.ds4_counter + 1) & 0x3F;
                let r = mapping::to_ds4(&frame.pad, &extras);
                self.target.as_mut().map(|t| t.update_ds4(&r))
            }
        };
        match result {
            Some(Ok(())) => {
                self.unsent = false;
                if self.failing_since.take().is_some() && self.error_shown {
                    self.error_shown = false;
                    log_info!("{} : manette virtuelle de nouveau opérationnelle", self.name());
                    let player = self.player();
                    self.set_pad(PadStatus::Active { kind, player });
                }
            }
            Some(Err(e)) => {
                // Juste après le branchement, le pilote n'attend pas encore de
                // rapport : refus normal et passager, on renvoie au rapport suivant.
                self.unsent = true;
                let since = *self.failing_since.get_or_insert_with(Instant::now);
                if !self.error_shown && since.elapsed() > PAD_ERROR_GRACE {
                    self.error_shown = true;
                    log_error!("{} : la manette virtuelle refuse les mises à jour depuis 3 s : {e}", self.name());
                    self.set_pad(PadStatus::Error(e.to_string()));
                }
            }
            None => {}
        }
    }

    /// Numéro de joueur affiché par les LED : celui de XInput, sinon l'emplacement.
    fn player(&self) -> Option<u32> {
        match self.feedback.player.load(Ordering::Relaxed) {
            0 => Some(self.slot as u32 + 1),
            n => Some(n.min(4)),
        }
    }

    fn check_player(&mut self) {
        if self.player_checked || self.plugged_at.elapsed() < Duration::from_millis(1500) {
            return;
        }
        self.player_checked = true;
        let Some(target) = self.target.as_ref() else { return };
        let kind = target.kind();
        if let Some(index) = target.user_index() {
            if self.feedback.player.load(Ordering::Relaxed) == 0 {
                self.feedback.player.store(index + 1, Ordering::Relaxed);
            }
        }
        if kind == TargetKind::Xbox360 && !self.error_shown {
            let player = self.player();
            self.set_pad(PadStatus::Active { kind: TargetKind::Xbox360, player });
        }
    }

    // ----- Rapports --------------------------------------------------------------------

    fn on_report(&mut self, report: &Report) {
        let now = self.started.elapsed().as_secs_f64();
        self.count_rate();

        // En Bluetooth, la manette peut rester en rapports simplifiés (sans
        // batterie ni gyroscope) : on lui envoie alors un rapport de sortie neutre.
        if report.kind == ReportKind::Simple && !self.full_mode_requested {
            let since = *self.simple_since.get_or_insert_with(Instant::now);
            if since.elapsed() > BT_SIMPLE_MODE_GRACE {
                self.full_mode_requested = true;
                match self.device.write(&dualsense::bt_neutral_output_report(self.out_seq)) {
                    Ok(_) => log_info!("{} : passage en rapports complets demandé", self.name()),
                    Err(e) => log_warn!("{} : rapport de sortie refusé ({e})", self.name()),
                }
                self.out_seq = (self.out_seq + 1) & 0x0F;
            }
        }

        let frame = self.processor.process(&report.input, &self.profile, &self.cal, now);
        // Mode testeur : le jeu voit une manette au repos, rien n'est tapé au clavier.
        let testing = self.shared.testing(self.slot);
        let sent = if testing { Frame::default() } else { frame.clone() };
        self.submit(&sent, report, testing);
        self.input_sim.apply(&sent);
        for special in &sent.specials {
            match special {
                Special::NextProfile | Special::PrevProfile => {
                    let _ = self.engine.send(Cmd::Special { slot: self.slot, special: *special });
                }
                Special::DisconnectBluetooth => self.disconnect(),
                Special::ToggleGyro | Special::ToggleTouchpad => {}
            }
        }
        if let Some(b) = report.battery {
            self.on_battery(b);
        }
        if is_active(&report.input) {
            self.last_activity = Instant::now();
        }
        self.check_idle();
        self.check_player();
        self.update_output();
        if !testing {
            self.publish_dsu(report);
        }
        self.publish_live(report, &frame);
    }

    fn count_rate(&mut self) {
        self.rate_count += 1;
        let elapsed = self.rate_since.elapsed();
        if elapsed >= Duration::from_secs(1) {
            let rate = (self.rate_count as f64 / elapsed.as_secs_f64()).round() as u32;
            self.shared.set_rate(self.slot, rate);
            self.rate_count = 0;
            self.rate_since = Instant::now();
        }
    }

    fn on_battery(&mut self, b: Battery) {
        if Some(b) == self.battery {
            return;
        }
        self.battery = Some(b);
        self.shared.update_slot(self.slot, |s| s.battery = Some(b));
        self.update_dsu_info();
        let threshold = self.options.low_battery;
        let low = threshold > 0 && b.power == Power::Discharging && b.percent <= threshold;
        if low && !self.low_warned {
            self.low_warned = true;
            log_warn!("{} : batterie faible ({} %)", self.name(), b.percent);
            self.shared.push_event(Event::LowBattery { slot: self.slot, percent: b.percent });
        } else if !low && (b.power != Power::Discharging || b.percent > threshold.saturating_add(5)) {
            self.low_warned = false;
        }
    }

    /// Déconnexion Bluetooth après une période sans activité.
    fn check_idle(&mut self) {
        let minutes = self.options.bt_idle_minutes;
        if self.link != Link::Bluetooth || minutes == 0 {
            return;
        }
        if self.last_activity.elapsed() >= Duration::from_secs(minutes as u64 * 60) {
            log_info!("{} : inactive depuis {minutes} min, déconnexion", self.name());
            self.disconnect();
            self.last_activity = Instant::now();
        }
    }

    fn disconnect(&mut self) {
        if self.disconnect_requested.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
            return;
        }
        self.disconnect_requested = Some(Instant::now());
        if self.link != Link::Bluetooth {
            log_info!("{} : branchée en USB, déconnexion impossible", self.name());
            return;
        }
        match self.mac {
            Some(mac) if util::bluetooth_disconnect(mac) => log_info!("{} : déconnectée du Bluetooth", self.name()),
            Some(_) => log_warn!("{} : la déconnexion Bluetooth a échoué", self.name()),
            None => log_warn!("{} : adresse inconnue, déconnexion impossible", self.name()),
        }
    }

    // ----- Sorties vers la manette -----------------------------------------------------

    fn update_output(&mut self) {
        if self.test_until.is_some_and(|t| Instant::now() >= t) {
            self.test_until = None;
        }
        let rumble = self.feedback.rumble.load(Ordering::Relaxed);
        let color = self.feedback.color.load(Ordering::Relaxed);
        let ctx = lights::Context {
            battery: self.battery,
            player: self.player(),
            game_color: (color != 0).then_some([(color >> 16) as u8, (color >> 8) as u8, color as u8]),
            game_rumble: ((rumble >> 8) as u8, rumble as u8),
            test_rumble: self.test_until.is_some(),
            low_battery: self.options.low_battery,
            now: self.started.elapsed().as_secs_f64(),
        };
        let state = lights::output_state(&self.profile, &ctx);
        if self.out_state == Some(state) {
            return;
        }
        let packet =
            dualsense::output_report(self.out_state.as_ref(), &state, self.link, self.out_seq, self.vibration_v2);
        self.out_seq = (self.out_seq + 1) & 0x0F;
        match self.device.write(packet.bytes()) {
            Ok(_) => {
                self.out_state = Some(state);
                self.out_error_logged = false;
            }
            Err(e) => {
                if !self.out_error_logged {
                    self.out_error_logged = true;
                    log_warn!("{} : rapport de sortie refusé ({e})", self.name());
                }
            }
        }
    }

    // ----- DSU et page de test ---------------------------------------------------------

    fn update_dsu_info(&self) {
        if let Some(dsu) = &self.dsu {
            dsu.set_pad(
                self.slot,
                dsu::PadInfo {
                    connected: true,
                    usb: self.link == Link::Usb,
                    mac: self.mac.unwrap_or([0, 0, 0, 0, 0, self.slot as u8 + 1]),
                    battery: self.battery,
                },
            );
        }
    }

    fn publish_dsu(&mut self, report: &Report) {
        let Some(m) = report.input.motion else { return };
        // Horloge du capteur (1/3 µs, reboucle) convertie en µs continues.
        if let Some(prev) = self.last_motion_ts {
            self.motion_us += (m.timestamp.wrapping_sub(prev) / 3) as u64;
        }
        self.last_motion_ts = Some(m.timestamp);
        let Some(dsu) = &self.dsu else { return };
        if !dsu.has_clients() {
            return;
        }
        let frame = dsu::Frame {
            input: report.input,
            accel: self.cal.accel_g(&m),
            gyro: self.processor.gyro_rate(&self.cal, &m),
            timestamp_us: self.motion_us,
        };
        dsu.publish(self.slot, &frame);
    }

    fn publish_live(&mut self, report: &Report, frame: &Frame) {
        if !self.shared.watching(self.slot) || self.last_live.elapsed() < LIVE_PERIOD {
            return;
        }
        self.last_live = Instant::now();
        let (gyro, accel) = match report.input.motion {
            Some(m) => (self.processor.gyro_rate(&self.cal, &m), self.cal.accel_g(&m)),
            None => ([0.0; 3], [0.0; 3]),
        };
        self.shared.set_live(Live { input: report.input, pad: frame.pad, gyro, accel, gyro_active: frame.gyro_active });
    }

    // ----- Commandes -------------------------------------------------------------------

    fn handle_commands(&mut self) {
        loop {
            let cmd = match self.rx.try_recv() {
                Ok(c) => c,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.quit = true;
                    return;
                }
            };
            match cmd {
                CtrlCmd::SetProfile { name, profile, auto } => {
                    let output_changed = profile.output != self.profile.output;
                    self.profile = *profile;
                    self.profile_name = name.clone();
                    self.auto = auto;
                    // Les touches peuvent changer : on relâche tout, le rapport suivant
                    // ré-appuie ce qui est encore tenu.
                    self.input_sim.release_all();
                    let color = display_color(&self.profile);
                    self.shared.update_slot(self.slot, |s| {
                        s.profile = name;
                        s.auto_profile = auto;
                        s.color = color;
                    });
                    if output_changed {
                        self.plug_target();
                    }
                }
                CtrlCmd::SetBus(bus) => {
                    self.bus = bus;
                    if self.target.is_none() && self.profile.output != OutputKind::None {
                        self.plug_target();
                    }
                }
                CtrlCmd::SetDsu(dsu) => {
                    self.dsu = dsu;
                    self.update_dsu_info();
                }
                CtrlCmd::Options(o) => self.options = o,
                CtrlCmd::TestRumble => self.test_until = Some(Instant::now() + TEST_RUMBLE),
                CtrlCmd::RecalibrateGyro => {
                    self.processor.recalibrate_gyro();
                    log_info!("{} : recalibrage du gyroscope (laisse la manette immobile)", self.name());
                }
                CtrlCmd::Disconnect => self.disconnect(),
                CtrlCmd::Quit => self.quit = true,
            }
        }
    }

    fn cleanup(&mut self) {
        self.input_sim.release_all();
        self.target = None; // débranche la manette virtuelle
                            // Coupe vibrations et gâchettes adaptatives ; la lumière reste telle quelle.
        if let Some(prev) = self.out_state {
            let mut calm = prev;
            calm.rumble_left = 0;
            calm.rumble_right = 0;
            calm.trigger_left = trigger::off();
            calm.trigger_right = trigger::off();
            if calm != prev {
                let packet = dualsense::output_report(Some(&prev), &calm, self.link, self.out_seq, self.vibration_v2);
                let _ = self.device.write(packet.bytes());
            }
        }
        if let Some(dsu) = &self.dsu {
            dsu.set_pad(self.slot, dsu::PadInfo::default());
        }
        let slot = self.slot;
        self.shared.update(|s| s.slots[slot] = None);
        if self.announced && !self.quit {
            log_info!("{} déconnectée", self.name());
            self.shared.push_event(Event::Disconnected { slot });
        }
    }
}

/// Couleur montrée dans l'interface pour ce profil.
fn display_color(p: &Profile) -> [u8; 3] {
    match p.light.mode {
        LightMode::Off => [0x30, 0x30, 0x30],
        _ => p.light.color,
    }
}

/// La manette est-elle utilisée (pour la déconnexion après inactivité) ?
fn is_active(i: &Input) -> bool {
    let off_center = |v: u8| (v as i16 - 128).abs() > 40;
    i.buttons != 0
        || off_center(i.lx)
        || off_center(i.ly)
        || off_center(i.rx)
        || off_center(i.ry)
        || i.l2 > 30
        || i.r2 > 30
        || i.touch.iter().any(|t| t.active)
}
