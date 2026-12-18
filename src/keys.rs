//! Touches du clavier proposées dans les profils (codes de touche virtuelle Windows).
//!
//! Les lettres suivent la disposition du clavier de l'utilisateur : « Z » est la
//! touche marquée Z (en AZERTY, celle du haut à gauche).

pub struct KeyInfo {
    pub vk: u16,
    pub label: &'static str,
}

const fn k(vk: u16, label: &'static str) -> KeyInfo {
    KeyInfo { vk, label }
}

/// Liste affichée dans l'interface, dans cet ordre.
pub const KEYS: &[KeyInfo] = &[
    k(0x41, "A"),
    k(0x42, "B"),
    k(0x43, "C"),
    k(0x44, "D"),
    k(0x45, "E"),
    k(0x46, "F"),
    k(0x47, "G"),
    k(0x48, "H"),
    k(0x49, "I"),
    k(0x4A, "J"),
    k(0x4B, "K"),
    k(0x4C, "L"),
    k(0x4D, "M"),
    k(0x4E, "N"),
    k(0x4F, "O"),
    k(0x50, "P"),
    k(0x51, "Q"),
    k(0x52, "R"),
    k(0x53, "S"),
    k(0x54, "T"),
    k(0x55, "U"),
    k(0x56, "V"),
    k(0x57, "W"),
    k(0x58, "X"),
    k(0x59, "Y"),
    k(0x5A, "Z"),
    k(0x30, "0"),
    k(0x31, "1"),
    k(0x32, "2"),
    k(0x33, "3"),
    k(0x34, "4"),
    k(0x35, "5"),
    k(0x36, "6"),
    k(0x37, "7"),
    k(0x38, "8"),
    k(0x39, "9"),
    k(0x20, "Espace"),
    k(0x0D, "Entrée"),
    k(0x1B, "Échap"),
    k(0x09, "Tab"),
    k(0x08, "Retour arrière"),
    k(0xA0, "Maj gauche"),
    k(0xA1, "Maj droite"),
    k(0xA2, "Ctrl gauche"),
    k(0xA3, "Ctrl droit"),
    k(0xA4, "Alt"),
    k(0xA5, "Alt Gr"),
    k(0x5B, "Windows"),
    k(0x26, "Flèche haut"),
    k(0x28, "Flèche bas"),
    k(0x25, "Flèche gauche"),
    k(0x27, "Flèche droite"),
    k(0x70, "F1"),
    k(0x71, "F2"),
    k(0x72, "F3"),
    k(0x73, "F4"),
    k(0x74, "F5"),
    k(0x75, "F6"),
    k(0x76, "F7"),
    k(0x77, "F8"),
    k(0x78, "F9"),
    k(0x79, "F10"),
    k(0x7A, "F11"),
    k(0x7B, "F12"),
    k(0x2D, "Inser"),
    k(0x2E, "Suppr"),
    k(0x24, "Début"),
    k(0x23, "Fin"),
    k(0x21, "Page précédente"),
    k(0x22, "Page suivante"),
    k(0x14, "Verr. Maj"),
    k(0x2C, "Impr. écran"),
    k(0x60, "Pavé num. 0"),
    k(0x61, "Pavé num. 1"),
    k(0x62, "Pavé num. 2"),
    k(0x63, "Pavé num. 3"),
    k(0x64, "Pavé num. 4"),
    k(0x65, "Pavé num. 5"),
    k(0x66, "Pavé num. 6"),
    k(0x67, "Pavé num. 7"),
    k(0x68, "Pavé num. 8"),
    k(0x69, "Pavé num. 9"),
    k(0x6B, "Pavé num. +"),
    k(0x6D, "Pavé num. −"),
    k(0x6A, "Pavé num. ×"),
    k(0x6F, "Pavé num. ÷"),
    k(0xAF, "Volume +"),
    k(0xAE, "Volume −"),
    k(0xAD, "Couper le son"),
    k(0xB3, "Lecture / pause"),
    k(0xB0, "Piste suivante"),
    k(0xB1, "Piste précédente"),
];

#[cfg(test)]
pub fn index_of(vk: u16) -> Option<usize> {
    KEYS.iter().position(|k| k.vk == vk)
}

pub fn label(vk: u16) -> String {
    match KEYS.iter().find(|k| k.vk == vk) {
        Some(k) => k.label.to_string(),
        None => format!("Touche 0x{vk:02X}"),
    }
}

/// Touches multimédia : envoyées par leur code virtuel uniquement.
pub fn is_media(vk: u16) -> bool {
    (0xA6..=0xB7).contains(&vk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique() {
        for (i, a) in KEYS.iter().enumerate() {
            assert_eq!(index_of(a.vk), Some(i), "{}", a.label);
        }
        assert_eq!(label(0x41), "A");
        assert_eq!(label(0xE9), "Touche 0xE9");
        assert!(is_media(0xAF) && !is_media(0x41));
    }
}
