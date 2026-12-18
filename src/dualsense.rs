//! Protocole HID de la manette DualSense (PS5) : identifiants, décodage des
//! rapports d'entrée (USB et Bluetooth), calibration du gyroscope, rapports de
//! sortie (vibrations, barre lumineuse, LED, gâchettes adaptatives).
//!
//! Ce module ne dépend d'aucune API Windows : il est testé sur n'importe quel OS.
//! Références : pilote Linux `hid-playstation` et documentation publique du protocole.

pub const SONY_VID: u16 = 0x054C;
pub const DUALSENSE_PID: u16 = 0x0CE6;
pub const DUALSENSE_EDGE_PID: u16 = 0x0DF2;

/// Rapport « feature » de calibration du gyroscope et de l'accéléromètre.
/// Le lire en Bluetooth fait aussi passer la manette en rapports complets (0x31).
pub const FEATURE_CALIBRATION: u8 = 0x05;
/// Rapport « feature » d'appairage : contient l'adresse MAC de la manette.
pub const FEATURE_PAIRING: u8 = 0x09;
/// Rapport « feature » des versions du micrologiciel.
pub const FEATURE_FIRMWARE: u8 = 0x20;

const REPORT_USB_FULL: u8 = 0x01;
const REPORT_BT_SIMPLE: u8 = 0x01;
const REPORT_BT_FULL: u8 = 0x31;
const USB_FULL_LEN: usize = 64;
const BT_FULL_LEN: usize = 78;
const BT_SIMPLE_LEN: usize = 10;
pub const BT_OUTPUT_LEN: usize = 78;
pub const USB_OUTPUT_LEN: usize = 63;

/// Taille du bloc commun aux rapports complets USB et Bluetooth.
const COMMON_LEN: usize = 63;
const COMMON_STATUS_OFFSET: usize = 52;

/// Pavé tactile : largeur des coordonnées renvoyées par la manette (hauteur 1080).
pub const TOUCHPAD_WIDTH: u16 = 1920;

/// Le compteur du gyroscope avance par pas de 1/3 µs.
pub const SENSOR_TICKS_PER_SECOND: f32 = 3_000_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    DualSense,
    DualSenseEdge,
}

impl Model {
    pub fn from_pid(pid: u16) -> Option<Model> {
        match pid {
            DUALSENSE_PID => Some(Model::DualSense),
            DUALSENSE_EDGE_PID => Some(Model::DualSenseEdge),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Model::DualSense => "DualSense",
            Model::DualSenseEdge => "DualSense Edge",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Usb,
    Bluetooth,
}

impl Link {
    pub fn name(self) -> &'static str {
        match self {
            Link::Usb => "USB",
            Link::Bluetooth => "Bluetooth",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Discharging,
    Charging,
    Full,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    /// Pourcentage approximatif (la manette donne des paliers de 10 %).
    pub percent: u8,
    pub power: Power,
}

/// Les entrées physiques de la manette, dans l'ordre utilisé par les profils.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Button {
    Cross,
    Circle,
    Square,
    Triangle,
    L1,
    R1,
    L2,
    R2,
    Create,
    Options,
    L3,
    R3,
    Ps,
    Touchpad,
    Mute,
    Up,
    Down,
    Left,
    Right,
    FnLeft,
    FnRight,
    PaddleLeft,
    PaddleRight,
}

pub const BUTTON_COUNT: usize = 23;

impl Button {
    pub const ALL: [Button; BUTTON_COUNT] = [
        Button::Cross,
        Button::Circle,
        Button::Square,
        Button::Triangle,
        Button::L1,
        Button::R1,
        Button::L2,
        Button::R2,
        Button::Create,
        Button::Options,
        Button::L3,
        Button::R3,
        Button::Ps,
        Button::Touchpad,
        Button::Mute,
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::FnLeft,
        Button::FnRight,
        Button::PaddleLeft,
        Button::PaddleRight,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(i: usize) -> Option<Button> {
        Button::ALL.get(i).copied()
    }

    pub fn mask(self) -> u32 {
        1 << (self as u32)
    }

    /// Nom utilisé dans les fichiers de profil.
    pub fn key(self) -> &'static str {
        match self {
            Button::Cross => "cross",
            Button::Circle => "circle",
            Button::Square => "square",
            Button::Triangle => "triangle",
            Button::L1 => "l1",
            Button::R1 => "r1",
            Button::L2 => "l2",
            Button::R2 => "r2",
            Button::Create => "create",
            Button::Options => "options",
            Button::L3 => "l3",
            Button::R3 => "r3",
            Button::Ps => "ps",
            Button::Touchpad => "touchpad",
            Button::Mute => "mute",
            Button::Up => "up",
            Button::Down => "down",
            Button::Left => "left",
            Button::Right => "right",
            Button::FnLeft => "fn_left",
            Button::FnRight => "fn_right",
            Button::PaddleLeft => "paddle_left",
            Button::PaddleRight => "paddle_right",
        }
    }

    pub fn from_key(key: &str) -> Option<Button> {
        Button::ALL.iter().copied().find(|b| b.key() == key)
    }

    /// Nom affiché dans l'interface.
    pub fn label(self) -> &'static str {
        match self {
            Button::Cross => "Croix",
            Button::Circle => "Rond",
            Button::Square => "Carré",
            Button::Triangle => "Triangle",
            Button::L1 => "L1",
            Button::R1 => "R1",
            Button::L2 => "L2 (appui)",
            Button::R2 => "R2 (appui)",
            Button::Create => "Create",
            Button::Options => "Options",
            Button::L3 => "L3 (clic stick gauche)",
            Button::R3 => "R3 (clic stick droit)",
            Button::Ps => "PS",
            Button::Touchpad => "Clic du pavé tactile",
            Button::Mute => "Micro (Mute)",
            Button::Up => "Croix directionnelle : haut",
            Button::Down => "Croix directionnelle : bas",
            Button::Left => "Croix directionnelle : gauche",
            Button::Right => "Croix directionnelle : droite",
            Button::FnLeft => "Fn gauche (Edge)",
            Button::FnRight => "Fn droite (Edge)",
            Button::PaddleLeft => "Palette arrière gauche (Edge)",
            Button::PaddleRight => "Palette arrière droite (Edge)",
        }
    }
}

/// Un doigt sur le pavé tactile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Touch {
    pub active: bool,
    /// Numéro du contact (change à chaque nouveau toucher).
    pub id: u8,
    /// 0..1919 de gauche à droite.
    pub x: u16,
    /// 0..1079 de haut en bas.
    pub y: u16,
}

