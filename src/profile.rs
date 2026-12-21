//! Profils : tous les réglages d'une manette (sortie, boutons, sticks, gâchettes,
//! lumières, vibrations, pavé tactile, gyroscope), enregistrés en texte « clé = valeur ».
//!
//! Module sans API Windows, testé sur n'importe quel OS.

use crate::dualsense::{Button, BUTTON_COUNT};

/// Manette virtuelle présentée aux jeux.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutputKind {
    #[default]
    Xbox360,
    DualShock4,
    /// Pas de manette virtuelle : clavier et souris seulement.
    None,
}

/// Bouton d'une manette virtuelle (Xbox 360 ou DualShock 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadButton {
    A,
    B,
    X,
    Y,
    LB,
    RB,
    LT,
    RT,
    Back,
    Start,
    LS,
    RS,
    Guide,
    Up,
    Down,
    Left,
    Right,
    /// Clic du pavé tactile (sortie DualShock 4 seulement).
    Touchpad,
}

impl PadButton {
    pub const ALL: [PadButton; 18] = [
        PadButton::A,
        PadButton::B,
        PadButton::X,
        PadButton::Y,
        PadButton::LB,
        PadButton::RB,
        PadButton::LT,
        PadButton::RT,
        PadButton::Back,
        PadButton::Start,
        PadButton::LS,
        PadButton::RS,
        PadButton::Guide,
        PadButton::Up,
        PadButton::Down,
        PadButton::Left,
        PadButton::Right,
        PadButton::Touchpad,
    ];

    pub fn mask(self) -> u32 {
        1 << (self as u32)
    }

    pub fn key(self) -> &'static str {
        match self {
            PadButton::A => "a",
            PadButton::B => "b",
            PadButton::X => "x",
            PadButton::Y => "y",
            PadButton::LB => "lb",
            PadButton::RB => "rb",
            PadButton::LT => "lt",
            PadButton::RT => "rt",
            PadButton::Back => "back",
            PadButton::Start => "start",
            PadButton::LS => "ls",
            PadButton::RS => "rs",
            PadButton::Guide => "guide",
            PadButton::Up => "up",
            PadButton::Down => "down",
            PadButton::Left => "left",
            PadButton::Right => "right",
            PadButton::Touchpad => "touchpad",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PadButton::A => "A / Croix",
            PadButton::B => "B / Rond",
            PadButton::X => "X / Carré",
            PadButton::Y => "Y / Triangle",
            PadButton::LB => "LB / L1",
            PadButton::RB => "RB / R1",
            PadButton::LT => "LT / L2",
            PadButton::RT => "RT / R2",
            PadButton::Back => "Back / Share",
            PadButton::Start => "Start / Options",
            PadButton::LS => "Clic stick gauche",
            PadButton::RS => "Clic stick droit",
            PadButton::Guide => "Guide / PS",
            PadButton::Up => "Croix : haut",
            PadButton::Down => "Croix : bas",
            PadButton::Left => "Croix : gauche",
            PadButton::Right => "Croix : droite",
            PadButton::Touchpad => "Pavé tactile (DS4)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
    WheelUp,
    WheelDown,
}

impl MouseButton {
    pub const ALL: [MouseButton; 7] = [
        MouseButton::Left,
        MouseButton::Right,
        MouseButton::Middle,
        MouseButton::Back,
        MouseButton::Forward,
        MouseButton::WheelUp,
        MouseButton::WheelDown,
    ];

    pub fn key(self) -> &'static str {
        match self {
            MouseButton::Left => "left",
            MouseButton::Right => "right",
            MouseButton::Middle => "middle",
            MouseButton::Back => "back",
            MouseButton::Forward => "forward",
            MouseButton::WheelUp => "wheel_up",
            MouseButton::WheelDown => "wheel_down",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MouseButton::Left => "Clic gauche",
            MouseButton::Right => "Clic droit",
            MouseButton::Middle => "Clic molette",
            MouseButton::Back => "Bouton précédent",
            MouseButton::Forward => "Bouton suivant",
            MouseButton::WheelUp => "Molette vers le haut",
            MouseButton::WheelDown => "Molette vers le bas",
        }
    }
}

/// Actions qui ne sont ni un bouton de manette, ni le clavier, ni la souris.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    NextProfile,
    PrevProfile,
    DisconnectBluetooth,
    ToggleGyro,
    ToggleTouchpad,
}

impl Special {
    pub const ALL: [Special; 5] = [
        Special::NextProfile,
        Special::PrevProfile,
        Special::DisconnectBluetooth,
        Special::ToggleGyro,
        Special::ToggleTouchpad,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Special::NextProfile => "next_profile",
            Special::PrevProfile => "prev_profile",
            Special::DisconnectBluetooth => "disconnect",
            Special::ToggleGyro => "toggle_gyro",
            Special::ToggleTouchpad => "toggle_touchpad",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Special::NextProfile => "Profil suivant",
            Special::PrevProfile => "Profil précédent",
            Special::DisconnectBluetooth => "Déconnecter (Bluetooth)",
            Special::ToggleGyro => "Activer / couper le gyroscope",
            Special::ToggleTouchpad => "Activer / couper le pavé tactile",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    /// Correspondance standard (Croix = A, etc.).
    #[default]
    Default,
    Disabled,
    Pad(PadButton),
    /// Code de touche virtuelle Windows.
    Key(u16),
    Mouse(MouseButton),
    Special(Special),
    /// Joue la macro du profil.
    Macro,
}

impl Action {
    pub fn to_text(self) -> String {
        match self {
            Action::Default => "default".into(),
            Action::Disabled => "disabled".into(),
            Action::Pad(p) => format!("pad:{}", p.key()),
            Action::Key(vk) => format!("key:0x{vk:02X}"),
            Action::Mouse(m) => format!("mouse:{}", m.key()),
            Action::Special(s) => format!("special:{}", s.key()),
            Action::Macro => "macro".into(),
        }
    }

