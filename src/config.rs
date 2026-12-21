//! Réglages de l'application et bibliothèque de profils, dans `%APPDATA%\DS4Rust` :
//! - `settings.ini` : réglages (clé=valeur) ;
//! - `profiles\<nom>.ini` : un fichier par profil.
//!
//! Module sans API Windows (fichiers seulement), testé sur n'importe quel OS.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::profile::{sanitize_name, LightPreset, Profile};

pub const DEFAULT_PROFILE: &str = "Par défaut";
pub const MAX_SLOTS: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Dark, Theme::Light];

    pub fn key(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Dark => "dark",
            Theme::Light => "light",
        }
    }
}

/// Profil choisi automatiquement quand un programme est au premier plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoRule {
    /// Nom de l'exécutable (`jeu.exe`) ou chemin complet.
    pub program: String,
    pub profile: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Masquer la vraie manette aux jeux avec HidHide pendant que DS4Rust tourne.
    pub hide_controller: bool,
    /// Entrées que DS4Rust a ajoutées à la liste de masquage de HidHide
    /// (retirées à la fermeture, même après un plantage précédent).
    pub hidhide_added: Vec<String>,
    /// DS4Rust a activé le masquage global de HidHide (désactivé à la fermeture).
    pub hidhide_activated: bool,
    /// La bulle « DS4Rust continue en arrière-plan » a déjà été montrée.
    pub tray_hint_shown: bool,
    /// Lancé normalement, DS4Rust démarre directement dans la zone de notification.
    pub start_minimized: bool,
    /// Fermer la fenêtre range DS4Rust dans la zone de notification (sinon : quitte).
    pub close_to_tray: bool,
    /// Bulles de notification (connexion, batterie faible, changement de profil).
    pub notifications: bool,
    /// Seuil de batterie faible, en %.
    pub low_battery: u8,
    /// Déconnexion Bluetooth après ce nombre de minutes sans activité (0 = jamais).
    pub bt_idle_minutes: u32,
    /// Serveur DSU (gyroscope pour Cemu, Yuzu, Dolphin…).
    pub dsu_enabled: bool,
    pub dsu_port: u16,
    pub theme: Theme,
    /// Profil de chaque emplacement de manette.
    pub slot_profiles: [String; MAX_SLOTS],
    pub auto_profiles: bool,
    pub auto_rules: Vec<AutoRule>,
    /// Ambiances lumineuses enregistrées par l'utilisateur.
    pub light_presets: Vec<LightPreset>,
    /// Chercher, télécharger et installer les nouvelles versions tout seul.
    pub auto_update: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hide_controller: true,
            hidhide_added: Vec::new(),
            hidhide_activated: false,
            tray_hint_shown: false,
            start_minimized: false,
            close_to_tray: true,
            notifications: true,
            low_battery: 20,
            bt_idle_minutes: 0,
            dsu_enabled: false,
            dsu_port: crate::dsu::DEFAULT_PORT,
            theme: Theme::System,
            slot_profiles: std::array::from_fn(|_| DEFAULT_PROFILE.to_string()),
            auto_profiles: true,
            auto_rules: Vec::new(),
            light_presets: Vec::new(),
            auto_update: true,
        }
    }
}

fn flag(v: &str) -> bool {
    v == "1" || v.eq_ignore_ascii_case("true")
}

impl Settings {
    pub fn slot_profile(&self, slot: usize) -> &str {
        match self.slot_profiles.get(slot) {
            Some(name) if !name.is_empty() => name,
            _ => DEFAULT_PROFILE,
        }
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let mut line = |k: &str, v: String| {
            out.push_str(k);
            out.push('=');
            out.push_str(&v);
            out.push_str("\r\n");
        };
        line("hide_controller", (self.hide_controller as u8).to_string());
        line("hidhide_added", self.hidhide_added.join("|"));
        line("hidhide_activated", (self.hidhide_activated as u8).to_string());
        line("tray_hint_shown", (self.tray_hint_shown as u8).to_string());
        line("start_minimized", (self.start_minimized as u8).to_string());
        line("close_to_tray", (self.close_to_tray as u8).to_string());
        line("notifications", (self.notifications as u8).to_string());
        line("low_battery", self.low_battery.to_string());
        line("bt_idle_minutes", self.bt_idle_minutes.to_string());
        line("dsu_enabled", (self.dsu_enabled as u8).to_string());
        line("dsu_port", self.dsu_port.to_string());
        line("theme", self.theme.key().to_string());
        for (i, p) in self.slot_profiles.iter().enumerate() {
            line(&format!("slot{}_profile", i + 1), p.clone());
        }
        line("auto_profiles", (self.auto_profiles as u8).to_string());
        line("auto_update", (self.auto_update as u8).to_string());
        for r in &self.auto_rules {
            line("auto_rule", format!("{}|{}", r.program, r.profile));
        }
        for p in &self.light_presets {
            line("light_preset", p.to_text());
        }
        out
    }