/// Données brutes du gyroscope et de l'accéléromètre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Motion {
    /// Vitesse angulaire brute : tangage (x), lacet (y), roulis (z).
    pub gyro: [i16; 3],
    /// Accélération brute : x, y, z.
    pub accel: [i16; 3],
    /// Horodatage du capteur, en 1/3 µs (reboucle).
    pub timestamp: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input {
    /// Sticks : 0 = gauche/haut, 128 = centre, 255 = droite/bas.
    pub lx: u8,
    pub ly: u8,
    pub rx: u8,
    pub ry: u8,
    /// Gâchettes analogiques L2/R2 : 0 = relâchée, 255 = enfoncée.
    pub l2: u8,
    pub r2: u8,
    /// Un bit par `Button` (croix directionnelle comprise).
    pub buttons: u32,
    pub touch: [Touch; 2],
    /// Absent dans les rapports Bluetooth simplifiés.
    pub motion: Option<Motion>,
}

impl Default for Input {
    fn default() -> Self {
        Input {
            lx: 128,
            ly: 128,
            rx: 128,
            ry: 128,
            l2: 0,
            r2: 0,
            buttons: 0,
            touch: [Touch::default(); 2],
            motion: None,
        }
    }
}

impl Input {
    pub fn pressed(&self, b: Button) -> bool {
        self.buttons & b.mask() != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportKind {
    /// Rapport complet (USB 0x01 ou Bluetooth 0x31) : batterie, gyroscope, pavé tactile.
    Full,
    /// Rapport simplifié Bluetooth (0x01) : boutons, sticks et gâchettes seulement.
    Simple,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub input: Input,
    pub battery: Option<Battery>,
    pub kind: ReportKind,
}

/// Décode un rapport d'entrée tel que renvoyé par hidapi (octet 0 = numéro de rapport).
pub fn parse_report(data: &[u8], link: Link) -> Option<Report> {
    let id = *data.first()?;
    match link {
        Link::Usb if id == REPORT_USB_FULL && data.len() >= USB_FULL_LEN => {
            Some(parse_common(&data[1..1 + COMMON_LEN]))
        }
        Link::Bluetooth if id == REPORT_BT_FULL && data.len() >= BT_FULL_LEN => {
            Some(parse_common(&data[2..2 + COMMON_LEN]))
        }
        Link::Bluetooth if id == REPORT_BT_SIMPLE && data.len() >= BT_SIMPLE_LEN => {
            Some(parse_bt_simple(&data[1..BT_SIMPLE_LEN]))
        }
        _ => None,
    }
}

fn le16(d: &[u8], at: usize) -> i16 {
    i16::from_le_bytes([d[at], d[at + 1]])
}

/// Bloc commun des rapports complets (même disposition en USB et en Bluetooth).
fn parse_common(d: &[u8]) -> Report {
    let buttons = decode_buttons(d[7], d[8], d[9]);
    let motion = Motion {
        gyro: [le16(d, 15), le16(d, 17), le16(d, 19)],
        accel: [le16(d, 21), le16(d, 23), le16(d, 25)],
        timestamp: u32::from_le_bytes([d[27], d[28], d[29], d[30]]),
    };
    Report {
        input: Input {
            lx: d[0],
            ly: d[1],
            rx: d[2],
            ry: d[3],
            l2: d[4],
            r2: d[5],
            buttons,
            touch: [decode_touch(&d[32..36]), decode_touch(&d[36..40])],
            motion: Some(motion),
        },
        battery: Some(decode_battery(d[COMMON_STATUS_OFFSET])),
        kind: ReportKind::Full,
    }
}

/// Rapport Bluetooth simplifié : sticks, 3 octets de boutons, puis gâchettes.
fn parse_bt_simple(d: &[u8]) -> Report {
    let buttons = decode_buttons(d[4], d[5], d[6]);
    Report {
        input: Input { lx: d[0], ly: d[1], rx: d[2], ry: d[3], l2: d[7], r2: d[8], buttons, ..Input::default() },
        battery: None,
        kind: ReportKind::Simple,
    }
}

fn decode_touch(p: &[u8]) -> Touch {
    Touch {
        active: p[0] & 0x80 == 0,
        id: p[0] & 0x7F,
        x: p[1] as u16 | ((p[2] & 0x0F) as u16) << 8,
        y: (p[2] >> 4) as u16 | (p[3] as u16) << 4,
    }
}

fn decode_buttons(b0: u8, b1: u8, b2: u8) -> u32 {
    use Button::*;
    let mut buttons = 0u32;
    let mut set = |cond: bool, b: Button| {
        if cond {
            buttons |= b.mask();
        }
    };
    set(b0 & 0x10 != 0, Square);
    set(b0 & 0x20 != 0, Cross);
    set(b0 & 0x40 != 0, Circle);
    set(b0 & 0x80 != 0, Triangle);
    set(b1 & 0x01 != 0, L1);
    set(b1 & 0x02 != 0, R1);
    set(b1 & 0x04 != 0, L2);
    set(b1 & 0x08 != 0, R2);
    set(b1 & 0x10 != 0, Create);
    set(b1 & 0x20 != 0, Options);
    set(b1 & 0x40 != 0, L3);
    set(b1 & 0x80 != 0, R3);
    set(b2 & 0x01 != 0, Ps);
    set(b2 & 0x02 != 0, Touchpad);
    set(b2 & 0x04 != 0, Mute);
    set(b2 & 0x10 != 0, FnLeft);
    set(b2 & 0x20 != 0, FnRight);
    set(b2 & 0x40 != 0, PaddleLeft);
    set(b2 & 0x80 != 0, PaddleRight);
    // Croix directionnelle : 0 = haut, puis sens horaire par pas de 45°, 8 = relâchée.
    let hat = b0 & 0x0F;
    set(matches!(hat, 7 | 0 | 1), Up);
    set(matches!(hat, 1..=3), Right);
    set(matches!(hat, 3..=5), Down);
    set(matches!(hat, 5..=7), Left);
    buttons
}

/// Octet d'état : bits 0-3 = niveau (paliers de 10 %), bits 4-7 = charge.
pub fn decode_battery(status: u8) -> Battery {
    let level = status & 0x0F;
    let percent = (level as u32 * 10 + 5).min(100) as u8;
    match status >> 4 {
        0x0 => Battery { percent, power: Power::Discharging },
        0x1 => Battery { percent, power: Power::Charging },
        0x2 => Battery { percent: 100, power: Power::Full },
        _ => Battery { percent: 0, power: Power::Error },
    }
}

/// Calibration usine du gyroscope et de l'accéléromètre (rapport feature 0x05).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calibration {
    pub gyro_bias: [f32; 3],
    /// Degrés par seconde par unité brute.
    pub gyro_scale: [f32; 3],
    pub accel_bias: [f32; 3],
    /// g par unité brute.
    pub accel_scale: [f32; 3],
}

impl Default for Calibration {
    fn default() -> Self {
        Calibration {
            gyro_bias: [0.0; 3],
            gyro_scale: [2000.0 / 32768.0; 3],
            accel_bias: [0.0; 3],
            accel_scale: [1.0 / 8192.0; 3],
        }
    }
}

impl Calibration {
    /// Vitesse angulaire en degrés par seconde : tangage, lacet, roulis.
    pub fn gyro_dps(&self, m: &Motion) -> [f32; 3] {
        let mut out = [0.0; 3];
        for (i, o) in out.iter_mut().enumerate() {
            *o = (m.gyro[i] as f32 - self.gyro_bias[i]) * self.gyro_scale[i];
        }
        out
    }

