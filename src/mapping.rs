//! Transforme l'état de la DualSense en sorties, selon le profil :
//! manette virtuelle, touches du clavier, souris, actions spéciales.
//!
//! Module sans API Windows, testé sur n'importe quel OS.

use crate::dualsense::{Button, Calibration, Input, Motion, BUTTON_COUNT, SENSOR_TICKS_PER_SECOND};
use crate::profile::{
    Action, Curve, GyroActivation, GyroAxis, GyroMode, GyroTrigger, MacroMode, MouseButton, PadButton, Profile,
    Special, StickOutput, StickSettings, TouchMode, TriggerSettings,
};

/// Manette virtuelle, indépendante du type (Xbox 360 ou DualShock 4).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadState {
    /// Un bit par `PadButton`.
    pub buttons: u32,
    /// Sticks entre -1 et 1, y positif vers le haut.
    pub lx: f32,
    pub ly: f32,
    pub rx: f32,
    pub ry: f32,
    /// Gâchettes entre 0 et 1.
    pub lt: f32,
    pub rt: f32,
}

impl PadState {
    pub fn pressed(&self, b: PadButton) -> bool {
        self.buttons & b.mask() != 0
    }
}

/// Ensemble de touches du clavier (codes virtuels 0..255).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeySet([u64; 4]);

impl KeySet {
    pub fn insert(&mut self, vk: u16) {
        let vk = (vk & 0xFF) as usize;
        self.0[vk / 64] |= 1 << (vk % 64);
    }

    pub fn contains(&self, vk: u16) -> bool {
        let vk = (vk & 0xFF) as usize;
        self.0[vk / 64] & (1 << (vk % 64)) != 0
    }

    pub fn iter(&self) -> impl Iterator<Item = u16> + '_ {
        (0u16..256).filter(|&vk| self.contains(vk))
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|w| *w == 0)
    }
}

/// Boutons de la souris (bits de `Frame::mouse_buttons`).
pub mod mouse_bit {
    pub const LEFT: u8 = 1;
    pub const RIGHT: u8 = 2;
    pub const MIDDLE: u8 = 4;
    pub const BACK: u8 = 8;
    pub const FORWARD: u8 = 16;
}

/// Résultat du traitement d'un rapport.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub pad: PadState,
    /// Touches qui doivent être enfoncées.
    pub keys: KeySet,
    pub mouse_buttons: u8,
    /// Déplacement de la souris à envoyer maintenant, en pixels.
    pub mouse_dx: i32,
    pub mouse_dy: i32,
    /// Molette, en unités Windows (120 = un cran).
    pub wheel: i32,
    /// Actions spéciales déclenchées par un appui pendant ce rapport.
    pub specials: Vec<Special>,
    pub gyro_active: bool,
}

fn mouse_mask(m: MouseButton) -> u8 {
    match m {
        MouseButton::Left => mouse_bit::LEFT,
        MouseButton::Right => mouse_bit::RIGHT,
        MouseButton::Middle => mouse_bit::MIDDLE,
        MouseButton::Back => mouse_bit::BACK,
        _ => mouse_bit::FORWARD,
    }
}

/// Pixels par degré de rotation de la manette, à la sensibilité 1.
const GYRO_PIXELS_PER_DEGREE: f32 = 25.0;
/// Pavé tactile : pixels par unité de déplacement du doigt, à la sensibilité 1.
const TOUCH_PIXELS_PER_UNIT: f32 = 0.4;
/// Pavé tactile : unités de déplacement vertical pour un cran de molette.
const TOUCH_UNITS_PER_NOTCH: f32 = 60.0;
const WHEEL_DELTA: f32 = 120.0;
/// Tir automatique : 10 appuis par seconde.
const TURBO_PERIOD: f64 = 0.1;

/// Réponse d'un axe (0..1 vers 0..1) : zone morte, zone maximale, anti-zone morte,
/// courbe puis sensibilité. Commune aux sticks et aux gâchettes.
pub fn response(x: f32, deadzone: f32, anti_deadzone: f32, max_zone: f32, sensitivity: f32, curve: Curve) -> f32 {
    if x <= deadzone || x <= f32::EPSILON {
        return 0.0;
    }
    let range = (max_zone - deadzone).max(0.01);
    let n = ((x - deadzone) / range).clamp(0.0, 1.0);
    ((anti_deadzone + (1.0 - anti_deadzone) * curve.apply(n)) * sensitivity).clamp(0.0, 1.0)
}

/// Tracé de la réponse pour l'aperçu de l'interface : chemin SVG dans un carré
/// 100 × 100, origine en bas à gauche.
pub fn response_path(f: impl Fn(f32) -> f32) -> String {
    use std::fmt::Write;
    const STEPS: usize = 80;
    let mut path = String::with_capacity(STEPS * 14);
    for i in 0..=STEPS {
        let x = i as f32 / STEPS as f32;
        let y = f(x).clamp(0.0, 1.0);
        let _ = write!(path, "{} {:.1} {:.1} ", if i == 0 { "M" } else { "L" }, x * 100.0, 100.0 - y * 100.0);
    }
    path.trim_end().to_string()
}

/// Valeur d'un stick après zone morte, courbe, sensibilité et inversion.
/// Entrée brute 0..255 (centre 128) ; sortie -1..1, y positif vers le haut.
pub fn stick_value(raw_x: u8, raw_y: u8, s: &StickSettings) -> (f32, f32) {
    let x = ((raw_x as f32 - 128.0) / 127.0).clamp(-1.0, 1.0);
    let y = ((128.0 - raw_y as f32) / 127.0).clamp(-1.0, 1.0);
    let mag = (x * x + y * y).sqrt();
    if mag <= s.deadzone || mag <= f32::EPSILON {
        return (0.0, 0.0);
    }
    let out = response(mag, s.deadzone, s.anti_deadzone, s.max_zone, s.sensitivity, s.curve);
    let mut ox = (x / mag * out).clamp(-1.0, 1.0);
    let mut oy = (y / mag * out).clamp(-1.0, 1.0);
    if s.invert_x {
        ox = -ox;
    }
    if s.invert_y {
        oy = -oy;
    }
    (ox, oy)
}