    pub fn from_text(text: &str) -> Settings {
        let mut s = Settings::default();
        for raw in text.lines() {
            let Some((key, value)) = raw.split_once('=') else { continue };
            let (key, value) = (key.trim(), value.trim());
            match key {
                "hide_controller" => s.hide_controller = flag(value),
                "hidhide_added" => {
                    s.hidhide_added = value.split('|').filter(|v| !v.is_empty()).map(str::to_string).collect()
                }
                "hidhide_activated" => s.hidhide_activated = flag(value),
                "tray_hint_shown" => s.tray_hint_shown = flag(value),
                "start_minimized" => s.start_minimized = flag(value),
                "close_to_tray" => s.close_to_tray = flag(value),
                "notifications" => s.notifications = flag(value),
                "low_battery" => {
                    if let Ok(v) = value.parse::<u8>() {
                        s.low_battery = v.min(50);
                    }
                }
                "bt_idle_minutes" => {
                    if let Ok(v) = value.parse::<u32>() {
                        s.bt_idle_minutes = v.min(240);
                    }
                }
                "dsu_enabled" => s.dsu_enabled = flag(value),
                "dsu_port" => {
                    if let Ok(v) = value.parse::<u16>() {
                        if v >= 1024 {
                            s.dsu_port = v;
                        }
                    }
                }
                "theme" => {
                    if let Some(t) = Theme::ALL.iter().find(|t| t.key() == value) {
                        s.theme = *t;
                    }
                }
                "auto_profiles" => s.auto_profiles = flag(value),
                "auto_update" => s.auto_update = flag(value),
                "light_preset" => {
                    if let Some(p) = LightPreset::from_text(value) {
                        s.light_presets.push(p);
                    }
                }
                "auto_rule" => {
                    if let Some((program, profile)) = value.split_once('|') {
                        let (program, profile) = (program.trim(), sanitize_name(profile));
                        if !program.is_empty() && !profile.is_empty() {
                            s.auto_rules.push(AutoRule { program: program.to_string(), profile });
                        }
                    }
                }
                _ => {
                    let slot = key
                        .strip_prefix("slot")
                        .and_then(|k| k.strip_suffix("_profile"))
                        .and_then(|n| n.parse::<usize>().ok());
                    if let Some(n) = slot.filter(|n| (1..=MAX_SLOTS).contains(n)) {
                        let name = sanitize_name(value);
                        if !name.is_empty() {
                            s.slot_profiles[n - 1] = name;
                        }
                    }
                }
            }
        }
        s
    }

    /// Un profil a été renommé : met à jour les emplacements et les règles.
    pub fn rename_profile(&mut self, old: &str, new: &str) {
        for p in self.slot_profiles.iter_mut().chain(self.auto_rules.iter_mut().map(|r| &mut r.profile)) {
            if same_name(p, old) {
                *p = new.to_string();
            }
        }
    }

    /// Un profil a été supprimé : les emplacements reviennent au profil par défaut
    /// et les règles qui l'utilisaient disparaissent.
    pub fn forget_profile(&mut self, name: &str) {
        for p in self.slot_profiles.iter_mut() {
            if same_name(p, name) {
                *p = DEFAULT_PROFILE.to_string();
            }
        }
        self.auto_rules.retain(|r| !same_name(&r.profile, name));
    }
}

/// Deux noms de profil désignent-ils le même fichier ? (Windows ignore la casse.)
pub fn same_name(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

fn normalize(path: &str) -> String {
    path.trim().replace('/', "\\").to_lowercase()
}

fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// Profil à utiliser pour ce programme : la première règle qui correspond gagne.
pub fn match_auto_rule<'a>(rules: &'a [AutoRule], exe_path: &str) -> Option<&'a str> {
    let exe = normalize(exe_path);
    let exe_name = file_name(&exe);
    let exe_stem = exe_name.strip_suffix(".exe").unwrap_or(exe_name);
    rules.iter().find_map(|r| {
        let wanted = normalize(&r.program);
        if wanted.is_empty() {
            return None;
        }
        let hit = if wanted.contains('\\') { wanted == exe } else { wanted == exe_name || wanted == exe_stem };
        hit.then_some(r.profile.as_str())
    })
}

/// Dossier des données de DS4Rust (`%APPDATA%\DS4Rust`).
pub fn app_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("DS4Rust"))
}

static SETTINGS: OnceLock<Mutex<Settings>> = OnceLock::new();

fn cell() -> &'static Mutex<Settings> {
    SETTINGS.get_or_init(|| {
        let s = app_dir()
            .and_then(|d| fs::read_to_string(d.join("settings.ini")).ok())
            .map(|t| Settings::from_text(&t))
            .unwrap_or_default();
        Mutex::new(s)
    })
}