    /// Accélération en g : x, y, z.
    pub fn accel_g(&self, m: &Motion) -> [f32; 3] {
        let mut out = [0.0; 3];
        for (i, o) in out.iter_mut().enumerate() {
            *o = (m.accel[i] as f32 - self.accel_bias[i]) * self.accel_scale[i];
        }
        out
    }
}

/// Décode le rapport feature 0x05 (octet 0 = numéro de rapport).
/// Renvoie `None` si les valeurs sont incohérentes : on garde alors la calibration par défaut.
pub fn parse_calibration(buf: &[u8]) -> Option<Calibration> {
    if buf.len() < 35 || buf[0] != FEATURE_CALIBRATION {
        return None;
    }
    let v = |i: usize| le16(buf, i) as f32;
    let bias = [v(1), v(3), v(5)];
    let plus = [v(7), v(11), v(15)];
    let minus = [v(9), v(13), v(17)];
    let speed_2x = v(19) + v(21);
    let mut cal = Calibration::default();
    for i in 0..3 {
        let denom = (plus[i] - bias[i]).abs() + (minus[i] - bias[i]).abs();
        if denom < 1.0 || speed_2x <= 0.0 {
            return None;
        }
        cal.gyro_bias[i] = bias[i];
        cal.gyro_scale[i] = speed_2x / denom;
    }
    for i in 0..3 {
        let (p, m) = (v(23 + i * 4), v(25 + i * 4));
        let range_2g = p - m;
        if range_2g.abs() < 1.0 {
            return None;
        }
        cal.accel_bias[i] = p - range_2g / 2.0;
        cal.accel_scale[i] = 2.0 / range_2g.abs();
    }
    Some(cal)
}

/// Adresse MAC de la manette (rapport feature 0x09), octet de poids faible en premier.
pub fn parse_mac(buf: &[u8]) -> Option<[u8; 6]> {
    if buf.len() < 7 || buf[0] != FEATURE_PAIRING {
        return None;
    }
    let mut mac = [0u8; 6];
    mac.copy_from_slice(&buf[1..7]);
    if mac.iter().all(|&b| b == 0) || mac.iter().all(|&b| b == 0xFF) {
        return None;
    }
    Some(mac)
}

/// « AA:BB:CC:DD:EE:FF » (ordre d'affichage habituel, octet de poids fort en premier).
pub fn format_mac(mac: &[u8; 6]) -> String {
    mac.iter().rev().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

/// Version de mise à jour du micrologiciel (rapport feature 0x20), ex. 0x0224.
pub fn parse_update_version(buf: &[u8]) -> Option<u16> {
    if buf.len() < 46 || buf[0] != FEATURE_FIRMWARE {
        return None;
    }
    Some(u16::from_le_bytes([buf[44], buf[45]]))
}

/// À partir de cette version, la manette propose une émulation des vibrations
/// plus fidèle (comme celle des manettes précédentes).
pub fn supports_vibration_v2(update_version: u16) -> bool {
    update_version >= 0x0221
}

/// Effet d'une gâchette adaptative, déjà encodé (11 octets).
pub type TriggerEffectData = [u8; 11];

pub mod trigger {
    //! Effets des gâchettes adaptatives (formats documentés publiquement).
    use super::TriggerEffectData;

    /// Aucun effet : la gâchette redevient libre.
    pub fn off() -> TriggerEffectData {
        let mut d = [0u8; 11];
        d[0] = 0x05;
        d
    }

    /// Résistance continue à partir de `start` (0..9), force 1..8.
    pub fn feedback(start: u8, strength: u8) -> TriggerEffectData {
        if start > 9 || strength == 0 {
            return off();
        }
        let force = (strength.min(8) - 1) as u32 & 0x07;
        let (mut forces, mut active) = (0u32, 0u16);
        for zone in start..10 {
            forces |= force << (3 * zone as u32);
            active |= 1 << zone;
        }
        let mut d = [0u8; 11];
        d[0] = 0x21;
        d[1..3].copy_from_slice(&active.to_le_bytes());
        d[3..7].copy_from_slice(&forces.to_le_bytes());
        d
    }

    /// Clic d'arme : résistance entre `start` (2..7) et `end` (start+1..8), qui cède d'un coup.
    pub fn weapon(start: u8, end: u8, strength: u8) -> TriggerEffectData {
        let start = start.clamp(2, 7);
        let end = end.clamp(start + 1, 8);
        if strength == 0 {
            return off();
        }
        let zones: u16 = (1 << start) | (1 << end);
        let mut d = [0u8; 11];
        d[0] = 0x25;
        d[1..3].copy_from_slice(&zones.to_le_bytes());
        d[3] = strength.min(8) - 1;
        d
    }

    /// Vibration de la gâchette à partir de `start` (0..9), amplitude 1..8, fréquence en Hz.
    pub fn vibration(start: u8, amplitude: u8, frequency: u8) -> TriggerEffectData {
        if start > 9 || amplitude == 0 || frequency == 0 {
            return off();
        }
        let amp = (amplitude.min(8) - 1) as u32 & 0x07;
        let (mut amps, mut active) = (0u32, 0u16);
        for zone in start..10 {
            amps |= amp << (3 * zone as u32);
            active |= 1 << zone;
        }
        let mut d = [0u8; 11];
        d[0] = 0x26;
        d[1..3].copy_from_slice(&active.to_le_bytes());
        d[3..7].copy_from_slice(&amps.to_le_bytes());
        d[9] = frequency;
        d
    }
}

/// Ce que l'on veut voir sur la manette (vibrations, lumières, gâchettes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputState {
    /// Moteur gauche (gros, basses fréquences).
    pub rumble_left: u8,
    /// Moteur droit (petit, hautes fréquences).
    pub rumble_right: u8,
    pub lightbar: [u8; 3],
    /// 5 bits, un par LED sous le pavé tactile (bit 0 = la plus à gauche).
    pub player_leds: u8,
    /// 0 = éteinte, 1 = allumée, 2 = clignote doucement.
    pub mute_led: u8,
    pub trigger_left: TriggerEffectData,
    pub trigger_right: TriggerEffectData,
}

impl Default for OutputState {
    fn default() -> Self {
        OutputState {
            rumble_left: 0,
            rumble_right: 0,
            lightbar: [0, 0, 64],
            player_leds: 0,
            mute_led: 0,
            trigger_left: trigger::off(),
            trigger_right: trigger::off(),
        }
    }
}

/// LED joueur : motifs de la PS5 pour les joueurs 1 à 5.
pub fn player_led_pattern(player: u32) -> u8 {
    match player {
        1 => 0b00100,
        2 => 0b01010,
        3 => 0b10101,
        4 => 0b11011,
        5.. => 0b11111,
        _ => 0,
    }
}

/// LED joueur utilisées comme jauge de batterie (1 à 5 LED allumées).
pub fn battery_led_pattern(percent: u8) -> u8 {
    let n = (percent as u32).div_ceil(20).clamp(1, 5);
    ((1u32 << n) - 1) as u8
}

mod flag {
    // Octet 0 du bloc commun.
    pub const COMPATIBLE_VIBRATION: u8 = 0x01;
    pub const HAPTICS_SELECT: u8 = 0x02;
    pub const RIGHT_TRIGGER: u8 = 0x04;
    pub const LEFT_TRIGGER: u8 = 0x08;
    // Octet 1.
    pub const MIC_MUTE_LED: u8 = 0x01;
    pub const LIGHTBAR: u8 = 0x04;
    pub const PLAYER_LEDS: u8 = 0x10;
    // Octet 38.
    pub const LIGHTBAR_SETUP: u8 = 0x02;
    pub const COMPATIBLE_VIBRATION2: u8 = 0x04;
}

/// Prépare le bloc commun (47 octets) du rapport de sortie.
/// `prev` = dernier état envoyé : seules les parties modifiées sont marquées valides
/// (les vibrations le sont toujours). `None` = tout envoyer.
fn output_common(prev: Option<&OutputState>, next: &OutputState, vibration_v2: bool) -> [u8; 47] {
    let mut c = [0u8; 47];
    c[0] = flag::HAPTICS_SELECT;
    if vibration_v2 {
        c[38] |= flag::COMPATIBLE_VIBRATION2;
    } else {
        c[0] |= flag::COMPATIBLE_VIBRATION;
    }
    c[2] = next.rumble_right;
    c[3] = next.rumble_left;

    if prev.is_none_or(|p| p.trigger_right != next.trigger_right) {
        c[0] |= flag::RIGHT_TRIGGER;
    }
    if prev.is_none_or(|p| p.trigger_left != next.trigger_left) {
        c[0] |= flag::LEFT_TRIGGER;
    }
    c[10..21].copy_from_slice(&next.trigger_right);
    c[21..32].copy_from_slice(&next.trigger_left);

    if prev.is_none_or(|p| p.mute_led != next.mute_led) {
        c[1] |= flag::MIC_MUTE_LED;
    }
    c[8] = next.mute_led.min(2);
    if prev.is_none_or(|p| p.lightbar != next.lightbar) {
        c[1] |= flag::LIGHTBAR;
    }
    c[44..47].copy_from_slice(&next.lightbar);
    if prev.is_none_or(|p| p.player_leds != next.player_leds) {
        c[1] |= flag::PLAYER_LEDS;
    }
    c[43] = next.player_leds & 0x1F;
    c
}

/// Bloc commun du tout premier rapport : reprend la main sur la barre lumineuse
/// (en Bluetooth la manette joue une animation et garde sa couleur sinon).
fn setup_common() -> [u8; 47] {
    let mut c = [0u8; 47];
    c[38] = flag::LIGHTBAR_SETUP;
    c[41] = 0x02; // éteint la barre en fondu : on la rallume ensuite avec nos couleurs
    c
}

/// Rapport de sortie prêt à envoyer avec hidapi.
pub enum OutputPacket {
    Usb([u8; USB_OUTPUT_LEN]),
    Bluetooth([u8; BT_OUTPUT_LEN]),
}

impl OutputPacket {
    pub fn bytes(&self) -> &[u8] {
        match self {
            OutputPacket::Usb(b) => b,
            OutputPacket::Bluetooth(b) => b,
        }
    }
}

fn wrap(common: &[u8; 47], link: Link, seq: u8) -> OutputPacket {
    match link {
        Link::Usb => {
            let mut r = [0u8; USB_OUTPUT_LEN];
            r[0] = 0x02;
            r[1..48].copy_from_slice(common);
            OutputPacket::Usb(r)
        }
        Link::Bluetooth => {
            let mut r = [0u8; BT_OUTPUT_LEN];
            r[0] = 0x31;
            r[1] = (seq & 0x0F) << 4;
            r[2] = 0x10;
            r[3..50].copy_from_slice(common);
            let crc = crc32(std::iter::once(0xA2u8).chain(r[..BT_OUTPUT_LEN - 4].iter().copied()));
            r[BT_OUTPUT_LEN - 4..].copy_from_slice(&crc.to_le_bytes());
            OutputPacket::Bluetooth(r)
        }
    }
}

/// Rapport de sortie normal (vibrations, lumières, gâchettes).
pub fn output_report(
    prev: Option<&OutputState>,
    next: &OutputState,
    link: Link,
    seq: u8,
    vibration_v2: bool,
) -> OutputPacket {
    wrap(&output_common(prev, next, vibration_v2), link, seq)
}

/// Premier rapport à envoyer après l'ouverture.
pub fn setup_report(link: Link, seq: u8) -> OutputPacket {
    wrap(&setup_common(), link, seq)
}

/// Rapport Bluetooth 0x31 qui ne modifie rien : fait passer la manette en rapports complets.
pub fn bt_neutral_output_report(seq: u8) -> [u8; BT_OUTPUT_LEN] {
    match wrap(&[0u8; 47], Link::Bluetooth, seq) {
        OutputPacket::Bluetooth(b) => b,
        OutputPacket::Usb(_) => unreachable!(),
    }
}

/// CRC-32 standard (polynôme 0xEDB88320), utilisé par les rapports Bluetooth.
pub fn crc32(bytes: impl IntoIterator<Item = u8>) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usb_report() -> [u8; 64] {
        let mut r = [0u8; 64];
        r[0] = 0x01;
        r[1] = 10; // LX
        r[2] = 20; // LY
        r[3] = 30; // RX
        r[4] = 40; // RY
        r[5] = 50; // L2
        r[6] = 60; // R2
        r[8] = 0x20 | 0x02; // Croix + croix directionnelle à droite
        r[9] = 0x01 | 0x20; // L1 + Options
        r[10] = 0x01; // PS
                      // Gyroscope (x, y, z) puis accéléromètre, petits-boutistes.
        r[1 + 15..1 + 21].copy_from_slice(&[0x10, 0x00, 0xF0, 0xFF, 0x00, 0x01]);
        r[1 + 21..1 + 27].copy_from_slice(&[0x00, 0x20, 0x00, 0xE0, 0x01, 0x00]);
        r[1 + 27..1 + 31].copy_from_slice(&3_000_000u32.to_le_bytes());
        // Doigt 1 posé (id 5) en x=1000, y=500 ; doigt 2 levé.
        r[1 + 32..1 + 36].copy_from_slice(&[0x05, 0xE8, 0x43, 0x1F]);
        r[1 + 36] = 0x80;
        r[1 + 52] = 0x17; // en charge, niveau 7
        r
    }

