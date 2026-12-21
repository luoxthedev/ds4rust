//! Ce que la manette doit afficher : barre lumineuse, LED joueur, LED du micro,
//! vibrations et gâchettes adaptatives, à partir du profil et de l'état courant.
//!
//! Module sans API Windows, testé sur n'importe quel OS.

use crate::dualsense::{battery_led_pattern, player_led_pattern, Battery, OutputState, Power};
use crate::profile::{LightMode, LightSettings, MuteLed, PlayerLeds, Profile};

/// Informations utiles au calcul des lumières.
#[derive(Clone, Copy, Debug, Default)]
pub struct Context {
    pub battery: Option<Battery>,
    /// Numéro de joueur (1 à 4) donné par Windows ou par l'emplacement.
    pub player: Option<u32>,
    /// Couleur demandée par le jeu (sortie DualShock 4).
    pub game_color: Option<[u8; 3]>,
    /// Vibrations demandées par le jeu : gros moteur, petit moteur.
    pub game_rumble: (u8, u8),
    /// Test des vibrations depuis l'interface.
    pub test_rumble: bool,
    /// Seuil de batterie faible (%).
    pub low_battery: u8,
    /// Temps en secondes (horloge monotone).
    pub now: f64,
}

/// Les animations avancent par pas de 50 ms : assez fluide, sans inonder la manette de rapports.
fn quantize(now: f64) -> f64 {
    (now / 0.05).floor() * 0.05
}

fn hsv(h: f64) -> [u8; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let x = 1.0 - (h % 2.0 - 1.0).abs();
    let (r, g, b) = match h as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    [(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8]
}

fn lerp(a: [u8; 3], b: [u8; 3], t: f64) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let mut out = [0u8; 3];
    for i in 0..3 {
        out[i] = (a[i] as f64 + (b[i] as f64 - a[i] as f64) * t).round() as u8;
    }
    out
}

fn scale(c: [u8; 3], k: f64) -> [u8; 3] {
    let k = k.clamp(0.0, 1.0);
    [(c[0] as f64 * k).round() as u8, (c[1] as f64 * k).round() as u8, (c[2] as f64 * k).round() as u8]
}

/// Durée d'un cycle d'animation, en secondes.
fn cycle(l: &LightSettings) -> f64 {
    (l.rainbow_seconds as f64).max(0.2)
}

/// Onde douce de 0 à 1 puis retour à 0 sur une période.
fn wave(now: f64, period: f64) -> f64 {
    0.5 - 0.5 * (now / period * std::f64::consts::TAU).cos()
}

/// Couleur de la barre lumineuse.
pub fn lightbar(l: &LightSettings, ctx: &Context) -> [u8; 3] {
    let now = quantize(ctx.now);
    let low = ctx
        .battery
        .is_some_and(|b| b.power == Power::Discharging && b.percent <= ctx.low_battery && ctx.low_battery > 0);
    if l.flash_low_battery && low {
        // Clignote une fois par seconde avec la couleur « batterie faible ».
        let on = (now % 1.0) < 0.5;
        return if on { scale(l.low_color, l.brightness.max(30) as f64 / 100.0) } else { [0, 0, 0] };
    }
    let mut brightness = l.brightness as f64 / 100.0;
    let base = match (l.game_color, ctx.game_color) {
        (true, Some(c)) => c,
        _ => match l.mode {
            LightMode::Fixed => l.color,
            LightMode::Battery => {
                let b = ctx.battery.unwrap_or(Battery { percent: 100, power: Power::Full });
                if b.power == Power::Charging {
                    // Respiration lente pendant la charge.
                    brightness *= 0.35 + 0.65 * (0.5 + 0.5 * (now * std::f64::consts::PI).sin());
                }
                lerp(l.low_color, l.color, b.percent as f64 / 100.0)
            }
            LightMode::Rainbow => hsv(now / cycle(l)),
            LightMode::Breathing => {
                brightness *= 0.05 + 0.95 * wave(now, cycle(l));
                l.color
            }
            LightMode::Gradient => lerp(l.color, l.color2, wave(now, cycle(l))),
            LightMode::Strobe => {
                if (now / cycle(l)).fract() < 0.5 {
                    l.color
                } else {
                    l.color2
                }
            }
            LightMode::Off => [0, 0, 0],
        },
    };
    scale(base, brightness)
}

pub fn player_leds(l: &LightSettings, ctx: &Context) -> u8 {
    match l.player_leds {
        PlayerLeds::Player => ctx.player.map(player_led_pattern).unwrap_or(0),
        PlayerLeds::Battery => ctx.battery.map(|b| battery_led_pattern(b.percent)).unwrap_or(0),
        PlayerLeds::Off => 0,
    }
}