/// Copie des réglages actuels.
pub fn settings() -> Settings {
    cell().lock().map(|s| s.clone()).unwrap_or_default()
}

/// Modifie les réglages et les enregistre si quelque chose a changé.
/// Renvoie `true` en cas de changement.
pub fn update_settings(f: impl FnOnce(&mut Settings)) -> bool {
    let Ok(mut s) = cell().lock() else { return false };
    let before = s.clone();
    f(&mut s);
    if *s == before {
        return false;
    }
    if let Some(dir) = app_dir() {
        let _ = fs::create_dir_all(&dir);
        if let Err(e) = write_atomic(&dir.join("settings.ini"), &s.to_text()) {
            crate::log_warn!("Impossible d'enregistrer les réglages : {e}");
        }
    }
    true
}

/// Écrit dans un fichier temporaire puis le renomme : jamais de fichier à moitié écrit.
fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

/// Bibliothèque de profils : un fichier `.ini` par profil.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Store {
        Store { dir }
    }

    /// `%APPDATA%\DS4Rust\profiles` (ou `profiles` à côté de l'exécutable en secours).
    pub fn open_default() -> Store {
        let dir = app_dir().map(|d| d.join("profiles")).unwrap_or_else(|| PathBuf::from("profiles"));
        Store::new(dir)
    }

    #[cfg(test)]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.ini"))
    }

    pub fn exists(&self, name: &str) -> bool {
        !name.is_empty() && self.path(name).is_file()
    }

    /// Noms des profils, triés ; crée le profil par défaut s'il manque.
    pub fn list(&self) -> Vec<String> {
        if !self.exists(DEFAULT_PROFILE) {
            let _ = self.save(DEFAULT_PROFILE, &Profile::default());
        }
        let mut names: Vec<String> = fs::read_dir(&self.dir)
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|e| {
                        let path = e.path();
                        let is_ini = path.extension().is_some_and(|x| x.eq_ignore_ascii_case("ini"));
                        if !is_ini {
                            return None;
                        }
                        path.file_stem().and_then(|s| s.to_str()).map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !names.iter().any(|n| n == DEFAULT_PROFILE) {
            names.push(DEFAULT_PROFILE.to_string());
        }
        names.sort_by(|a, b| {
            // Le profil par défaut en premier, puis ordre alphabétique.
            (a != DEFAULT_PROFILE).cmp(&(b != DEFAULT_PROFILE)).then_with(|| a.to_lowercase().cmp(&b.to_lowercase()))
        });
        names
    }

    /// Charge un profil (profil standard s'il n'existe pas ou est illisible).
    pub fn load(&self, name: &str) -> Profile {
        fs::read_to_string(self.path(name)).map(|t| Profile::from_text(&t)).unwrap_or_default()
    }

    pub fn save(&self, name: &str, profile: &Profile) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        write_atomic(&self.path(name), &profile.to_text())
    }

    /// Nom libre à partir de `base` : « Jeu », « Jeu 2 », « Jeu 3 »…
    pub fn unique_name(&self, base: &str) -> String {
        let base = sanitize_name(base);
        let base = if base.is_empty() { "Profil".to_string() } else { base };
        if !self.exists(&base) {
            return base;
        }
        (2..1000)
            .map(|i| {
                let suffix = format!(" {i}");
                let room = 40usize.saturating_sub(suffix.chars().count());
                let head: String = base.chars().take(room).collect();
                format!("{}{suffix}", head.trim_end())
            })
            .find(|n| !self.exists(n))
            .unwrap_or(base)
    }

    /// Crée un profil (copie de `from`) sous un nom libre proche de `wanted`.
    pub fn create(&self, wanted: &str, from: &Profile) -> Result<String, String> {
        let name = self.unique_name(wanted);
        self.save(&name, from).map_err(|e| format!("Impossible de créer le profil : {e}"))?;
        Ok(name)
    }

    pub fn rename(&self, old: &str, new: &str) -> Result<String, String> {
        if old == DEFAULT_PROFILE {
            return Err("Le profil par défaut ne peut pas être renommé.".into());
        }
        let new = sanitize_name(new);
        if new.is_empty() {
            return Err("Nom de profil vide ou invalide.".into());
        }
        if new == old {
            return Ok(new);
        }
        let only_case = same_name(&new, old);
        if !only_case && self.exists(&new) {
            return Err(format!("Un profil « {new} » existe déjà."));
        }
        if only_case {
            // Windows ne distingue pas les majuscules : passage par un nom temporaire.
            let tmp = self.dir.join(format!("{old}.renaming"));
            fs::rename(self.path(old), &tmp).and_then(|_| fs::rename(&tmp, self.path(&new)))
        } else {
            fs::rename(self.path(old), self.path(&new))
        }
        .map_err(|e| format!("Impossible de renommer le profil : {e}"))?;
        Ok(new)
    }

    pub fn delete(&self, name: &str) -> Result<(), String> {
        if name == DEFAULT_PROFILE {
            return Err("Le profil par défaut ne peut pas être supprimé.".into());
        }
        fs::remove_file(self.path(name)).map_err(|e| format!("Impossible de supprimer le profil : {e}"))
    }

    /// Copie un fichier de profil dans la bibliothèque.
    pub fn import(&self, file: &Path) -> Result<String, String> {
        let text = fs::read_to_string(file).map_err(|e| format!("Lecture impossible : {e}"))?;
        if !text.lines().any(|l| l.contains('=')) {
            return Err("Ce fichier n'est pas un profil DS4Rust.".into());
        }
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("Profil importé");
        self.create(stem, &Profile::from_text(&text))
    }

    pub fn export(&self, name: &str, file: &Path) -> Result<(), String> {
        fs::write(file, self.load(name).to_text()).map_err(|e| format!("Écriture impossible : {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("ds4rust-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Store::new(dir)
    }

    #[test]
    fn settings_round_trip() {
        let mut s = Settings {
            hidhide_added: vec!["HID\\VID_054C&PID_0CE6\\1".into(), "X".into()],
            low_battery: 15,
            bt_idle_minutes: 10,
            dsu_enabled: true,
            dsu_port: 26761,
            theme: Theme::Dark,
            auto_update: false,
            ..Settings::default()
        };
        s.slot_profiles[2] = "Course".into();
        s.auto_rules.push(AutoRule { program: "C:\\Jeux\\forza.exe".into(), profile: "Course".into() });
        s.auto_rules.push(AutoRule { program: "eldenring.exe".into(), profile: "Souls".into() });
        let mut preset = crate::profile::LightPreset::builtin()[2].clone();
        preset.name = "Mon feu".into();
        s.light_presets.push(preset);
        assert_eq!(Settings::from_text(&s.to_text()), s);
        assert_eq!(Settings::from_text(""), Settings::default());
    }

    #[test]
    fn rename_and_forget_profiles() {
        let mut s = Settings::default();
        s.slot_profiles[1] = "Jeu".into();
        s.auto_rules.push(AutoRule { program: "a.exe".into(), profile: "Jeu".into() });
        s.rename_profile("Jeu", "Jeu 2");
        assert_eq!(s.slot_profiles[1], "Jeu 2");
        assert_eq!(s.auto_rules[0].profile, "Jeu 2");
        s.forget_profile("jeu 2");
        assert_eq!(s.slot_profiles[1], DEFAULT_PROFILE);
        assert!(s.auto_rules.is_empty());
    }

    #[test]
    fn auto_rules_match_name_or_path() {
        let rules = vec![
            AutoRule { program: "C:/Jeux/Forza/forza.exe".into(), profile: "Course".into() },
            AutoRule { program: "EldenRing.exe".into(), profile: "Souls".into() },
            AutoRule { program: "cemu".into(), profile: "Gyro".into() },
        ];
        assert_eq!(match_auto_rule(&rules, r"C:\Jeux\Forza\FORZA.exe"), Some("Course"));
        assert_eq!(match_auto_rule(&rules, r"D:\Autre\forza.exe"), None);
        assert_eq!(match_auto_rule(&rules, r"D:\Steam\eldenring.exe"), Some("Souls"));
        assert_eq!(match_auto_rule(&rules, r"E:\Emu\Cemu.exe"), Some("Gyro"));
        assert_eq!(match_auto_rule(&rules, r"C:\Windows\explorer.exe"), None);
    }

    #[test]
    fn store_create_rename_delete() {
        let store = temp_store("store");
        let names = store.list();
        assert_eq!(names, vec![DEFAULT_PROFILE.to_string()]);
        let mut p = Profile::default();
        p.rumble.strength = 150;
        let a = store.create("Course", &p).unwrap();
        let b = store.create("Course", &p).unwrap();
        assert_eq!((a.as_str(), b.as_str()), ("Course", "Course 2"));
        assert_eq!(store.load("Course 2").rumble.strength, 150);
        assert!(store.rename("Course 2", "Course").is_err());
        assert_eq!(store.rename("Course 2", "Rallye/?").unwrap(), "Rallye");
        assert_eq!(store.rename("Rallye", "rallye").unwrap(), "rallye");
        assert!(store.delete(DEFAULT_PROFILE).is_err());
        store.delete("Course").unwrap();
        assert_eq!(store.list(), vec![DEFAULT_PROFILE.to_string(), "rallye".to_string()]);
        let file = store.dir().join("export.txt");
        store.export("rallye", &file).unwrap();
        assert_eq!(store.import(&file).unwrap(), "export");
        let _ = fs::remove_dir_all(store.dir());
    }
}