    #[test]
    fn usb_full_report() {
        let rep = parse_report(&usb_report(), Link::Usb).unwrap();
        assert_eq!(rep.kind, ReportKind::Full);
        let i = rep.input;
        assert_eq!((i.lx, i.ly, i.rx, i.ry, i.l2, i.r2), (10, 20, 30, 40, 50, 60));
        let expected = Button::Cross.mask()
            | Button::Right.mask()
            | Button::L1.mask()
            | Button::Options.mask()
            | Button::Ps.mask();
        assert_eq!(i.buttons, expected);
        assert!(i.pressed(Button::Cross) && !i.pressed(Button::Circle));
        assert_eq!(rep.battery, Some(Battery { percent: 75, power: Power::Charging }));
        let m = i.motion.unwrap();
        assert_eq!(m.gyro, [16, -16, 256]);
        assert_eq!(m.accel, [8192, -8192, 1]);
        assert_eq!(m.timestamp, 3_000_000);
        assert_eq!(i.touch[0], Touch { active: true, id: 5, x: 1000, y: 500 });
        assert!(!i.touch[1].active);
    }

    #[test]
    fn dpad_diagonals_press_two_directions() {
        let dir = |hat: u8| decode_buttons(hat, 0, 0);
        assert_eq!(dir(0), Button::Up.mask());
        assert_eq!(dir(1), Button::Up.mask() | Button::Right.mask());
        assert_eq!(dir(4), Button::Down.mask());
        assert_eq!(dir(7), Button::Up.mask() | Button::Left.mask());
        assert_eq!(dir(8), 0);
    }