/// Valeur d'une gâchette (0..1) après zone morte, courbe et sensibilité.
pub fn trigger_value(raw: u8, t: &TriggerSettings) -> f32 {
    if raw == 0 {
        return 0.0;
    }
    response(raw as f32 / 255.0, t.deadzone, t.anti_deadzone, t.max_zone, t.sensitivity, t.curve)
}

/// Zone morte « douce » : retire `dz` de la valeur absolue.
fn soft_deadzone(v: f32, dz: f32) -> f32 {
    if v.abs() <= dz {
        0.0
    } else {
        v - dz * v.signum()
    }
}

/// Estimation continue du biais du gyroscope (dérive quand la manette est immobile).
#[derive(Clone, Copy, Debug, Default)]
struct GyroBias {
    bias: [f32; 3],
    still_time: f32,
    /// Recalibrage demandé : on moyenne vite pendant ce temps (en secondes).
    forced: f32,
    forced_sum: [f32; 3],
    forced_count: u32,
}

impl GyroBias {
    fn update(&mut self, dps: [f32; 3], accel: [f32; 3], dt: f32) {
        if self.forced > 0.0 {
            for (s, v) in self.forced_sum.iter_mut().zip(dps) {
                *s += v;
            }
            self.forced_count += 1;
            self.forced -= dt;
            if self.forced <= 0.0 && self.forced_count > 0 {
                for i in 0..3 {
                    self.bias[i] = self.forced_sum[i] / self.forced_count as f32;
                }
            }
            return;
        }
        let rate = [dps[0] - self.bias[0], dps[1] - self.bias[1], dps[2] - self.bias[2]];
        let speed = (rate[0] * rate[0] + rate[1] * rate[1] + rate[2] * rate[2]).sqrt();
        let g = (accel[0] * accel[0] + accel[1] * accel[1] + accel[2] * accel[2]).sqrt();
        if speed < 2.0 && (0.9..1.1).contains(&g) {
            self.still_time += dt;
            if self.still_time > 1.0 {
                let k = (dt / 3.0).min(1.0);
                for (b, d) in self.bias.iter_mut().zip(dps) {
                    *b += (d - *b) * k;
                }
            }
        } else {
            self.still_time = 0.0;
        }
    }

    fn recalibrate(&mut self) {
        self.forced = 1.5;
        self.forced_sum = [0.0; 3];
        self.forced_count = 0;
    }
}

#[derive(Clone, Copy, Debug)]
struct TapSession {
    start: f64,
    max_fingers: u8,
    moved: f32,
    clicked: bool,
}

/// Le moteur de traitement d'une manette (garde l'état d'un rapport à l'autre).
#[derive(Debug, Default)]
pub struct Processor {
    last_time: Option<f64>,
    last_motion_ts: Option<u32>,
    prev_pressed: u32,
    press_time: [f64; BUTTON_COUNT],
    wheel_next: [f64; BUTTON_COUNT],
    gyro_toggle: bool,
    gyro_off: bool,
    touch_off: bool,
    mouse_acc: (f32, f32),
    wheel_acc: f32,
    gyro_bias: GyroBias,
    gyro_smooth: (f32, f32),
    prev_touch: [crate::dualsense::Touch; 2],
    tap: Option<TapSession>,
    tap_release: Option<(f64, u8)>,
    last_touch_x: u16,
    /// Macro en cours : début du passage actuel (s) et temps déjà joué (ms).
    macro_start: Option<f64>,
    macro_played_ms: f64,
    /// Mode interrupteur : la boucle tourne.
    macro_looping: bool,
}

impl Processor {
    pub fn new() -> Self {
        Processor::default()
    }

    fn macro_pressed(&mut self, mode: MacroMode, now: f64) {
        match mode {
            MacroMode::Once | MacroMode::WhileHeld => self.macro_start = Some(now),
            MacroMode::Toggle => {
                self.macro_looping = !self.macro_looping;
                self.macro_start = self.macro_looping.then_some(now);
            }
        }
        self.macro_played_ms = -1.0;
    }

    /// Ajoute au rapport les entrées de la macro en cours.
    fn play_macro(&mut self, profile: &Profile, held: bool, now: f64, f: &mut Frame) {
        let m = &profile.macro_seq;
        if m.mode == MacroMode::WhileHeld && !held {
            self.macro_start = None;
        }
        if m.mode != MacroMode::Toggle {
            self.macro_looping = false;
        }
        let Some(start) = self.macro_start else { return };
        let (spans, total) = m.timeline();
        if spans.is_empty() {
            self.macro_start = None;
            return;
        }
        // Un passage dure au moins 20 ms, pour ne pas boucler à vide.
        let total = total.max(20) as f64;
        let mut t = (now - start) * 1000.0;
        if t >= total {
            let looping = match m.mode {
                MacroMode::Once => false,
                MacroMode::WhileHeld => held,
                MacroMode::Toggle => self.macro_looping,
            };
            if !looping {
                self.macro_start = None;
                return;
            }
            self.macro_start = Some(now);
            self.macro_played_ms = -1.0;
            t = 0.0;
        }
        let before = self.macro_played_ms;
        self.macro_played_ms = t;
        for (step, &(s, e)) in m.steps.iter().zip(&spans) {
            let (s, e) = (s as f64, e as f64);
            let begins = before < s && t >= s;
            if !(t >= s && t < e) && !begins {
                continue;
            }
            match step.action {
                Action::Pad(p) => {
                    f.pad.buttons |= p.mask();
                    match p {
                        PadButton::LT => f.pad.lt = 1.0,
                        PadButton::RT => f.pad.rt = 1.0,
                        _ => {}
                    }
                }
                Action::Key(vk) => f.keys.insert(vk),
                Action::Mouse(MouseButton::WheelUp) if begins => f.wheel += WHEEL_DELTA as i32,
                Action::Mouse(MouseButton::WheelDown) if begins => f.wheel -= WHEEL_DELTA as i32,
                Action::Mouse(MouseButton::WheelUp | MouseButton::WheelDown) => {}
                Action::Mouse(other) => f.mouse_buttons |= mouse_mask(other),
                _ => {}
            }
        }
    }