/// État complet à envoyer à la manette.
pub fn output_state(profile: &Profile, ctx: &Context) -> OutputState {
    let (mut big, mut small) = if profile.rumble.enabled { ctx.game_rumble } else { (0, 0) };
    if ctx.test_rumble {
        (big, small) = (200, 200);
    }
    let k = profile.rumble.strength as u32;
    OutputState {
        rumble_left: (big as u32 * k / 100).min(255) as u8,
        rumble_right: (small as u32 * k / 100).min(255) as u8,
        lightbar: lightbar(&profile.light, ctx),
        player_leds: player_leds(&profile.light, ctx),
        mute_led: match profile.light.mute_led {
            MuteLed::Off => 0,
            MuteLed::On => 1,
            MuteLed::Pulse => 2,
        },
        trigger_left: profile.l2.effect.encode(),
        trigger_right: profile.r2.effect.encode(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(percent: u8, power: Power) -> Context {
        Context { battery: Some(Battery { percent, power }), low_battery: 15, ..Context::default() }
    }

    #[test]
    fn fixed_color_and_brightness() {
        let mut l = LightSettings { color: [200, 100, 0], brightness: 50, ..LightSettings::default() };
        assert_eq!(lightbar(&l, &ctx(80, Power::Discharging)), [100, 50, 0]);
        l.mode = LightMode::Off;
        assert_eq!(lightbar(&l, &ctx(80, Power::Discharging)), [0, 0, 0]);
    }

    #[test]
    fn battery_gradient() {
        let l = LightSettings {
            mode: LightMode::Battery,
            color: [0, 255, 0],
            low_color: [255, 0, 0],
            ..LightSettings::default()
        };
        assert_eq!(lightbar(&l, &ctx(100, Power::Full)), [0, 255, 0]);
        assert_eq!(lightbar(&l, &ctx(55, Power::Discharging)), [115, 140, 0]);
    }

    #[test]
    fn low_battery_flashes() {
        let l = LightSettings::default();
        let mut c = ctx(5, Power::Discharging);
        c.now = 0.2;
        assert_eq!(lightbar(&l, &c), l.low_color);
        c.now = 0.7;
        assert_eq!(lightbar(&l, &c), [0, 0, 0]);
        // En charge : pas de clignotement.
        c.battery = Some(Battery { percent: 5, power: Power::Charging });
        assert_eq!(lightbar(&l, &c), l.color);
    }

    #[test]
    fn game_color_wins_when_allowed() {
        let mut l = LightSettings::default();
        let mut c = ctx(80, Power::Discharging);
        c.game_color = Some([1, 2, 3]);
        assert_eq!(lightbar(&l, &c), [1, 2, 3]);
        l.game_color = false;
        assert_eq!(lightbar(&l, &c), l.color);
    }

    #[test]
    fn rainbow_cycles() {
        let l = LightSettings { mode: LightMode::Rainbow, rainbow_seconds: 6.0, ..LightSettings::default() };
        let mut c = ctx(80, Power::Discharging);
        c.now = 0.0;
        assert_eq!(lightbar(&l, &c), [255, 0, 0]);
        c.now = 2.0;
        assert_eq!(lightbar(&l, &c), [0, 255, 0]);
    }

    #[test]
    fn rumble_strength_and_leds() {
        let mut p = Profile::default();
        let mut c = ctx(50, Power::Discharging);
        c.game_rumble = (200, 100);
        c.player = Some(2);
        p.rumble.strength = 150;
        let s = output_state(&p, &c);
        assert_eq!((s.rumble_left, s.rumble_right), (255, 150));
        assert_eq!(s.player_leds, 0b01010);
        p.rumble.enabled = false;
        assert_eq!(output_state(&p, &c).rumble_left, 0);
        p.light.player_leds = PlayerLeds::Battery;
        assert_eq!(output_state(&p, &c).player_leds, 0b00111);
    }

    #[test]
    fn gradient_breathing_and_strobe() {
        let l = LightSettings {
            mode: LightMode::Gradient,
            color: [255, 0, 0],
            color2: [0, 0, 255],
            rainbow_seconds: 4.0,
            flash_low_battery: false,
            ..LightSettings::default()
        };
        let at = |t: f64, l: &LightSettings| lightbar(l, &Context { now: t, ..ctx(80, Power::Discharging) });
        assert_eq!(at(0.0, &l), [255, 0, 0]);
        assert_eq!(at(2.0, &l), [0, 0, 255]);
        let b = LightSettings { mode: LightMode::Breathing, ..l };
        assert!(at(0.0, &b)[0] < 20 && at(2.0, &b)[0] == 255);
        let s = LightSettings { mode: LightMode::Strobe, rainbow_seconds: 1.0, ..l };
        assert_eq!(at(0.1, &s), [255, 0, 0]);
        assert_eq!(at(0.6, &s), [0, 0, 255]);
    }
}