    #[test]
    fn edge_extra_buttons() {
        let b = decode_buttons(8, 0, 0x10 | 0x80);
        assert_eq!(b, Button::FnLeft.mask() | Button::PaddleRight.mask());
    }

    #[test]
    fn bt_full_report_has_same_layout_shifted_by_one() {
        let usb = usb_report();
        let mut bt = [0u8; 78];
        bt[0] = 0x31;
        bt[1] = 0xA0;
        bt[2..65].copy_from_slice(&usb[1..64]);
        assert_eq!(parse_report(&bt, Link::Bluetooth), parse_report(&usb, Link::Usb));
    }

    #[test]
    fn bt_simple_report() {
        // Windows complète les rapports courts avec des zéros.
        let mut r = [0u8; 78];
        r[..10].copy_from_slice(&[0x01, 1, 2, 3, 4, 0x08 | 0x80, 0x02, 0x02, 200, 100]);
        let rep = parse_report(&r, Link::Bluetooth).unwrap();
        assert_eq!(rep.kind, ReportKind::Simple);
        assert_eq!(rep.battery, None);
        let i = rep.input;
        assert_eq!((i.lx, i.ly, i.rx, i.ry, i.l2, i.r2), (1, 2, 3, 4, 200, 100));
        assert_eq!(i.buttons, Button::Triangle.mask() | Button::R1.mask() | Button::Touchpad.mask());
        assert_eq!(i.motion, None);
    }