    /// Demande un recalibrage du gyroscope (manette posée, immobile, pendant 1,5 s).
    pub fn recalibrate_gyro(&mut self) {
        self.gyro_bias.recalibrate();
    }

    #[cfg(test)]
    pub fn gyro_bias(&self) -> [f32; 3] {
        self.gyro_bias.bias
    }

    /// Vitesse angulaire corrigée (°/s) : tangage, lacet, roulis.
    pub fn gyro_rate(&self, cal: &Calibration, m: &Motion) -> [f32; 3] {
        let d = cal.gyro_dps(m);
        [d[0] - self.gyro_bias.bias[0], d[1] - self.gyro_bias.bias[1], d[2] - self.gyro_bias.bias[2]]
    }

    /// Traite un rapport. `now` = temps en secondes (horloge monotone).
    pub fn process(&mut self, input: &Input, profile: &Profile, cal: &Calibration, now: f64) -> Frame {
        let dt = match self.last_time {
            Some(t) => (now - t).clamp(0.0, 0.05) as f32,
            None => 0.0,
        };
        self.last_time = Some(now);
        let mut f = Frame::default();

        let touch_mouse = profile.touch.mode == TouchMode::Mouse && !self.touch_off;
        if input.touch[0].active {
            self.last_touch_x = input.touch[0].x;
        }

        // Boutons.
        let l2_pressed = input.l2 as f32 > (profile.l2.deadzone * 255.0).max(30.0);
        let r2_pressed = input.r2 as f32 > (profile.r2.deadzone * 255.0).max(30.0);
        let mut pressed_now = 0u32;
        let mut macro_held = false;
        for b in Button::ALL {
            let i = b.index();
            let pressed = match b {
                Button::L2 => l2_pressed,
                Button::R2 => r2_pressed,
                _ => input.pressed(b),
            };
            if !pressed {
                continue;
            }
            pressed_now |= b.mask();
            let edge = self.prev_pressed & b.mask() == 0;
            if edge {
                self.press_time[i] = now;
                self.wheel_next[i] = now;
            }
            let binding = profile.binding(b);
            let mut action = profile.resolved_action(b);
            if b == Button::Touchpad && binding.action == Action::Default && touch_mouse {
                let right = self.last_touch_x >= crate::dualsense::TOUCHPAD_WIDTH / 2;
                action = Action::Mouse(if right { MouseButton::Right } else { MouseButton::Left });
            }
            // Les gâchettes envoyées en analogique sont traitées plus bas.
            if matches!(
                (b, action),
                (Button::L2, Action::Pad(PadButton::LT)) | (Button::R2, Action::Pad(PadButton::RT))
            ) {
                continue;
            }
            let on = !binding.turbo || ((now - self.press_time[i]) % TURBO_PERIOD) < TURBO_PERIOD / 2.0;
            match action {
                Action::Pad(p) => {
                    if on {
                        f.pad.buttons |= p.mask();
                        match p {
                            PadButton::LT => f.pad.lt = 1.0,
                            PadButton::RT => f.pad.rt = 1.0,
                            _ => {}
                        }
                    }
                }
                Action::Key(vk) => {
                    if on {
                        f.keys.insert(vk);
                    }
                }
                Action::Mouse(m) => match m {
                    MouseButton::WheelUp | MouseButton::WheelDown => {
                        // Un cran tout de suite, puis en continu après un court délai.
                        if now >= self.wheel_next[i] {
                            f.wheel += if m == MouseButton::WheelUp { 120 } else { -120 };
                            self.wheel_next[i] = if edge { now + 0.3 } else { now + 0.08 };
                        }
                    }
                    other => {
                        if on {
                            f.mouse_buttons |= mouse_mask(other);
                        }
                    }
                },
                Action::Special(s) => {
                    if edge {
                        match s {
                            Special::ToggleGyro => self.gyro_off = !self.gyro_off,
                            Special::ToggleTouchpad => self.touch_off = !self.touch_off,
                            _ => {}
                        }
                        f.specials.push(s);
                    }
                }
                Action::Macro => {
                    macro_held = true;
                    if edge {
                        self.macro_pressed(profile.macro_seq.mode, now);
                    }
                }
                Action::Default | Action::Disabled => {}
            }
        }
        self.play_macro(profile, macro_held, now, &mut f);
        let prev_pressed = self.prev_pressed;
        self.prev_pressed = pressed_now;

        // Gâchettes analogiques.
        if profile.resolved_action(Button::L2) == Action::Pad(PadButton::LT) {
            f.pad.lt = f.pad.lt.max(trigger_value(input.l2, &profile.l2));
        }
        if profile.resolved_action(Button::R2) == Action::Pad(PadButton::RT) {
            f.pad.rt = f.pad.rt.max(trigger_value(input.r2, &profile.r2));
        }

        // Sticks.
        for (raw_x, raw_y, s) in [(input.lx, input.ly, &profile.left_stick), (input.rx, input.ry, &profile.right_stick)]
        {
            let (x, y) = stick_value(raw_x, raw_y, s);
            match s.output {
                StickOutput::LeftStick => {
                    f.pad.lx += x;
                    f.pad.ly += y;
                }
                StickOutput::RightStick => {
                    f.pad.rx += x;
                    f.pad.ry += y;
                }
                StickOutput::Mouse => {
                    self.mouse_acc.0 += x * s.mouse_speed * dt;
                    self.mouse_acc.1 -= y * s.mouse_speed * dt;
                }
                StickOutput::Dpad | StickOutput::Keys => {
                    let dirs = [y > 0.5, y < -0.5, x < -0.5, x > 0.5];
                    let pads = [PadButton::Up, PadButton::Down, PadButton::Left, PadButton::Right];
                    for (k, on) in dirs.into_iter().enumerate() {
                        if !on {
                            continue;
                        }
                        if s.output == StickOutput::Dpad {
                            f.pad.buttons |= pads[k].mask();
                        } else {
                            f.keys.insert(s.keys[k]);
                        }
                    }
                }
                StickOutput::Disabled => {}
            }
        }

        // Gyroscope.
        if let Some(m) = input.motion {
            let motion_dt = match self.last_motion_ts {
                Some(prev) => m.timestamp.wrapping_sub(prev) as f32 / SENSOR_TICKS_PER_SECOND,
                None => 0.0,
            };
            self.last_motion_ts = Some(m.timestamp);
            let motion_dt = if motion_dt > 0.0 && motion_dt < 0.05 { motion_dt } else { dt };
            self.gyro_bias.update(cal.gyro_dps(&m), cal.accel_g(&m), motion_dt);
            f.gyro_active = self.gyro(input, profile, cal, &m, prev_pressed, motion_dt, &mut f);
        }

        // Pavé tactile.
        if touch_mouse {
            self.touch(input, profile, now);
        } else {
            self.tap = None;
        }
        self.prev_touch = input.touch;
        if let Some((release_at, bit)) = self.tap_release {
            if now < release_at {
                f.mouse_buttons |= bit;
            } else {
                self.tap_release = None;
            }
        }

        f.pad.lx = f.pad.lx.clamp(-1.0, 1.0);
        f.pad.ly = f.pad.ly.clamp(-1.0, 1.0);
        f.pad.rx = f.pad.rx.clamp(-1.0, 1.0);
        f.pad.ry = f.pad.ry.clamp(-1.0, 1.0);

        // Souris : on envoie les pixels entiers et on garde le reste pour la suite.
        let (dx, dy) = (self.mouse_acc.0.trunc(), self.mouse_acc.1.trunc());
        self.mouse_acc.0 -= dx;
        self.mouse_acc.1 -= dy;
        f.mouse_dx = dx as i32;
        f.mouse_dy = dy as i32;
        let w = self.wheel_acc.trunc();
        self.wheel_acc -= w;
        f.wheel += w as i32;
        f
    }