    pub fn from_text(text: &str) -> Option<Action> {
        let text = text.trim();
        match text {
            "default" => return Some(Action::Default),
            "disabled" => return Some(Action::Disabled),
            "macro" => return Some(Action::Macro),
            _ => {}
        }
        let (kind, value) = text.split_once(':')?;
        match kind {
            "pad" => PadButton::ALL.iter().find(|p| p.key() == value).map(|p| Action::Pad(*p)),
            "key" => {
                let v = value.trim_start_matches("0x").trim_start_matches("0X");
                u16::from_str_radix(v, 16).ok().filter(|&vk| vk > 0 && vk < 0xFF).map(Action::Key)
            }
            "mouse" => MouseButton::ALL.iter().find(|m| m.key() == value).map(|m| Action::Mouse(*m)),
            "special" => Special::ALL.iter().find(|s| s.key() == value).map(|s| Action::Special(*s)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Binding {
    pub action: Action,
    /// Tir automatique : l'action est répétée tant que le bouton est maintenu.
    pub turbo: bool,
}

/// Correspondance standard d'un bouton de la DualSense.
pub fn default_action(b: Button, output: OutputKind) -> Action {
    use Button::*;
    let pad = match b {
        Cross => PadButton::A,
        Circle => PadButton::B,
        Square => PadButton::X,
        Triangle => PadButton::Y,
        L1 => PadButton::LB,
        R1 => PadButton::RB,
        L2 => PadButton::LT,
        R2 => PadButton::RT,
        Create => PadButton::Back,
        Options => PadButton::Start,
        L3 => PadButton::LS,
        R3 => PadButton::RS,
        Ps => PadButton::Guide,
        Touchpad if output == OutputKind::DualShock4 => PadButton::Touchpad,
        Touchpad => PadButton::Back,
        Up => PadButton::Up,
        Down => PadButton::Down,
        Left => PadButton::Left,
        Right => PadButton::Right,
        // Le bouton micro ne sert à rien sur PC : il joue la macro du profil.
        Mute => return Action::Macro,
        FnLeft | FnRight | PaddleLeft | PaddleRight => return Action::Disabled,
    };
    Action::Pad(pad)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Curve {
    #[default]
    Linear,
    /// Courbe « précision améliorée » de DS4Windows : plus douce près du centre.
    Precision,
    Quadratic,
    Cubic,
    EaseOutQuad,
    EaseOutCubic,
}

impl Curve {
    pub const ALL: [Curve; 6] =
        [Curve::Linear, Curve::Precision, Curve::Quadratic, Curve::Cubic, Curve::EaseOutQuad, Curve::EaseOutCubic];

    pub fn key(self) -> &'static str {
        match self {
            Curve::Linear => "linear",
            Curve::Precision => "precision",
            Curve::Quadratic => "quadratic",
            Curve::Cubic => "cubic",
            Curve::EaseOutQuad => "ease_out_quad",
            Curve::EaseOutCubic => "ease_out_cubic",
        }
    }

    /// Applique la courbe à une valeur entre 0 et 1.
    pub fn apply(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Curve::Linear => x,
            Curve::Precision => {
                if x <= 0.4 {
                    0.8 * x
                } else if x <= 0.75 {
                    x - 0.08
                } else {
                    x * 1.32 - 0.32
                }
            }
            Curve::Quadratic => x * x,
            Curve::Cubic => x * x * x,
            Curve::EaseOutQuad => 1.0 - (1.0 - x) * (1.0 - x),
            Curve::EaseOutCubic => 1.0 - (1.0 - x).powi(3),
        }
    }
}

/// Où va un stick de la DualSense.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickOutput {
    LeftStick,
    RightStick,
    Mouse,
    /// Croix directionnelle de la manette virtuelle.
    Dpad,
    /// Quatre touches du clavier (ZQSD par défaut).
    Keys,
    Disabled,
}

impl StickOutput {
    pub const ALL: [StickOutput; 6] = [
        StickOutput::LeftStick,
        StickOutput::RightStick,
        StickOutput::Mouse,
        StickOutput::Dpad,
        StickOutput::Keys,
        StickOutput::Disabled,
    ];

    pub fn key(self) -> &'static str {
        match self {
            StickOutput::LeftStick => "left",
            StickOutput::RightStick => "right",
            StickOutput::Mouse => "mouse",
            StickOutput::Dpad => "dpad",
            StickOutput::Keys => "keys",
            StickOutput::Disabled => "disabled",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StickSettings {
    pub output: StickOutput,
    /// Zone morte radiale, 0..0.5.
    pub deadzone: f32,
    /// Valeur minimale envoyée dès que le stick sort de la zone morte (compense celle du jeu).
    pub anti_deadzone: f32,
    /// Au-delà, le stick est considéré à fond. 0.5..1.
    pub max_zone: f32,
    pub sensitivity: f32,
    pub curve: Curve,
    pub invert_x: bool,
    pub invert_y: bool,
    /// Vitesse du curseur à fond, en pixels par seconde.
    pub mouse_speed: f32,
    /// Touches haut, bas, gauche, droite.
    pub keys: [u16; 4],
}

impl StickSettings {
    fn new(output: StickOutput) -> Self {
        StickSettings {
            output,
            deadzone: 0.05,
            anti_deadzone: 0.0,
            max_zone: 1.0,
            sensitivity: 1.0,
            curve: Curve::Linear,
            invert_x: false,
            invert_y: false,
            mouse_speed: 1200.0,
            keys: [0x5A, 0x53, 0x51, 0x44], // Z, S, Q, D
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EffectKind {
    #[default]
    Off,
    /// Résistance continue.
    Resistance,
    /// Point dur qui cède, comme une détente.
    Weapon,
    Vibration,
}

impl EffectKind {
    pub const ALL: [EffectKind; 4] =
        [EffectKind::Off, EffectKind::Resistance, EffectKind::Weapon, EffectKind::Vibration];

    pub fn key(self) -> &'static str {
        match self {
            EffectKind::Off => "off",
            EffectKind::Resistance => "resistance",
            EffectKind::Weapon => "weapon",
            EffectKind::Vibration => "vibration",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TriggerEffect {
    pub kind: EffectKind,
    /// Position de départ, 0 (relâchée) .. 9 (à fond).
    pub start: u8,
    /// Fin du point dur (clic d'arme), 1..9.
    pub end: u8,
    /// Force ou amplitude, 1..8.
    pub strength: u8,
    /// Fréquence de la vibration en Hz.
    pub frequency: u8,
}

impl Default for TriggerEffect {
    fn default() -> Self {
        TriggerEffect { kind: EffectKind::Off, start: 2, end: 6, strength: 5, frequency: 30 }
    }
}

impl TriggerEffect {
    pub fn encode(&self) -> crate::dualsense::TriggerEffectData {
        use crate::dualsense::trigger;
        match self.kind {
            EffectKind::Off => trigger::off(),
            EffectKind::Resistance => trigger::feedback(self.start.min(9), self.strength),
            EffectKind::Weapon => trigger::weapon(self.start, self.end, self.strength),
            EffectKind::Vibration => trigger::vibration(self.start.min(9), self.strength, self.frequency),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TriggerSettings {
    pub deadzone: f32,
    pub anti_deadzone: f32,
    pub max_zone: f32,
    pub sensitivity: f32,
    pub curve: Curve,
    pub effect: TriggerEffect,
}

impl Default for TriggerSettings {
    fn default() -> Self {
        TriggerSettings {
            deadzone: 0.0,
            anti_deadzone: 0.0,
            max_zone: 1.0,
            sensitivity: 1.0,
            curve: Curve::Linear,
            effect: TriggerEffect::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LightMode {
    #[default]
    Fixed,
    /// Dégradé entre la couleur « batterie faible » et la couleur principale.
    Battery,
    Rainbow,
    /// La couleur principale s'allume et s'éteint doucement.
    Breathing,
    /// Passe doucement de la couleur principale à la deuxième couleur, et retour.
    Gradient,
    /// Clignote vite entre la couleur principale et la deuxième couleur.
    Strobe,
    Off,
}

impl LightMode {
    pub const ALL: [LightMode; 7] = [
        LightMode::Fixed,
        LightMode::Battery,
        LightMode::Rainbow,
        LightMode::Breathing,
        LightMode::Gradient,
        LightMode::Strobe,
        LightMode::Off,
    ];

    pub fn key(self) -> &'static str {
        match self {
            LightMode::Fixed => "fixed",
            LightMode::Battery => "battery",
            LightMode::Rainbow => "rainbow",
            LightMode::Breathing => "breathing",
            LightMode::Gradient => "gradient",
            LightMode::Strobe => "strobe",
            LightMode::Off => "off",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayerLeds {
    /// Numéro du joueur donné par Windows (1 à 4).
    #[default]
    Player,
    /// Jauge de batterie (1 à 5 LED).
    Battery,
    Off,
}

impl PlayerLeds {
    pub const ALL: [PlayerLeds; 3] = [PlayerLeds::Player, PlayerLeds::Battery, PlayerLeds::Off];

    pub fn key(self) -> &'static str {
        match self {
            PlayerLeds::Player => "player",
            PlayerLeds::Battery => "battery",
            PlayerLeds::Off => "off",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MuteLed {
    #[default]
    Off,
    On,
    Pulse,
}

impl MuteLed {
    pub const ALL: [MuteLed; 3] = [MuteLed::Off, MuteLed::On, MuteLed::Pulse];

    pub fn key(self) -> &'static str {
        match self {
            MuteLed::Off => "off",
            MuteLed::On => "on",
            MuteLed::Pulse => "pulse",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightSettings {
    pub mode: LightMode,
    pub color: [u8; 3],
    pub low_color: [u8; 3],
    /// Deuxième couleur des effets Dégradé et Stroboscope.
    pub color2: [u8; 3],
    /// 0..100 %.
    pub brightness: u8,
    /// Durée d'un cycle des effets (arc-en-ciel, respiration, dégradé, stroboscope), en secondes.
    pub rainbow_seconds: f32,
    /// Clignote en rouge quand la batterie est faible.
    pub flash_low_battery: bool,
    /// En sortie DualShock 4, le jeu peut changer la couleur.
    pub game_color: bool,
    pub player_leds: PlayerLeds,
    pub mute_led: MuteLed,
}

impl Default for LightSettings {
    fn default() -> Self {
        LightSettings {
            mode: LightMode::Fixed,
            color: [0x00, 0x50, 0xFF],
            low_color: [0xFF, 0x20, 0x00],
            color2: [0xFF, 0x00, 0xA0],
            brightness: 100,
            rainbow_seconds: 6.0,
            flash_low_battery: true,
            game_color: true,
            player_leds: PlayerLeds::Player,
            mute_led: MuteLed::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RumbleSettings {
    pub enabled: bool,
    /// Puissance en %, jusqu'à 200 %.
    pub strength: u8,
}

impl Default for RumbleSettings {
    fn default() -> Self {
        RumbleSettings { enabled: true, strength: 100 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TouchMode {
    #[default]
    Disabled,
    Mouse,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchSettings {
    pub mode: TouchMode,
    pub sensitivity: f32,
    /// Toucher brièvement = clic (deux doigts = clic droit).
    pub tap_click: bool,
    pub two_finger_scroll: bool,
    pub scroll_speed: f32,
    pub invert_scroll: bool,
}

impl Default for TouchSettings {
    fn default() -> Self {
        TouchSettings {
            mode: TouchMode::Disabled,
            sensitivity: 1.0,
            tap_click: true,
            two_finger_scroll: true,
            scroll_speed: 1.0,
            invert_scroll: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GyroMode {
    #[default]
    Disabled,
    Mouse,
    LeftStick,
    RightStick,
}

impl GyroMode {
    pub const ALL: [GyroMode; 4] = [GyroMode::Disabled, GyroMode::Mouse, GyroMode::LeftStick, GyroMode::RightStick];

    pub fn key(self) -> &'static str {
        match self {
            GyroMode::Disabled => "disabled",
            GyroMode::Mouse => "mouse",
            GyroMode::LeftStick => "left_stick",
            GyroMode::RightStick => "right_stick",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GyroActivation {
    #[default]
    Always,
    /// Actif tant que le bouton choisi est maintenu.
    Hold,
    /// Chaque appui sur le bouton active ou coupe le gyroscope.
    Toggle,
    /// Actif sauf quand le bouton est maintenu (pour recentrer).
    HoldToPause,
}

impl GyroActivation {
    pub const ALL: [GyroActivation; 4] =
        [GyroActivation::Always, GyroActivation::Hold, GyroActivation::Toggle, GyroActivation::HoldToPause];

    pub fn key(self) -> &'static str {
        match self {
            GyroActivation::Always => "always",
            GyroActivation::Hold => "hold",
            GyroActivation::Toggle => "toggle",
            GyroActivation::HoldToPause => "hold_to_pause",
        }
    }
}

/// Ce qui active le gyroscope : un bouton, ou un doigt posé sur le pavé tactile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GyroTrigger {
    Button(Button),
    Touch,
}

impl GyroTrigger {
    pub fn key(self) -> &'static str {
        match self {
            GyroTrigger::Button(b) => b.key(),
            GyroTrigger::Touch => "touch",
        }
    }

    pub fn from_key(key: &str) -> Option<GyroTrigger> {
        if key == "touch" {
            Some(GyroTrigger::Touch)
        } else {
            Button::from_key(key).map(GyroTrigger::Button)
        }
    }
}

/// Axe de rotation qui déplace horizontalement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GyroAxis {
    /// Tourner la manette à plat (comme un volant posé).
    #[default]
    Yaw,
    /// Incliner la manette sur le côté.
    Roll,
    Both,
}

impl GyroAxis {
    pub const ALL: [GyroAxis; 3] = [GyroAxis::Yaw, GyroAxis::Roll, GyroAxis::Both];

    pub fn key(self) -> &'static str {
        match self {
            GyroAxis::Yaw => "yaw",
            GyroAxis::Roll => "roll",
            GyroAxis::Both => "both",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GyroSettings {
    pub mode: GyroMode,
    pub activation: GyroActivation,
    pub trigger: GyroTrigger,
    pub sens_x: f32,
    pub sens_y: f32,
    pub invert_x: bool,
    pub invert_y: bool,
    pub axis: GyroAxis,
    /// 0 = aucun lissage, 1 = très lissé (petits mouvements seulement).
    pub smoothing: f32,
    /// En dessous (°/s), le mouvement est ignoré.
    pub deadzone: f32,
    /// Mode stick : vitesse de rotation (°/s) qui met le stick à fond.
    pub stick_range: f32,
    pub stick_anti_deadzone: f32,
}

impl Default for GyroSettings {
    fn default() -> Self {
        GyroSettings {
            mode: GyroMode::Disabled,
            activation: GyroActivation::Always,
            trigger: GyroTrigger::Button(Button::R1),
            sens_x: 1.0,
            sens_y: 1.0,
            invert_x: false,
            invert_y: false,
            axis: GyroAxis::Yaw,
            smoothing: 0.3,
            deadzone: 0.5,
            stick_range: 120.0,
            stick_anti_deadzone: 0.15,
        }
    }
}

/// Comment le bouton de la macro la déclenche.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MacroMode {
    /// Un appui la joue une fois.
    #[default]
    Once,
    /// Jouée en boucle tant que le bouton est maintenu.
    WhileHeld,
    /// Un appui lance la boucle, un autre l'arrête.
    Toggle,
}

impl MacroMode {
    pub const ALL: [MacroMode; 3] = [MacroMode::Once, MacroMode::WhileHeld, MacroMode::Toggle];

    pub fn key(self) -> &'static str {
        match self {
            MacroMode::Once => "once",
            MacroMode::WhileHeld => "hold",
            MacroMode::Toggle => "toggle",
        }
    }
}

/// Une étape de macro : une entrée maintenue `hold_ms`, puis une pause de `gap_ms`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacroStep {
    /// Bouton de manette, touche ou bouton de souris.
    pub action: Action,
    pub hold_ms: u32,
    pub gap_ms: u32,
    /// Commence en même temps que l'étape précédente (combinaisons).
    pub with_previous: bool,
}

impl MacroStep {
    pub const MAX_MS: u32 = 10_000;

    #[cfg(test)]
    pub fn new(action: Action) -> Self {
        MacroStep { action, hold_ms: 80, gap_ms: 60, with_previous: false }
    }

    pub fn to_text(self) -> String {
        format!("{}|{}|{}|{}", self.action.to_text(), self.hold_ms, self.gap_ms, self.with_previous as u8)
    }

    pub fn from_text(text: &str) -> Option<MacroStep> {
        let mut it = text.split('|');
        let action = Action::from_text(it.next()?)?;
        if !matches!(action, Action::Pad(_) | Action::Key(_) | Action::Mouse(_)) {
            return None;
        }
        let ms = |v: Option<&str>| v.and_then(|v| v.trim().parse::<u32>().ok()).map(|v| v.min(Self::MAX_MS));
        let hold_ms = ms(it.next())?;
        let gap_ms = ms(it.next()).unwrap_or(0);
        let with_previous = it.next().is_some_and(|v| parse_flag(v.trim()));
        Some(MacroStep { action, hold_ms, gap_ms, with_previous })
    }
}

/// La macro d'un profil.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Macro {
    pub mode: MacroMode,
    pub steps: Vec<MacroStep>,
}

impl Macro {
    pub const MAX_STEPS: usize = 64;

    /// Début et fin (ms) de chaque étape, et durée totale d'un passage.
    pub fn timeline(&self) -> (Vec<(u32, u32)>, u32) {
        let mut spans = Vec::with_capacity(self.steps.len());
        let mut cursor = 0u32;
        let mut prev_start = 0u32;
        let mut total = 0u32;
        for step in &self.steps {
            let start = if step.with_previous { prev_start } else { cursor };
            let end = start + step.hold_ms;
            spans.push((start, end));
            prev_start = start;
            cursor = cursor.max(end + step.gap_ms);
            total = total.max(cursor);
        }
        (spans, total)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub output: OutputKind,
    pub bindings: [Binding; BUTTON_COUNT],
    pub left_stick: StickSettings,
    pub right_stick: StickSettings,
    pub l2: TriggerSettings,
    pub r2: TriggerSettings,
    pub light: LightSettings,
    pub rumble: RumbleSettings,
    pub touch: TouchSettings,
    pub gyro: GyroSettings,
    pub macro_seq: Macro,
}

impl Default for Profile {
    fn default() -> Self {
        let mut right = StickSettings::new(StickOutput::RightStick);
        right.keys = [0x26, 0x28, 0x25, 0x27]; // flèches
        Profile {
            output: OutputKind::Xbox360,
            bindings: [Binding::default(); BUTTON_COUNT],
            left_stick: StickSettings::new(StickOutput::LeftStick),
            right_stick: right,
            l2: TriggerSettings::default(),
            r2: TriggerSettings::default(),
            light: LightSettings::default(),
            rumble: RumbleSettings::default(),
            touch: TouchSettings::default(),
            gyro: GyroSettings::default(),
            macro_seq: Macro::default(),
        }
    }
}

impl Profile {
    pub fn binding(&self, b: Button) -> Binding {
        self.bindings[b.index()]
    }

    /// Action réelle d'un bouton (« par défaut » remplacé par la correspondance standard).
    pub fn resolved_action(&self, b: Button) -> Action {
        match self.bindings[b.index()].action {
            Action::Default => default_action(b, self.output),
            other => other,
        }
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let mut put = |k: &str, v: String| {
            out.push_str(k);
            out.push_str(" = ");
            out.push_str(&v);
            out.push('\n');
        };
        put("version", "1".into());
        put(
            "output",
            match self.output {
                OutputKind::Xbox360 => "xbox360",
                OutputKind::DualShock4 => "ds4",
                OutputKind::None => "none",
            }
            .into(),
        );
        for b in Button::ALL {
            let binding = self.binding(b);
            if binding.action != Action::Default {
                put(&format!("bind.{}", b.key()), binding.action.to_text());
            }
            if binding.turbo {
                put(&format!("turbo.{}", b.key()), "1".into());
            }
        }
        for (prefix, s) in [("ls", &self.left_stick), ("rs", &self.right_stick)] {
            put(&format!("{prefix}.output"), s.output.key().into());
            put(&format!("{prefix}.deadzone"), num(s.deadzone));
            put(&format!("{prefix}.anti_deadzone"), num(s.anti_deadzone));
            put(&format!("{prefix}.max_zone"), num(s.max_zone));
            put(&format!("{prefix}.sensitivity"), num(s.sensitivity));
            put(&format!("{prefix}.curve"), s.curve.key().into());
            put(&format!("{prefix}.invert_x"), flag(s.invert_x));
            put(&format!("{prefix}.invert_y"), flag(s.invert_y));
            put(&format!("{prefix}.mouse_speed"), num(s.mouse_speed));
            put(&format!("{prefix}.keys"), s.keys.iter().map(|k| format!("0x{k:02X}")).collect::<Vec<_>>().join(","));
        }
        for (prefix, t) in [("l2", &self.l2), ("r2", &self.r2)] {
            put(&format!("{prefix}.deadzone"), num(t.deadzone));
            put(&format!("{prefix}.anti_deadzone"), num(t.anti_deadzone));
            put(&format!("{prefix}.max_zone"), num(t.max_zone));
            put(&format!("{prefix}.sensitivity"), num(t.sensitivity));
            put(&format!("{prefix}.curve"), t.curve.key().into());
            put(&format!("{prefix}.effect"), t.effect.kind.key().into());
            put(&format!("{prefix}.effect_start"), t.effect.start.to_string());
            put(&format!("{prefix}.effect_end"), t.effect.end.to_string());
            put(&format!("{prefix}.effect_strength"), t.effect.strength.to_string());
            put(&format!("{prefix}.effect_frequency"), t.effect.frequency.to_string());
        }
        let l = &self.light;
        put("light.mode", l.mode.key().into());
        put("light.color", color_text(l.color));
        put("light.low_color", color_text(l.low_color));
        put("light.color2", color_text(l.color2));
        put("light.brightness", l.brightness.to_string());
        put("light.rainbow_seconds", num(l.rainbow_seconds));
        put("light.flash_low_battery", flag(l.flash_low_battery));
        put("light.game_color", flag(l.game_color));
        put("light.player_leds", l.player_leds.key().into());
        put("light.mute_led", l.mute_led.key().into());
        put("rumble.enabled", flag(self.rumble.enabled));
        put("rumble.strength", self.rumble.strength.to_string());
        let t = &self.touch;
        put(
            "touch.mode",
            match t.mode {
                TouchMode::Disabled => "disabled",
                TouchMode::Mouse => "mouse",
            }
            .into(),
        );
        put("touch.sensitivity", num(t.sensitivity));
        put("touch.tap_click", flag(t.tap_click));
        put("touch.two_finger_scroll", flag(t.two_finger_scroll));
        put("touch.scroll_speed", num(t.scroll_speed));
        put("touch.invert_scroll", flag(t.invert_scroll));
        let g = &self.gyro;
        put("gyro.mode", g.mode.key().into());
        put("gyro.activation", g.activation.key().into());
        put("gyro.trigger", g.trigger.key().into());
        put("gyro.sens_x", num(g.sens_x));
        put("gyro.sens_y", num(g.sens_y));
        put("gyro.invert_x", flag(g.invert_x));
        put("gyro.invert_y", flag(g.invert_y));
        put("gyro.axis", g.axis.key().into());
        put("gyro.smoothing", num(g.smoothing));
        put("gyro.deadzone", num(g.deadzone));
        put("gyro.stick_range", num(g.stick_range));
        put("gyro.stick_anti_deadzone", num(g.stick_anti_deadzone));
        put("macro.mode", self.macro_seq.mode.key().into());
        for step in &self.macro_seq.steps {
            put("macro.step", step.to_text());
        }
        out
    }

    /// Lecture tolérante : une ligne inconnue ou une valeur invalide garde la valeur par défaut.
    pub fn from_text(text: &str) -> Profile {
        let mut p = Profile::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            p.apply(key.trim(), value.trim());
        }
        p
    }

    fn apply(&mut self, key: &str, value: &str) {
        if key == "output" {
            self.output = match value {
                "ds4" => OutputKind::DualShock4,
                "none" => OutputKind::None,
                _ => OutputKind::Xbox360,
            };
            return;
        }
        let Some((section, field)) = key.split_once('.') else { return };
        match section {
            "bind" => {
                if let (Some(b), Some(a)) = (Button::from_key(field), Action::from_text(value)) {
                    self.bindings[b.index()].action = a;
                }
            }
            "macro" => match field {
                "mode" => set_enum(&mut self.macro_seq.mode, &MacroMode::ALL, value, MacroMode::key),
                "step" if self.macro_seq.steps.len() < Macro::MAX_STEPS => {
                    if let Some(step) = MacroStep::from_text(value) {
                        self.macro_seq.steps.push(step);
                    }
                }
                _ => {}
            },
            "turbo" => {
                if let Some(b) = Button::from_key(field) {
                    self.bindings[b.index()].turbo = parse_flag(value);
                }
            }
            "ls" | "rs" => {
                let s = if section == "ls" { &mut self.left_stick } else { &mut self.right_stick };
                match field {
                    "output" => set_enum(&mut s.output, &StickOutput::ALL, value, StickOutput::key),
                    "deadzone" => set_num(&mut s.deadzone, value, 0.0, 0.9),
                    "anti_deadzone" => set_num(&mut s.anti_deadzone, value, 0.0, 0.9),
                    "max_zone" => set_num(&mut s.max_zone, value, 0.1, 1.0),
                    "sensitivity" => set_num(&mut s.sensitivity, value, 0.1, 5.0),
                    "curve" => set_enum(&mut s.curve, &Curve::ALL, value, Curve::key),
                    "invert_x" => s.invert_x = parse_flag(value),
                    "invert_y" => s.invert_y = parse_flag(value),
                    "mouse_speed" => set_num(&mut s.mouse_speed, value, 50.0, 10_000.0),
                    "keys" => {
                        let keys: Vec<u16> = value
                            .split(',')
                            .filter_map(|k| Action::from_text(&format!("key:{}", k.trim())))
                            .filter_map(|a| if let Action::Key(vk) = a { Some(vk) } else { None })
                            .collect();
                        if let Ok(keys) = <[u16; 4]>::try_from(keys) {
                            s.keys = keys;
                        }
                    }
                    _ => {}
                }
            }
            "l2" | "r2" => {
                let t = if section == "l2" { &mut self.l2 } else { &mut self.r2 };
                match field {
                    "deadzone" => set_num(&mut t.deadzone, value, 0.0, 0.9),
                    "anti_deadzone" => set_num(&mut t.anti_deadzone, value, 0.0, 0.9),
                    "max_zone" => set_num(&mut t.max_zone, value, 0.1, 1.0),
                    "sensitivity" => set_num(&mut t.sensitivity, value, 0.1, 5.0),
                    "curve" => set_enum(&mut t.curve, &Curve::ALL, value, Curve::key),
                    "effect" => set_enum(&mut t.effect.kind, &EffectKind::ALL, value, EffectKind::key),
                    "effect_start" => set_u8(&mut t.effect.start, value, 0, 9),
                    "effect_end" => set_u8(&mut t.effect.end, value, 1, 9),
                    "effect_strength" => set_u8(&mut t.effect.strength, value, 1, 8),
                    "effect_frequency" => set_u8(&mut t.effect.frequency, value, 1, 255),
                    _ => {}
                }
            }
            "light" => {
                let l = &mut self.light;
                match field {
                    "mode" => set_enum(&mut l.mode, &LightMode::ALL, value, LightMode::key),
                    "color" => {
                        if let Some(c) = parse_color(value) {
                            l.color = c
                        }
                    }
                    "low_color" => {
                        if let Some(c) = parse_color(value) {
                            l.low_color = c
                        }
                    }
                    "color2" => {
                        if let Some(c) = parse_color(value) {
                            l.color2 = c
                        }
                    }
                    "brightness" => set_u8(&mut l.brightness, value, 0, 100),
                    "rainbow_seconds" => set_num(&mut l.rainbow_seconds, value, 0.2, 120.0),
                    "flash_low_battery" => l.flash_low_battery = parse_flag(value),
                    "game_color" => l.game_color = parse_flag(value),
                    "player_leds" => set_enum(&mut l.player_leds, &PlayerLeds::ALL, value, PlayerLeds::key),
                    "mute_led" => set_enum(&mut l.mute_led, &MuteLed::ALL, value, MuteLed::key),
                    _ => {}
                }
            }
            "rumble" => match field {
                "enabled" => self.rumble.enabled = parse_flag(value),
                "strength" => set_u8(&mut self.rumble.strength, value, 0, 200),
                _ => {}
            },
            "touch" => {
                let t = &mut self.touch;
                match field {
                    "mode" => t.mode = if value == "mouse" { TouchMode::Mouse } else { TouchMode::Disabled },
                    "sensitivity" => set_num(&mut t.sensitivity, value, 0.05, 10.0),
                    "tap_click" => t.tap_click = parse_flag(value),
                    "two_finger_scroll" => t.two_finger_scroll = parse_flag(value),
                    "scroll_speed" => set_num(&mut t.scroll_speed, value, 0.1, 10.0),
                    "invert_scroll" => t.invert_scroll = parse_flag(value),
                    _ => {}
                }
            }
            "gyro" => {
                let g = &mut self.gyro;
                match field {
                    "mode" => set_enum(&mut g.mode, &GyroMode::ALL, value, GyroMode::key),
                    "activation" => set_enum(&mut g.activation, &GyroActivation::ALL, value, GyroActivation::key),
                    "trigger" => {
                        if let Some(t) = GyroTrigger::from_key(value) {
                            g.trigger = t
                        }
                    }
                    "sens_x" => set_num(&mut g.sens_x, value, 0.01, 20.0),
                    "sens_y" => set_num(&mut g.sens_y, value, 0.01, 20.0),
                    "invert_x" => g.invert_x = parse_flag(value),
                    "invert_y" => g.invert_y = parse_flag(value),
                    "axis" => set_enum(&mut g.axis, &GyroAxis::ALL, value, GyroAxis::key),
                    "smoothing" => set_num(&mut g.smoothing, value, 0.0, 1.0),
                    "deadzone" => set_num(&mut g.deadzone, value, 0.0, 20.0),
                    "stick_range" => set_num(&mut g.stick_range, value, 10.0, 2000.0),
                    "stick_anti_deadzone" => set_num(&mut g.stick_anti_deadzone, value, 0.0, 0.9),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

fn num(v: f32) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" {
        "0".into()
    } else {
        s.to_string()
    }
}

fn flag(v: bool) -> String {
    (if v { "1" } else { "0" }).into()
}

fn parse_flag(v: &str) -> bool {
    matches!(v, "1" | "true" | "yes" | "on")
}

fn set_num(target: &mut f32, value: &str, min: f32, max: f32) {
    if let Ok(v) = value.replace(',', ".").parse::<f32>() {
        if v.is_finite() {
            *target = v.clamp(min, max);
        }
    }
}

fn set_u8(target: &mut u8, value: &str, min: u8, max: u8) {
    if let Ok(v) = value.parse::<i64>() {
        *target = v.clamp(min as i64, max as i64) as u8;
    }
}

fn set_enum<T: Copy>(target: &mut T, all: &[T], value: &str, key: fn(T) -> &'static str) {
    if let Some(v) = all.iter().copied().find(|v| key(*v) == value) {
        *target = v;
    }
}

/// Ambiance lumineuse prête à l'emploi : effet, couleurs, vitesse et luminosité.
#[derive(Clone, Debug, PartialEq)]
pub struct LightPreset {
    pub name: String,
    pub mode: LightMode,
    pub color: [u8; 3],
    pub color2: [u8; 3],
    pub seconds: f32,
    pub brightness: u8,
}

impl LightPreset {
    fn new(name: &str, mode: LightMode, color: u32, color2: u32, seconds: f32) -> LightPreset {
        let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
        LightPreset { name: name.into(), mode, color: rgb(color), color2: rgb(color2), seconds, brightness: 100 }
    }

    /// Ambiances fournies avec DS4Rust.
    pub fn builtin() -> Vec<LightPreset> {
        use LightMode::*;
        vec![
            LightPreset::new("Bleu PlayStation", Fixed, 0x0050FF, 0x0050FF, 6.0),
            LightPreset::new("Néon", Gradient, 0x00E5FF, 0xFF00C8, 4.0),
            LightPreset::new("Feu", Gradient, 0xFF1800, 0xFF8C00, 1.5),
            LightPreset::new("Océan", Gradient, 0x0030FF, 0x00D0B0, 6.0),
            LightPreset::new("Coucher de soleil", Gradient, 0xFF4800, 0xA000FF, 8.0),
            LightPreset::new("Forêt", Breathing, 0x10C040, 0x10C040, 5.0),
            LightPreset::new("Sakura", Breathing, 0xFF6EB4, 0xFF6EB4, 4.0),
            LightPreset::new("Matrix", Breathing, 0x00FF30, 0x00FF30, 2.0),
            LightPreset::new("Police", Strobe, 0xFF0000, 0x0020FF, 0.6),
            LightPreset::new("Arc-en-ciel", Rainbow, 0xFF0000, 0x0000FF, 6.0),
            LightPreset::new("Glace", Fixed, 0x9FE6FF, 0x9FE6FF, 6.0),
            LightPreset::new("Or", Fixed, 0xFFAA00, 0xFFAA00, 6.0),
        ]
    }

    /// Ambiance tirée des réglages actuels d'un profil.
    pub fn from_light(name: &str, l: &LightSettings) -> LightPreset {
        LightPreset {
            name: name.into(),
            mode: l.mode,
            color: l.color,
            color2: l.color2,
            seconds: l.rainbow_seconds,
            brightness: l.brightness,
        }
    }

    /// Applique l'ambiance (les autres réglages de lumière ne changent pas).
    pub fn apply(&self, l: &mut LightSettings) {
        l.mode = self.mode;
        l.color = self.color;
        l.color2 = self.color2;
        l.rainbow_seconds = self.seconds;
        l.brightness = self.brightness;
    }

    /// `nom|effet|#RRGGBB|#RRGGBB|secondes|luminosité`
    pub fn to_text(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}",
            self.name.replace('|', " "),
            self.mode.key(),
            color_text(self.color),
            color_text(self.color2),
            self.seconds,
            self.brightness
        )
    }

    pub fn from_text(text: &str) -> Option<LightPreset> {
        let mut parts = text.split('|').map(str::trim);
        let name = parts.next().filter(|n| !n.is_empty())?;
        let mode_key = parts.next()?;
        let mode = *LightMode::ALL.iter().find(|m| m.key() == mode_key)?;
        let color = parse_color(parts.next()?)?;
        let color2 = parse_color(parts.next()?)?;
        let seconds = parts.next()?.parse::<f32>().ok().filter(|s| s.is_finite())?.clamp(0.2, 120.0);
        let brightness = parts.next()?.parse::<u8>().ok()?.min(100);
        Some(LightPreset { name: name.chars().take(40).collect(), mode, color, color2, seconds, brightness })
    }
}

pub fn color_text(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

pub fn parse_color(v: &str) -> Option<[u8; 3]> {
    let hex = v.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// Nom de fichier sûr pour un nom de profil (caractères interdits par Windows retirés).
pub fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control())
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.').trim();
    let mut out: String = trimmed.chars().take(40).collect();
    let upper = out.to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "LPT1", "LPT2", "LPT3"];
    if reserved.contains(&upper.as_str()) {
        out.push('_');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_profile_round_trips() {
        let p = Profile::default();
        assert_eq!(Profile::from_text(&p.to_text()), p);
    }

    #[test]
    fn custom_profile_round_trips() {
        let mut p = Profile { output: OutputKind::DualShock4, ..Profile::default() };
        p.bindings[Button::Cross.index()] = Binding { action: Action::Key(0x20), turbo: true };
        p.bindings[Button::Mute.index()].action = Action::Mouse(MouseButton::WheelUp);
        p.bindings[Button::Ps.index()].action = Action::Special(Special::NextProfile);
        p.bindings[Button::Up.index()].action = Action::Pad(PadButton::Y);
        p.bindings[Button::Options.index()].action = Action::Disabled;
        p.left_stick.deadzone = 0.125;
        p.left_stick.curve = Curve::Precision;
        p.left_stick.output = StickOutput::Keys;
        p.right_stick.output = StickOutput::Mouse;
        p.right_stick.invert_y = true;
        p.r2.effect = TriggerEffect { kind: EffectKind::Weapon, start: 3, end: 6, strength: 8, frequency: 30 };
        p.light.mode = LightMode::Rainbow;
        p.light.color = [1, 2, 3];
        p.light.mute_led = MuteLed::Pulse;
        p.rumble.strength = 150;
        p.touch.mode = TouchMode::Mouse;
        p.gyro.mode = GyroMode::RightStick;
        p.gyro.trigger = GyroTrigger::Touch;
        p.gyro.activation = GyroActivation::Toggle;
        p.gyro.axis = GyroAxis::Roll;
        p.macro_seq.mode = MacroMode::Toggle;
        p.macro_seq.steps.push(MacroStep::new(Action::Pad(PadButton::Down)));
        p.macro_seq.steps.push(MacroStep { action: Action::Key(0x41), hold_ms: 120, gap_ms: 0, with_previous: true });
        p.macro_seq.steps.push(MacroStep::new(Action::Mouse(MouseButton::Left)));
        assert_eq!(Profile::from_text(&p.to_text()), p);
    }

    #[test]
    fn macro_steps() {
        assert_eq!(
            MacroStep::from_text("pad:a|100|50|0"),
            Some(MacroStep::new(Action::Pad(PadButton::A))).map(|mut s| {
                s.hold_ms = 100;
                s.gap_ms = 50;
                s
            })
        );
        // Seules les entrées simples sont acceptées, et les durées sont bornées.
        assert_eq!(MacroStep::from_text("special:toggle_gyro|100|0|0"), None);
        assert_eq!(MacroStep::from_text("macro|100|0|0"), None);
        assert_eq!(MacroStep::from_text("pad:a|999999|0|0").map(|s| s.hold_ms), Some(MacroStep::MAX_MS));
        assert_eq!(MacroStep::from_text("pad:a"), None);

        let step = |hold, gap, with_previous| MacroStep {
            action: Action::Pad(PadButton::A),
            hold_ms: hold,
            gap_ms: gap,
            with_previous,
        };
        let m =
            Macro { mode: MacroMode::Once, steps: vec![step(100, 50, false), step(80, 0, true), step(40, 10, false)] };
        // La deuxième étape démarre avec la première ; la troisième après la plus longue des deux.
        assert_eq!(m.timeline(), (vec![(0, 100), (0, 80), (150, 190)], 200));
        assert_eq!(Macro::default().timeline(), (vec![], 0));
    }

    #[test]
    fn tolerant_reader() {
        let text = "# commentaire\nbind.cross = key:0x41\nbind.nope = pad:a\nls.deadzone = 7\nls.curve = ???\n\
                    light.color = rouge\nrumble.strength = 999\ngarbage\nr2.sensitivity = 1,5\n";
        let p = Profile::from_text(text);
        assert_eq!(p.binding(Button::Cross).action, Action::Key(0x41));
        assert_eq!(p.left_stick.deadzone, 0.9);
        assert_eq!(p.left_stick.curve, Curve::Linear);
        assert_eq!(p.light.color, LightSettings::default().color);
        assert_eq!(p.rumble.strength, 200);
        assert_eq!(p.r2.sensitivity, 1.5);
    }

    #[test]
    fn resolved_actions() {
        let mut p = Profile::default();
        assert_eq!(p.resolved_action(Button::Cross), Action::Pad(PadButton::A));
        assert_eq!(p.resolved_action(Button::Touchpad), Action::Pad(PadButton::Back));
        assert_eq!(p.resolved_action(Button::Mute), Action::Macro);
        p.output = OutputKind::DualShock4;
        assert_eq!(p.resolved_action(Button::Touchpad), Action::Pad(PadButton::Touchpad));
    }

    #[test]
    fn actions_text() {
        for a in [
            Action::Default,
            Action::Disabled,
            Action::Pad(PadButton::Guide),
            Action::Key(0xA5),
            Action::Mouse(MouseButton::Forward),
            Action::Special(Special::ToggleGyro),
            Action::Macro,
        ] {
            assert_eq!(Action::from_text(&a.to_text()), Some(a));
        }
        assert_eq!(Action::from_text("key:zz"), None);
        assert_eq!(Action::from_text("pad:q"), None);
    }

    #[test]
    fn curves() {
        for c in Curve::ALL {
            assert_eq!(c.apply(0.0), 0.0, "{c:?}");
            assert!((c.apply(1.0) - 1.0).abs() < 1e-6, "{c:?}");
        }
        assert!((Curve::Precision.apply(0.5) - 0.42).abs() < 1e-6);
        assert!(Curve::Quadratic.apply(0.5) < 0.5 && Curve::EaseOutQuad.apply(0.5) > 0.5);
    }

    #[test]
    fn names_and_colors() {
        assert_eq!(sanitize_name("  FPS: <Valorant>?  "), "FPS Valorant");
        assert_eq!(sanitize_name("con"), "con_");
        assert_eq!(parse_color("#0A0b0C"), Some([10, 11, 12]));
        assert_eq!(color_text([255, 0, 16]), "#FF0010");
        assert_eq!(num(0.1), "0.1");
        assert_eq!(num(1200.0), "1200");
    }

    #[test]
    fn light_presets_round_trip_and_apply() {
        for p in LightPreset::builtin() {
            assert_eq!(LightPreset::from_text(&p.to_text()), Some(p.clone()), "{}", p.name);
        }
        assert_eq!(LightPreset::from_text("x|nope|#000000|#000000|1|100"), None);
        let mut l = LightSettings::default();
        let neon = &LightPreset::builtin()[1];
        neon.apply(&mut l);
        assert_eq!((l.mode, l.color2, l.rainbow_seconds), (LightMode::Gradient, neon.color2, 4.0));
        assert_eq!(LightPreset::from_light("Neon", &l).color, neon.color);
        let mut p = Profile::default();
        p.light.color2 = [1, 2, 3];
        assert_eq!(Profile::from_text(&p.to_text()).light.color2, [1, 2, 3]);
    }
}