    #[test]
    fn rejects_unknown_or_short_reports() {
        assert_eq!(parse_report(&[], Link::Usb), None);
        assert_eq!(parse_report(&[0x01, 1, 2], Link::Usb), None);
        assert_eq!(parse_report(&[0x05; 64], Link::Usb), None);
        assert_eq!(parse_report(&[0x31; 40], Link::Bluetooth), None);
    }

    #[test]
    fn battery_levels() {
        assert_eq!(decode_battery(0x00), Battery { percent: 5, power: Power::Discharging });
        assert_eq!(decode_battery(0x0A), Battery { percent: 100, power: Power::Discharging });
        assert_eq!(decode_battery(0x13), Battery { percent: 35, power: Power::Charging });
        assert_eq!(decode_battery(0x2A), Battery { percent: 100, power: Power::Full });
        assert_eq!(decode_battery(0xF0).power, Power::Error);
    }

    #[test]
    fn button_keys_round_trip() {
        for (i, b) in Button::ALL.iter().enumerate() {
            assert_eq!(b.index(), i);
            assert_eq!(Button::from_key(b.key()), Some(*b));
            assert_eq!(Button::from_index(i), Some(*b));
        }
        assert_eq!(Button::from_index(BUTTON_COUNT), None);
    }

    #[test]
    fn calibration_from_feature_report() {
        let mut buf = [0u8; 41];
        buf[0] = 0x05;
        let mut put = |at: usize, v: i16| buf[at..at + 2].copy_from_slice(&v.to_le_bytes());
        put(1, 2); // biais tangage
        put(3, -3); // biais lacet
        put(5, 0); // biais roulis
        for (plus, minus) in [(7, 9), (11, 13), (15, 17)] {
            put(plus, 8_802);
            put(minus, -8_798);
        }
        put(19, 540);
        put(21, 540);
        for (i, (p, m)) in [(23, 25), (27, 29), (31, 33)].into_iter().enumerate() {
            put(p, 8_192 + i as i16 * 10);
            put(m, -8_192 + i as i16 * 10);
        }
        let cal = parse_calibration(&buf).unwrap();
        assert_eq!(cal.gyro_bias, [2.0, -3.0, 0.0]);
        // 1080 / 17600 ≈ 0.0614 °/s par unité (environ 16,3 unités par °/s).
        assert!((cal.gyro_scale[0] - 1080.0 / 17_600.0).abs() < 1e-6);
        assert_eq!(cal.accel_bias, [0.0, 10.0, 20.0]);
        let m = Motion { gyro: [165, -3, 0], accel: [8192, 10, 20], timestamp: 0 };
        let g = cal.gyro_dps(&m);
        assert!((g[0] - 10.0).abs() < 0.05 && g[1].abs() < 1e-6);
        let a = cal.accel_g(&m);
        assert!((a[0] - 1.0).abs() < 1e-3 && a[1].abs() < 1e-6);
        // Valeurs absurdes : refusées.
        assert_eq!(parse_calibration(&[0x05; 41][..10]), None);
        assert_eq!(parse_calibration(&[0u8; 41]), None);
    }