    #[allow(clippy::too_many_arguments)]
    fn gyro(
        &mut self,
        input: &Input,
        profile: &Profile,
        cal: &Calibration,
        m: &Motion,
        prev_pressed: u32,
        dt: f32,
        f: &mut Frame,
    ) -> bool {
        let g = &profile.gyro;
        if g.mode == GyroMode::Disabled {
            return false;
        }
        let (held, edge) = match g.trigger {
            GyroTrigger::Button(b) => {
                let held = match b {
                    Button::L2 => self.prev_pressed & Button::L2.mask() != 0,
                    Button::R2 => self.prev_pressed & Button::R2.mask() != 0,
                    _ => input.pressed(b),
                };
                (held, held && prev_pressed & b.mask() == 0)
            }
            GyroTrigger::Touch => {
                let held = input.touch.iter().any(|t| t.active);
                (held, held && !self.prev_touch.iter().any(|t| t.active))
            }
        };
        if edge && g.activation == GyroActivation::Toggle {
            self.gyro_toggle = !self.gyro_toggle;
        }
        let active = !self.gyro_off
            && match g.activation {
                GyroActivation::Always => true,
                GyroActivation::Hold => held,
                GyroActivation::Toggle => self.gyro_toggle,
                GyroActivation::HoldToPause => !held,
            };
        if !active {
            self.gyro_smooth = (0.0, 0.0);
            return false;
        }
        let rate = self.gyro_rate(cal, m);
        let h = match g.axis {
            GyroAxis::Yaw => rate[1],
            GyroAxis::Roll => rate[2],
            GyroAxis::Both => rate[1] + rate[2],
        };
        let v = rate[0];
        let (mut h, mut v) = (soft_deadzone(h, g.deadzone), soft_deadzone(v, g.deadzone));
        // Lissage par paliers : les petits mouvements (tremblements) sont lissés, les grands non.
        if g.smoothing > 0.0 {
            let k = (1.0 - g.smoothing * 0.9).clamp(0.05, 1.0);
            self.gyro_smooth.0 += (h - self.gyro_smooth.0) * k;
            self.gyro_smooth.1 += (v - self.gyro_smooth.1) * k;
            let threshold = 8.0 * g.smoothing;
            let speed = (h * h + v * v).sqrt();
            let w = ((speed - threshold) / threshold.max(0.01)).clamp(0.0, 1.0);
            h = w * h + (1.0 - w) * self.gyro_smooth.0;
            v = w * v + (1.0 - w) * self.gyro_smooth.1;
        }
        let sx = if g.invert_x { -g.sens_x } else { g.sens_x };
        let sy = if g.invert_y { -g.sens_y } else { g.sens_y };
        match g.mode {
            GyroMode::Mouse => {
                self.mouse_acc.0 -= h * sx * GYRO_PIXELS_PER_DEGREE * dt;
                self.mouse_acc.1 -= v * sy * GYRO_PIXELS_PER_DEGREE * dt;
            }
            GyroMode::LeftStick | GyroMode::RightStick => {
                let range = g.stick_range.max(1.0);
                let shape = |r: f32| {
                    if r.abs() < 1e-4 {
                        0.0
                    } else {
                        (r.signum() * (g.stick_anti_deadzone + (1.0 - g.stick_anti_deadzone) * r.abs()))
                            .clamp(-1.0, 1.0)
                    }
                };
                let x = shape((-h * sx / range).clamp(-1.0, 1.0));
                let y = shape((v * sy / range).clamp(-1.0, 1.0));
                if g.mode == GyroMode::LeftStick {
                    f.pad.lx += x;
                    f.pad.ly += y;
                } else {
                    f.pad.rx += x;
                    f.pad.ry += y;
                }
            }
            GyroMode::Disabled => {}
        }
        true
    }

