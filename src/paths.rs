//! Petites conversions de chaînes utilisées avec HidHide et les chemins de
//! périphériques Windows. Sans dépendance Windows, donc testables partout.

/// `\\?\hid#vid_054c&pid_0ce6&mi_03#7&1a2b&0&0000#{4d1e55b2-...}`
/// devient `HID\VID_054C&PID_0CE6&MI_03\7&1A2B&0&0000`.
/// Sert de solution de repli si Windows ne donne pas l'identifiant directement.
pub fn instance_id_from_interface_path(path: &str) -> Option<String> {
    let rest = path.strip_prefix(r"\\?\").or_else(|| path.strip_prefix(r"\\.\"))?;
    let end = rest.rfind("#{")?;
    let id = rest[..end].replace('#', "\\").to_uppercase();
    (!id.is_empty()).then_some(id)
}

/// Sépare `E:\dossier\app.exe` en (`E:`, `\dossier\app.exe`).
pub fn split_drive(path: &str) -> Option<(&str, &str)> {
    let bytes = path.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        Some((&path[..2], &path[2..]))
    } else {
        None
    }
}

/// Liste de chaînes en MULTI_SZ UTF-16 : chaque chaîne terminée par un zéro,
/// puis un zéro final (une liste vide donne un seul zéro).
pub fn to_multi_sz(items: &[String]) -> Vec<u16> {
    let mut out = Vec::new();
    for item in items {
        out.extend(item.encode_utf16());
        out.push(0);
    }
    out.push(0);
    out
}

pub fn from_multi_sz(buf: &[u16]) -> Vec<String> {
    buf.split(|&c| c == 0).take_while(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

pub fn contains_ignore_case(list: &[String], item: &str) -> bool {
    list.iter().any(|e| eq_ignore_case(e, item))
}

pub fn eq_ignore_case(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_id_usb() {
        let p = r"\\?\hid#vid_054c&pid_0ce6&mi_03#7&1a2b3c4d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(instance_id_from_interface_path(p).unwrap(), r"HID\VID_054C&PID_0CE6&MI_03\7&1A2B3C4D&0&0000");
    }

    #[test]
    fn instance_id_bluetooth() {
        let p = r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#9&2f0b1a2&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(
            instance_id_from_interface_path(p).unwrap(),
            r"HID\{00001124-0000-1000-8000-00805F9B34FB}_VID&0002054C_PID&0CE6\9&2F0B1A2&0&0000"
        );
    }

    #[test]
    fn instance_id_rejects_garbage() {
        assert_eq!(instance_id_from_interface_path("hello"), None);
        assert_eq!(instance_id_from_interface_path(r"\\?\#{x}"), None);
    }

    #[test]
    fn drive_split() {
        assert_eq!(split_drive(r"D:\Jeux\DS4Rust\ds4rust.exe"), Some(("D:", r"\Jeux\DS4Rust\ds4rust.exe")));
        assert_eq!(split_drive(r"\\server\share\a.exe"), None);
    }

    #[test]
    fn multi_sz_round_trip() {
        let items = vec!["a".to_string(), r"HID\VID_054C".to_string()];
        let w = to_multi_sz(&items);
        assert_eq!(*w.last().unwrap(), 0);
        assert_eq!(w[w.len() - 2], 0);
        assert_eq!(from_multi_sz(&w), items);
        assert_eq!(to_multi_sz(&[]), vec![0]);
        assert!(from_multi_sz(&[0, 0]).is_empty());
        assert!(from_multi_sz(&[]).is_empty());
    }

    #[test]
    fn case_insensitive_contains() {
        let list = vec![r"\Device\HarddiskVolume3\Jeux\DS4Rust.exe".to_string()];
        assert!(contains_ignore_case(&list, r"\device\harddiskvolume3\jeux\ds4rust.EXE"));
        assert!(!contains_ignore_case(&list, r"\device\harddiskvolume3\jeux\autre.exe"));
    }
}