    #[test]
    fn mac_and_firmware() {
        let mut buf = [0u8; 20];
        buf[0] = 0x09;
        buf[1..7].copy_from_slice(&[0x66, 0x55, 0x44, 0x33, 0x22, 0x11]);
        let mac = parse_mac(&buf).unwrap();
        assert_eq!(format_mac(&mac), "11:22:33:44:55:66");
        assert_eq!(parse_mac(&[0x09, 0, 0, 0, 0, 0, 0]), None);
        let mut fw = [0u8; 64];
        fw[0] = 0x20;
        fw[44] = 0x24;
        fw[45] = 0x02;
        assert_eq!(parse_update_version(&fw), Some(0x0224));
        assert!(supports_vibration_v2(0x0224));
        assert!(!supports_vibration_v2(0x0110));
    }

    #[test]
    fn trigger_effects() {
        assert_eq!(trigger::off()[0], 0x05);
        let f = trigger::feedback(3, 8);
        assert_eq!(f[0], 0x21);
        assert_eq!(u16::from_le_bytes([f[1], f[2]]), 0b11_1111_1000);
        // Force 7 (=8-1) sur les zones 3 à 9.
        let forces = u32::from_le_bytes([f[3], f[4], f[5], f[6]]);
        assert_eq!(forces, (3..10).fold(0, |acc, z| acc | 7 << (3 * z)));
        let w = trigger::weapon(2, 5, 8);
        assert_eq!(&w[..4], &[0x25, 0b0010_0100, 0, 7]);
        let v = trigger::vibration(0, 4, 30);
        assert_eq!((v[0], v[9]), (0x26, 30));
        assert_eq!(trigger::feedback(0, 0), trigger::off());
    }