    fn touch(&mut self, input: &Input, profile: &Profile, now: f64) {
        let t = &profile.touch;
        let cur = input.touch;
        let fingers = cur.iter().filter(|p| p.active).count() as u8;
        if fingers > 0 {
            let s = self.tap.get_or_insert(TapSession { start: now, max_fingers: 0, moved: 0.0, clicked: false });
            s.max_fingers = s.max_fingers.max(fingers);
            if input.pressed(Button::Touchpad) {
                s.clicked = true;
            }
        }
        // Déplacement d'un doigt depuis le rapport précédent (même contact).
        let delta = |i: usize| -> Option<(f32, f32)> {
            let (a, b) = (self.prev_touch[i], cur[i]);
            (a.active && b.active && a.id == b.id).then_some((b.x as f32 - a.x as f32, b.y as f32 - a.y as f32))
        };
        match fingers {
            1 => {
                let i = if cur[0].active { 0 } else { 1 };
                if let Some((dx, dy)) = delta(i) {
                    self.mouse_acc.0 += dx * TOUCH_PIXELS_PER_UNIT * t.sensitivity;
                    self.mouse_acc.1 += dy * TOUCH_PIXELS_PER_UNIT * t.sensitivity;
                    if let Some(s) = self.tap.as_mut() {
                        s.moved += (dx * dx + dy * dy).sqrt();
                    }
                }
            }
            2 => {
                if let (Some(a), Some(b)) = (delta(0), delta(1)) {
                    let dy = (a.1 + b.1) / 2.0;
                    if t.two_finger_scroll {
                        let dir = if t.invert_scroll { 1.0 } else { -1.0 };
                        self.wheel_acc += dir * dy / TOUCH_UNITS_PER_NOTCH * t.scroll_speed * WHEEL_DELTA;
                    }
                    if let Some(s) = self.tap.as_mut() {
                        s.moved += dy.abs() + (a.0 + b.0).abs() / 2.0;
                    }
                }
            }
            _ => {
                if let Some(s) = self.tap.take() {
                    if t.tap_click && !s.clicked && now - s.start < 0.25 && s.moved < 60.0 {
                        let bit = if s.max_fingers >= 2 { mouse_bit::RIGHT } else { mouse_bit::LEFT };
                        self.tap_release = Some((now + 0.04, bit));
                    }
                }
            }
        }
    }
}

/// État d'une manette Xbox 360 (format XInput).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XState {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
}

pub mod xbtn {
    pub const UP: u16 = 0x0001;
    pub const DOWN: u16 = 0x0002;
    pub const LEFT: u16 = 0x0004;
    pub const RIGHT: u16 = 0x0008;
    pub const START: u16 = 0x0010;
    pub const BACK: u16 = 0x0020;
    pub const LTHUMB: u16 = 0x0040;
    pub const RTHUMB: u16 = 0x0080;
    pub const LB: u16 = 0x0100;
    pub const RB: u16 = 0x0200;
    pub const GUIDE: u16 = 0x0400;
    pub const A: u16 = 0x1000;
    pub const B: u16 = 0x2000;
    pub const X: u16 = 0x4000;
    pub const Y: u16 = 0x8000;
}

fn axis_i16(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

fn unit_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

pub fn to_xbox(p: &PadState) -> XState {
    use PadButton::*;
    let map = [
        (Up, xbtn::UP),
        (Down, xbtn::DOWN),
        (Left, xbtn::LEFT),
        (Right, xbtn::RIGHT),
        (Start, xbtn::START),
        (Back, xbtn::BACK),
        (LS, xbtn::LTHUMB),
        (RS, xbtn::RTHUMB),
        (LB, xbtn::LB),
        (RB, xbtn::RB),
        (Guide, xbtn::GUIDE),
        (A, xbtn::A),
        (B, xbtn::B),
        (X, xbtn::X),
        (Y, xbtn::Y),
    ];
    let mut buttons = 0;
    for (b, x) in map {
        if p.pressed(b) {
            buttons |= x;
        }
    }
    XState {
        buttons,
        left_trigger: unit_u8(p.lt),
        right_trigger: unit_u8(p.rt),
        lx: axis_i16(p.lx),
        ly: axis_i16(p.ly),
        rx: axis_i16(p.rx),
        ry: axis_i16(p.ry),
    }
}

/// Données transmises telles quelles à la DualShock 4 virtuelle.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ds4Extras {
    pub touch: [crate::dualsense::Touch; 2],
    pub motion: Option<Motion>,
    pub battery_percent: u8,
    pub cable: bool,
    pub counter: u8,
    pub touch_counter: u8,
}

/// Axe 0..255 (128 au centre) ; `invert` pour l'axe vertical (0 = haut sur DS4).
fn axis_u8(v: f32, invert: bool) -> u8 {
    let v = if invert { -v } else { v };
    ((v.clamp(-1.0, 1.0) + 1.0) * 127.5).round() as u8
}

fn ds4_touch(t: &crate::dualsense::Touch, out: &mut [u8]) {
    let y = (t.y as u32 * 943 / 1080) as u16;
    out[0] = if t.active { t.id & 0x7F } else { 0x80 | (t.id & 0x7F) };
    out[1] = (t.x & 0xFF) as u8;
    out[2] = ((t.x >> 8) & 0x0F) as u8 | (((y & 0x0F) as u8) << 4);
    out[3] = (y >> 4) as u8;
}

