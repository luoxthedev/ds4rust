//! Simulation du clavier et de la souris avec `SendInput`.
//!
//! Les touches sont envoyées par code de balayage (scan code), ce que les jeux
//! lisent le mieux ; les touches multimédia passent par leur code virtuel.
//! Un seul appel à `SendInput` par rapport de la manette, et seulement quand
//! quelque chose change.

use std::mem::size_of;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MAPVK_VK_TO_VSC_EX, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
};

use crate::keys;
use crate::mapping::{mouse_bit, Frame, KeySet};

/// Marque les évènements envoyés par DS4Rust.
const EXTRA_INFO: usize = 0x4453_3452;

pub struct InputSim {
    keys: KeySet,
    buttons: u8,
    batch: Vec<INPUT>,
}

impl InputSim {
    pub fn new() -> Self {
        InputSim { keys: KeySet::default(), buttons: 0, batch: Vec::with_capacity(16) }
    }

    /// Applique une trame : touches et boutons qui changent, déplacement, molette.
    pub fn apply(&mut self, frame: &Frame) {
        self.set_keys(&frame.keys);
        self.set_buttons(frame.mouse_buttons);
        if frame.mouse_dx != 0 || frame.mouse_dy != 0 {
            self.batch.push(mouse(frame.mouse_dx, frame.mouse_dy, 0, MOUSEEVENTF_MOVE));
        }
        if frame.wheel != 0 {
            self.batch.push(mouse(0, 0, frame.wheel as u32, MOUSEEVENTF_WHEEL));
        }
        self.flush();
    }

    /// Relâche toutes les touches et tous les boutons enfoncés.
    pub fn release_all(&mut self) {
        self.set_keys(&KeySet::default());
        self.set_buttons(0);
        self.flush();
    }

    fn set_keys(&mut self, wanted: &KeySet) {
        if *wanted == self.keys {
            return;
        }
        let held = self.keys;
        for vk in held.iter().filter(|&vk| !wanted.contains(vk)) {
            self.batch.push(key(vk, true));
        }
        for vk in wanted.iter().filter(|&vk| !held.contains(vk)) {
            self.batch.push(key(vk, false));
        }
        self.keys = *wanted;
    }

    fn set_buttons(&mut self, wanted: u8) {
        let changed = self.buttons ^ wanted;
        if changed == 0 {
            return;
        }
        const XBUTTON1: u32 = 1;
        const XBUTTON2: u32 = 2;
        let table = [
            (mouse_bit::LEFT, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
            (mouse_bit::RIGHT, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
            (mouse_bit::MIDDLE, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
            (mouse_bit::BACK, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, XBUTTON1),
            (mouse_bit::FORWARD, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, XBUTTON2),
        ];
        for (bit, down, up, data) in table {
            if changed & bit != 0 {
                let flag = if wanted & bit != 0 { down } else { up };
                self.batch.push(mouse(0, 0, data, flag));
            }
        }
        self.buttons = wanted;
    }

    fn flush(&mut self) {
        if self.batch.is_empty() {
            return;
        }
        unsafe { SendInput(self.batch.len() as u32, self.batch.as_ptr(), size_of::<INPUT>() as i32) };
        self.batch.clear();
    }
}

impl Drop for InputSim {
    fn drop(&mut self) {
        self.release_all();
    }
}

fn key(vk: u16, up: bool) -> INPUT {
    let mut flags = if up { KEYEVENTF_KEYUP } else { 0 };
    let mut w_vk = vk;
    let mut scan = 0u16;
    if keys::is_media(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    } else {
        let code = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC_EX) };
        if code != 0 {
            w_vk = 0;
            scan = (code & 0xFF) as u16;
            flags |= KEYEVENTF_SCANCODE;
            if matches!(code & 0xFF00, 0xE000 | 0xE100) {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
        }
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: w_vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: EXTRA_INFO },
        },
    }
}

fn mouse(dx: i32, dy: i32, data: u32, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx, dy, mouseData: data, dwFlags: flags, time: 0, dwExtraInfo: EXTRA_INFO },
        },
    }
}