    #[test]
    fn output_report_marks_only_changed_parts() {
        let a = OutputState::default();
        let mut b = a;
        b.lightbar = [255, 0, 0];
        b.rumble_left = 200;
        let OutputPacket::Usb(r) = output_report(Some(&a), &b, Link::Usb, 0, false) else { panic!() };
        assert_eq!(r[0], 0x02);
        assert_eq!(r[1], flag::HAPTICS_SELECT | flag::COMPATIBLE_VIBRATION);
        assert_eq!(r[2], flag::LIGHTBAR);
        assert_eq!((r[3], r[4]), (0, 200));
        assert_eq!(&r[45..48], &[255, 0, 0]);
        // Premier envoi : tout est valide, gâchettes comprises.
        let OutputPacket::Usb(r) = output_report(None, &b, Link::Usb, 0, true) else { panic!() };
        assert_eq!(r[1], flag::HAPTICS_SELECT | flag::RIGHT_TRIGGER | flag::LEFT_TRIGGER);
        assert_eq!(r[2], flag::MIC_MUTE_LED | flag::LIGHTBAR | flag::PLAYER_LEDS);
        assert_eq!(r[1 + 38], flag::COMPATIBLE_VIBRATION2);
    }

    #[test]
    fn bluetooth_output_report_has_valid_crc() {
        let s = OutputState::default();
        let OutputPacket::Bluetooth(r) = output_report(None, &s, Link::Bluetooth, 3, false) else { panic!() };
        assert_eq!((r[0], r[1], r[2]), (0x31, 0x30, 0x10));
        let crc = crc32(std::iter::once(0xA2u8).chain(r[..74].iter().copied()));
        assert_eq!(u32::from_le_bytes([r[74], r[75], r[76], r[77]]), crc);
        let n = bt_neutral_output_report(1);
        assert!(n[3..74].iter().all(|&b| b == 0));
    }

    #[test]
    fn led_patterns() {
        assert_eq!(player_led_pattern(1), 0b00100);
        assert_eq!(player_led_pattern(0), 0);
        assert_eq!(battery_led_pattern(5), 0b00001);
        assert_eq!(battery_led_pattern(55), 0b00111);
        assert_eq!(battery_led_pattern(100), 0b11111);
    }

    #[test]
    fn crc32_matches_reference_value() {
        assert_eq!(crc32(*b"123456789"), 0xCBF4_3926);
    }
}