/// Rapport complet d'une DualShock 4 (63 octets, sans le numéro de rapport).
pub fn to_ds4(p: &PadState, extras: &Ds4Extras) -> [u8; 63] {
    use PadButton::*;
    let mut r = [0u8; 63];
    r[0] = axis_u8(p.lx, false);
    r[1] = axis_u8(p.ly, true);
    r[2] = axis_u8(p.rx, false);
    r[3] = axis_u8(p.ry, true);
    let (u, d, l, rt) = (p.pressed(Up), p.pressed(Down), p.pressed(Left), p.pressed(Right));
    let hat = match (u, rt, d, l) {
        (true, true, _, _) => 1,
        (true, _, _, true) => 7,
        (true, _, _, _) => 0,
        (_, true, true, _) => 3,
        (_, _, true, true) => 5,
        (_, true, _, _) => 2,
        (_, _, true, _) => 4,
        (_, _, _, true) => 6,
        _ => 8,
    };
    let bit = |b: PadButton, v: u8| if p.pressed(b) { v } else { 0 };
    r[4] = hat | bit(X, 0x10) | bit(A, 0x20) | bit(B, 0x40) | bit(Y, 0x80);
    r[5] = bit(LB, 0x01)
        | bit(RB, 0x02)
        | if p.lt > 0.0 || p.pressed(LT) { 0x04 } else { 0 }
        | if p.rt > 0.0 || p.pressed(RT) { 0x08 } else { 0 }
        | bit(Back, 0x10)
        | bit(Start, 0x20)
        | bit(LS, 0x40)
        | bit(RS, 0x80);
    r[6] = bit(Guide, 0x01) | bit(Touchpad, 0x02) | (extras.counter << 2);
    r[7] = unit_u8(p.lt);
    r[8] = unit_u8(p.rt);
    if let Some(m) = extras.motion {
        // Horodatage DS4 en pas de 5,33 µs (16 pas DualSense).
        r[9..11].copy_from_slice(&((m.timestamp / 16) as u16).to_le_bytes());
        for i in 0..3 {
            r[12 + i * 2..14 + i * 2].copy_from_slice(&m.gyro[i].to_le_bytes());
            r[18 + i * 2..20 + i * 2].copy_from_slice(&m.accel[i].to_le_bytes());
        }
    }
    r[11] = 0xFF;
    let level = (extras.battery_percent / 10).min(10);
    r[29] = level | if extras.cable { 0x10 } else { 0 };
    r[32] = 1;
    r[33] = extras.touch_counter;
    ds4_touch(&extras.touch[0], &mut r[34..38]);
    ds4_touch(&extras.touch[1], &mut r[38..42]);
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dualsense::Touch;
    use crate::profile::{Binding, GyroSettings, TouchSettings};

    fn idle() -> Input {
        Input::default()
    }

    fn press(b: Button) -> Input {
        Input { buttons: b.mask(), ..Input::default() }
    }

    fn run(p: &mut Processor, input: &Input, profile: &Profile, t: f64) -> Frame {
        p.process(input, profile, &Calibration::default(), t)
    }

    fn macro_profile(mode: MacroMode) -> Profile {
        use crate::profile::MacroStep;
        let mut profile = Profile::default();
        profile.macro_seq.mode = mode;
        // A 100 ms, pause 50 ms, puis touche Q 100 ms en même temps que la souris (clic gauche).
        profile.macro_seq.steps = vec![
            MacroStep { action: Action::Pad(PadButton::A), hold_ms: 100, gap_ms: 50, with_previous: false },
            MacroStep { action: Action::Key(0x51), hold_ms: 100, gap_ms: 0, with_previous: false },
            MacroStep { action: Action::Mouse(MouseButton::Left), hold_ms: 100, gap_ms: 0, with_previous: true },
        ];
        profile
    }

    #[test]
    fn mic_button_plays_the_macro_once() {
        let profile = macro_profile(MacroMode::Once);
        let mut p = Processor::new();
        let idle = Input::default();
        let f = run(&mut p, &press(Button::Mute), &profile, 1.0);
        assert!(f.pad.pressed(PadButton::A));
        let f = run(&mut p, &idle, &profile, 1.12);
        assert!(!f.pad.pressed(PadButton::A) && !f.keys.contains(0x51), "pause entre deux étapes");
        let f = run(&mut p, &idle, &profile, 1.2);
        assert!(f.keys.contains(0x51) && f.mouse_buttons & mouse_bit::LEFT != 0, "étapes simultanées");
        let f = run(&mut p, &idle, &profile, 1.3);
        assert_eq!(f, Frame::default(), "macro terminée, pas de boucle");
        let f = run(&mut p, &idle, &profile, 2.0);
        assert_eq!(f, Frame::default());
    }

    #[test]
    fn macro_loops_while_held_and_toggles() {
        let profile = macro_profile(MacroMode::WhileHeld);
        let mut p = Processor::new();
        let held = press(Button::Mute);
        run(&mut p, &held, &profile, 1.0);
        // Un passage dure 250 ms : il recommence tant que le bouton reste appuyé.
        let f = run(&mut p, &held, &profile, 1.26);
        assert!(f.pad.pressed(PadButton::A));
        let f = run(&mut p, &Input::default(), &profile, 1.27);
        assert_eq!(f, Frame::default(), "relâché : la macro s'arrête");

        let profile = macro_profile(MacroMode::Toggle);
        let mut p = Processor::new();
        run(&mut p, &held, &profile, 1.0);
        let f = run(&mut p, &Input::default(), &profile, 1.26);
        assert!(f.pad.pressed(PadButton::A), "la boucle continue sans maintenir");
        run(&mut p, &held, &profile, 1.3);
        let f = run(&mut p, &Input::default(), &profile, 1.31);
        assert_eq!(f, Frame::default(), "deuxième appui : arrêt");
    }

    #[test]
    fn empty_macro_does_nothing() {
        let profile = Profile::default();
        let mut p = Processor::new();
        assert_eq!(run(&mut p, &press(Button::Mute), &profile, 1.0), Frame::default());
    }

    #[test]
    fn default_profile_maps_like_an_xbox_pad() {
        let profile = Profile::default();
        let mut p = Processor::new();
        let input = Input {
            buttons: Button::Cross.mask() | Button::Up.mask() | Button::Right.mask() | Button::Ps.mask(),
            l2: 255,
            r2: 128,
            lx: 255,
            ry: 0,
            ..Input::default()
        };
        let f = run(&mut p, &input, &profile, 0.0);
        let x = to_xbox(&f.pad);
        assert_eq!(x.buttons, xbtn::A | xbtn::UP | xbtn::RIGHT | xbtn::GUIDE);
        assert_eq!((x.left_trigger, x.right_trigger), (255, 128));
        assert_eq!((x.lx, x.ly), (32767, 0));
        assert_eq!((x.rx, x.ry), (0, 32767));
        assert!(f.keys.is_empty() && f.mouse_buttons == 0);
    }

    #[test]
    fn stick_deadzone_and_curves() {
        let mut s = Profile::default().left_stick;
        s.deadzone = 0.2;
        assert_eq!(stick_value(128 + 20, 128, &s), (0.0, 0.0));
        let (x, y) = stick_value(255, 128, &s);
        assert!((x - 1.0).abs() < 1e-6 && y == 0.0);
        s.anti_deadzone = 0.3;
        let (x, _) = stick_value(128 + 30, 128, &s);
        assert!(x > 0.3 && x < 0.35, "{x}");
        s.anti_deadzone = 0.0;
        s.deadzone = 0.0;
        s.curve = Curve::Quadratic;
        let (x, _) = stick_value(128 + 64, 128, &s);
        assert!((x - 0.254).abs() < 0.01, "{x}");
        s.invert_y = true;
        let (_, y) = stick_value(128, 0, &s);
        assert!(y < -0.99);
    }

    #[test]
    fn trigger_settings() {
        let mut t = TriggerSettings::default();
        assert_eq!(trigger_value(0, &t), 0.0);
        assert_eq!(trigger_value(255, &t), 1.0);
        t.deadzone = 0.2;
        assert_eq!(trigger_value(40, &t), 0.0);
        t.max_zone = 0.6;
        assert_eq!(trigger_value(170, &t), 1.0);
    }

    #[test]
    fn remapped_buttons_keys_mouse_and_turbo() {
        let mut profile = Profile::default();
        profile.bindings[Button::Cross.index()] = Binding { action: Action::Key(0x20), turbo: false };
        profile.bindings[Button::Circle.index()] = Binding { action: Action::Mouse(MouseButton::Right), turbo: true };
        profile.bindings[Button::L2.index()].action = Action::Mouse(MouseButton::Left);
        let mut p = Processor::new();
        let input = Input {
            buttons: Button::Cross.mask() | Button::Circle.mask() | Button::L2.mask(),
            l2: 200,
            ..Input::default()
        };
        let f = run(&mut p, &input, &profile, 1.0);
        assert!(f.keys.contains(0x20));
        assert_eq!(f.mouse_buttons, mouse_bit::RIGHT | mouse_bit::LEFT);
        assert_eq!(f.pad.buttons, 0);
        assert_eq!(f.pad.lt, 0.0, "L2 remappé : plus de gâchette analogique");
        // Turbo : relâché pendant la deuxième moitié de la période.
        let f = run(&mut p, &input, &profile, 1.07);
        assert_eq!(f.mouse_buttons, mouse_bit::LEFT);
        let f = run(&mut p, &input, &profile, 1.12);
        assert_eq!(f.mouse_buttons, mouse_bit::RIGHT | mouse_bit::LEFT);
    }

    #[test]
    fn specials_fire_once_per_press() {
        let mut profile = Profile::default();
        profile.bindings[Button::Mute.index()].action = Action::Special(Special::NextProfile);
        let mut p = Processor::new();
        assert_eq!(run(&mut p, &press(Button::Mute), &profile, 0.0).specials, vec![Special::NextProfile]);
        assert!(run(&mut p, &press(Button::Mute), &profile, 0.01).specials.is_empty());
        run(&mut p, &idle(), &profile, 0.02);
        assert_eq!(run(&mut p, &press(Button::Mute), &profile, 0.03).specials.len(), 1);
    }

    #[test]
    fn wheel_buttons_repeat() {
        let mut profile = Profile::default();
        profile.bindings[Button::Up.index()].action = Action::Mouse(MouseButton::WheelUp);
        let mut p = Processor::new();
        let input = press(Button::Up);
        assert_eq!(run(&mut p, &input, &profile, 0.0).wheel, 120);
        assert_eq!(run(&mut p, &input, &profile, 0.1).wheel, 0);
        assert_eq!(run(&mut p, &input, &profile, 0.31).wheel, 120);
        assert_eq!(run(&mut p, &input, &profile, 0.35).wheel, 0);
        assert_eq!(run(&mut p, &input, &profile, 0.40).wheel, 120);
    }

    #[test]
    fn stick_to_mouse_and_keys() {
        let mut profile = Profile::default();
        profile.right_stick.output = StickOutput::Mouse;
        profile.right_stick.mouse_speed = 1000.0;
        profile.left_stick.output = StickOutput::Keys;
        let mut p = Processor::new();
        let input = Input { rx: 255, lx: 0, ly: 0, ..Input::default() };
        run(&mut p, &input, &profile, 0.0);
        let f = run(&mut p, &input, &profile, 0.01);
        assert_eq!((f.mouse_dx, f.mouse_dy), (10, 0));
        assert!(f.keys.contains(0x5A) && f.keys.contains(0x51)); // Z (haut) et Q (gauche)
        assert_eq!((f.pad.rx, f.pad.lx), (0.0, 0.0));
    }

    fn touch_at(x: u16, y: u16, id: u8) -> Input {
        let mut i = Input::default();
        i.touch[0] = Touch { active: true, id, x, y };
        i
    }

    #[test]
    fn touchpad_moves_mouse_and_taps() {
        let profile = Profile {
            touch: TouchSettings { mode: TouchMode::Mouse, ..TouchSettings::default() },
            ..Profile::default()
        };
        let mut p = Processor::new();
        run(&mut p, &touch_at(100, 100, 1), &profile, 0.0);
        let f = run(&mut p, &touch_at(150, 80, 1), &profile, 0.01);
        assert_eq!((f.mouse_dx, f.mouse_dy), (20, -8));
        // Nouveau doigt : pas de saut.
        let f = run(&mut p, &touch_at(900, 900, 2), &profile, 0.02);
        assert_eq!((f.mouse_dx, f.mouse_dy), (0, 0));
        run(&mut p, &idle(), &profile, 1.0);
        // Toucher bref = clic gauche, relâché ensuite.
        run(&mut p, &touch_at(500, 500, 3), &profile, 2.0);
        let f = run(&mut p, &idle(), &profile, 2.1);
        assert_eq!(f.mouse_buttons, mouse_bit::LEFT);
        let f = run(&mut p, &idle(), &profile, 2.2);
        assert_eq!(f.mouse_buttons, 0);
        // Clic physique à droite du pavé = clic droit.
        let mut i = touch_at(1700, 500, 4);
        i.buttons = Button::Touchpad.mask();
        let f = run(&mut p, &i, &profile, 3.0);
        assert_eq!(f.mouse_buttons, mouse_bit::RIGHT);
        assert!(!f.pad.pressed(PadButton::Back));
    }

    #[test]
    fn two_finger_scroll() {
        let mut profile = Profile::default();
        profile.touch.mode = TouchMode::Mouse;
        let mut p = Processor::new();
        let two = |y: u16| {
            let mut i = Input::default();
            i.touch[0] = Touch { active: true, id: 1, x: 500, y };
            i.touch[1] = Touch { active: true, id: 2, x: 900, y };
            i
        };
        run(&mut p, &two(500), &profile, 0.0);
        let f = run(&mut p, &two(440), &profile, 0.01);
        assert_eq!(f.wheel, 120, "doigts vers le haut = molette vers le haut");
        assert_eq!((f.mouse_dx, f.mouse_dy), (0, 0));
    }

    fn motion(gyro: [i16; 3], ts: u32) -> Input {
        Input { motion: Some(Motion { gyro, accel: [0, 8192, 0], timestamp: ts }), ..Input::default() }
    }

    #[test]
    fn gyro_mouse_with_activation_button() {
        let mut profile = Profile {
            gyro: GyroSettings {
                mode: GyroMode::Mouse,
                activation: GyroActivation::Hold,
                smoothing: 0.0,
                deadzone: 0.0,
                ..GyroSettings::default()
            },
            ..Profile::default()
        };
        let cal = Calibration::default();
        let mut p = Processor::new();
        // Lacet de +100 °/s environ (tourner vers la gauche) pendant 10 ms.
        let units = (100.0 / cal.gyro_scale[1]) as i16;
        p.process(&motion([0, units, 0], 0), &profile, &cal, 0.0);
        let f = p.process(&motion([0, units, 0], 30_000), &profile, &cal, 0.01);
        assert!(!f.gyro_active);
        assert_eq!(f.mouse_dx, 0);
        let mut i = motion([0, units, 0], 60_000);
        i.buttons = Button::R1.mask();
        let f = p.process(&i, &profile, &cal, 0.02);
        assert!(f.gyro_active);
        assert!((f.mouse_dx + 25).abs() <= 1, "100 °/s × 10 ms × 25 px/° = 25 px vers la gauche ({})", f.mouse_dx);
        // Toggle par action spéciale.
        profile.gyro.activation = GyroActivation::Always;
        profile.bindings[Button::Mute.index()].action = Action::Special(Special::ToggleGyro);
        let mut i = motion([0, units, 0], 90_000);
        i.buttons = Button::Mute.mask();
        let f = p.process(&i, &profile, &cal, 0.03);
        assert!(!f.gyro_active);
    }

    #[test]
    fn gyro_to_right_stick() {
        let mut profile = Profile::default();
        profile.gyro.mode = GyroMode::RightStick;
        profile.gyro.smoothing = 0.0;
        profile.gyro.deadzone = 0.0;
        profile.gyro.stick_anti_deadzone = 0.0;
        let cal = Calibration::default();
        let mut p = Processor::new();
        let units = (-60.0 / cal.gyro_scale[1]) as i16; // vers la droite
        let f = p.process(&motion([0, units, 0], 0), &profile, &cal, 0.0);
        assert!((f.pad.rx - 0.5).abs() < 0.01, "{}", f.pad.rx);
    }

    #[test]
    fn gyro_bias_is_learned_when_still() {
        let profile = Profile::default();
        let cal = Calibration::default();
        let mut p = Processor::new();
        let drift = (1.0 / cal.gyro_scale[0]) as i16; // ~1 °/s de dérive sur le tangage
        let mut ts = 0u32;
        for i in 0..4000 {
            ts = ts.wrapping_add(12_000); // 4 ms
            p.process(&motion([drift, 0, 0], ts), &profile, &cal, i as f64 * 0.004);
        }
        let expected = drift as f32 * cal.gyro_scale[0];
        assert!((p.gyro_bias()[0] - expected).abs() < 0.05, "{:?}", p.gyro_bias());
    }

    #[test]
    fn xbox_and_ds4_reports() {
        let mut pad = PadState {
            buttons: PadButton::A.mask() | PadButton::Up.mask() | PadButton::Left.mask(),
            ..PadState::default()
        };
        pad.ly = 1.0;
        pad.rt = 0.5;
        let x = to_xbox(&pad);
        assert_eq!(x.buttons, xbtn::A | xbtn::UP | xbtn::LEFT);
        assert_eq!((x.ly, x.right_trigger), (32767, 128));
        let mut extras = Ds4Extras { battery_percent: 75, cable: true, ..Ds4Extras::default() };
        extras.touch[0] = Touch { active: true, id: 3, x: 1000, y: 1080 };
        let r = to_ds4(&pad, &extras);
        assert_eq!(r[0], 128);
        assert_eq!(r[1], 0, "stick vers le haut = 0 sur DS4");
        assert_eq!(r[4], 7 | 0x20, "haut-gauche + croix");
        assert_eq!(r[5], 0x08);
        assert_eq!(r[8], 128);
        assert_eq!(r[29], 7 | 0x10);
        assert_eq!(r[34], 3);
        assert!(r[38] & 0x80 != 0, "deuxième doigt levé");
        let y = (r[36] >> 4) as u16 | (r[37] as u16) << 4;
        assert_eq!(y, 943);
    }

    #[test]
    fn key_set() {
        let mut k = KeySet::default();
        k.insert(0x41);
        k.insert(0xFF);
        assert!(k.contains(0x41) && k.contains(0xFF) && !k.contains(0x42));
        assert_eq!(k.iter().collect::<Vec<_>>(), vec![0x41, 0xFF]);
    }

    #[test]
    fn response_path_spans_the_box() {
        let path = response_path(|x| response(x, 0.1, 0.0, 1.0, 1.0, Curve::Linear));
        assert!(path.starts_with("M 0.0 100.0 L 1.2 100.0"));
        assert!(path.ends_with("L 100.0 0.0"));
        // Zone morte : rien avant 10 %, puis la courbe monte.
        assert_eq!(response(0.05, 0.1, 0.0, 1.0, 1.0, Curve::Linear), 0.0);
        assert!((response(0.55, 0.1, 0.0, 1.0, 1.0, Curve::Linear) - 0.5).abs() < 1e-5);
        assert!((response(0.2, 0.1, 0.2, 1.0, 1.0, Curve::Linear) - (0.2 + 0.8 / 9.0)).abs() < 1e-5);
    }
}
