//! Mises à jour automatiques depuis les versions publiées sur GitHub.
//!
//! 1. `github.com/<dépôt>/releases/latest` redirige vers la page de la dernière version :
//!    son adresse donne le numéro (pas d'API, pas de limite de requêtes).
//! 2. Si elle est plus récente, on télécharge `SHA256SUMS.txt` puis `ds4rust.exe` de cette
//!    version, et on vérifie l'empreinte SHA-256 avant de garder le fichier.
//! 3. Le nouvel exécutable attend à côté de l'actuel (`ds4rust.exe.update`) et le remplace
//!    quand DS4Rust se ferme (ou tout de suite avec « Redémarrer »). Windows autorise à
//!    renommer un exécutable en cours d'utilisation : l'ancien devient `ds4rust.exe.old`,
//!    supprimé au lancement suivant.
//!
//! Les fonctions de calcul (versions, empreintes) sont testées sur n'importe quel OS.

pub const REPO: &str = "luoxthedev/ds4rust";
/// Nom du fichier publié avec chaque version.
pub const ASSET: &str = "ds4rust.exe";

/// Où en est la recherche de mise à jour.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Downloading(String),
    /// Version téléchargée et vérifiée, installée à la fermeture.
    Ready(String),
    Failed(String),
}

/// `"v1.2.3"` ou `"1.2.3"` en `[1, 2, 3]` (les numéros manquants valent 0).
pub fn parse_version(text: &str) -> Option<[u32; 3]> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let core = text.split(['-', '+']).next()?;
    let mut out = [0u32; 3];
    let mut parts = core.split('.');
    for slot in out.iter_mut() {
        match parts.next() {
            Some(p) => *slot = p.parse().ok()?,
            None => break,
        }
    }
    if parts.next().is_some() {
        return None;
    }
    Some(out)
}

/// La version `remote` est-elle plus récente que `current` ?
pub fn is_newer(remote: &str, current: &str) -> bool {
    match (parse_version(remote), parse_version(current)) {
        (Some(r), Some(c)) => r > c,
        _ => false,
    }
}

/// Numéro de version dans l'adresse d'une page de version GitHub
/// (`https://github.com/x/y/releases/tag/v1.3.0` donne `1.3.0`).
pub fn version_from_location(location: &str) -> Option<String> {
    let tag = location.trim().trim_end_matches('/').rsplit_once("/releases/tag/")?.1;
    let tag = tag.split(['?', '#']).next()?;
    parse_version(tag)?;
    Some(tag.trim_start_matches(['v', 'V']).to_string())
}

/// Empreinte attendue pour `file` dans un fichier `SHA256SUMS` (`<hex> *<nom>` ou `<hex>  <nom>`).
pub fn expected_sum(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut it = line.split_whitespace();
        let hash = it.next()?;
        let name = it.next()?.trim_start_matches('*');
        (name.eq_ignore_ascii_case(file) && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 (FIPS 180-4).
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
        0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
        0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
        0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
        0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
        0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
        0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] =
        [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut tail = Vec::with_capacity(128);
    let full = data.len() / 64 * 64;
    tail.extend_from_slice(&data[full..]);
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for block in data[..full].chunks_exact(64).chain(tail.chunks_exact(64)) {
        for (i, word) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 32];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use std::mem::size_of;
    use std::path::{Path, PathBuf};
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Networking::WinHttp::*;

    use super::*;
    use crate::util::wide;

    /// Première vérification après le lancement, puis toutes les 6 heures.
    const FIRST_CHECK: Duration = Duration::from_secs(20);
    const EVERY: Duration = Duration::from_secs(6 * 3600);
    const MAX_DOWNLOAD: usize = 64 << 20;

    pub enum Cmd {
        /// Vérifier maintenant (bouton « Rechercher »).
        Check,
        SetAuto(bool),
    }

    /// Mise à jour prête : (fichier téléchargé, exécutable à remplacer).
    static STAGED: Mutex<Option<(PathBuf, PathBuf)>> = Mutex::new(None);
    static RESTART: AtomicBool = AtomicBool::new(false);

    /// Lance la vérification en arrière-plan ; `on_status` est appelé depuis ce fil.
    pub fn start(auto: bool, on_status: impl Fn(Status) + Send + 'static) -> Sender<Cmd> {
        let (tx, rx) = channel::<Cmd>();
        let spawned = std::thread::Builder::new().name("mises à jour".into()).spawn(move || {
            cleanup();
            let mut auto = auto;
            let mut next = auto.then(|| Instant::now() + FIRST_CHECK);
            let mut ready: Option<String> = None;
            loop {
                let wait = next.map_or(Duration::from_secs(24 * 3600), |t| t.saturating_duration_since(Instant::now()));
                match rx.recv_timeout(wait) {
                    Ok(Cmd::Check) => {}
                    Ok(Cmd::SetAuto(on)) => {
                        auto = on;
                        next = auto.then(|| Instant::now() + Duration::from_secs(3));
                        continue;
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        if !next.is_some_and(|t| Instant::now() >= t) {
                            continue;
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                next = auto.then(|| Instant::now() + EVERY);
                if let Some(v) = &ready {
                    on_status(Status::Ready(v.clone()));
                    continue;
                }
                on_status(Status::Checking);
                match check_and_download(&on_status) {
                    Ok(None) => on_status(Status::UpToDate),
                    Ok(Some(v)) => {
                        log_info!("Mise à jour {v} téléchargée et vérifiée : installée à la fermeture");
                        ready = Some(v.clone());
                        on_status(Status::Ready(v));
                    }
                    Err(e) => {
                        log_warn!("Mise à jour : {e}");
                        on_status(Status::Failed(e));
                    }
                }
            }
        });
        if let Err(e) = spawned {
            log_error!("Impossible de lancer la recherche de mises à jour : {e}");
        }
        tx
    }

    /// Demande à relancer DS4Rust après la fermeture (pour installer tout de suite).
    pub fn request_restart() {
        RESTART.store(true, Ordering::Release);
    }

    /// À appeler à la toute fin : installe la mise à jour prête et relance si demandé.
    pub fn finish() {
        let staged = STAGED.lock().ok().and_then(|mut s| s.take());
        let restart = RESTART.load(Ordering::Acquire);
        let mut target = std::env::current_exe().ok();
        if let Some((file, exe)) = staged {
            match install(&file, &exe) {
                Ok(()) => log_info!("Mise à jour installée : {}", exe.display()),
                Err(e) => log_error!("Installation de la mise à jour impossible : {e}"),
            }
            target = Some(exe);
        }
        if restart {
            if let Some(exe) = target {
                if let Err(e) = std::process::Command::new(&exe).arg("--after-update").spawn() {
                    log_error!("Impossible de relancer DS4Rust : {e}");
                }
            }
        }
    }

    fn side_file(exe: &Path, suffix: &str) -> PathBuf {
        let mut name = exe.file_name().map(|n| n.to_os_string()).unwrap_or_else(|| "ds4rust.exe".into());
        name.push(suffix);
        exe.with_file_name(name)
    }

    /// Supprime l'ancien exécutable et un téléchargement abandonné.
    fn cleanup() {
        let Ok(exe) = std::env::current_exe() else { return };
        for suffix in [".old", ".update"] {
            let path = side_file(&exe, suffix);
            if path.exists() {
                // L'ancien processus peut mettre un instant à se fermer.
                for _ in 0..20 {
                    if std::fs::remove_file(&path).is_ok() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        }
    }

    fn install(file: &Path, exe: &Path) -> Result<(), String> {
        let old = side_file(exe, ".old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(exe, &old).map_err(|e| format!("renommage de l'exécutable actuel : {e}"))?;
        if let Err(e) = std::fs::rename(file, exe) {
            let _ = std::fs::rename(&old, exe);
            return Err(format!("mise en place du nouvel exécutable : {e}"));
        }
        Ok(())
    }

    /// `Ok(None)` : déjà à jour. `Ok(Some(version))` : nouvelle version prête.
    fn check_and_download(on_status: &impl Fn(Status)) -> Result<Option<String>, String> {
        let current = env!("CARGO_PKG_VERSION");
        let latest = get(&format!("/{REPO}/releases/latest"), false)?;
        let location = match latest.status {
            301 | 302 | 303 | 307 | 308 => latest.location.unwrap_or_default(),
            404 => return Ok(None),
            s => return Err(format!("réponse inattendue de GitHub ({s})")),
        };
        let Some(version) = version_from_location(&location) else {
            return Err(format!("adresse de version illisible : {location}"));
        };
        if !is_newer(&version, current) {
            log_info!("DS4Rust est à jour ({current}, dernière version publiée : {version})");
            return Ok(None);
        }
        log_info!("Nouvelle version disponible : {version} (actuelle : {current})");
        on_status(Status::Downloading(version.clone()));

        let base = format!("/{REPO}/releases/download/v{version}");
        let sums = get(&format!("{base}/SHA256SUMS.txt"), true)?.ok()?;
        let sums = String::from_utf8_lossy(&sums);
        let Some(expected) = expected_sum(&sums, ASSET) else {
            return Err("empreinte de l'exécutable absente de SHA256SUMS.txt".into());
        };
        let exe_bytes = get(&format!("{base}/{ASSET}"), true)?.ok()?;
        if exe_bytes.len() < 1 << 20 || !exe_bytes.starts_with(b"MZ") {
            return Err("le fichier téléchargé n'est pas un exécutable valide".into());
        }
        let actual = to_hex(&sha256(&exe_bytes));
        if actual != expected {
            return Err(format!("empreinte SHA-256 différente ({actual} au lieu de {expected})"));
        }

        let exe = std::env::current_exe().map_err(|e| format!("chemin de DS4Rust inconnu : {e}"))?;
        let file = side_file(&exe, ".update");
        std::fs::write(&file, &exe_bytes)
            .map_err(|e| format!("écriture impossible dans {} : {e}", file.parent().unwrap_or(&file).display()))?;
        if let Ok(mut staged) = STAGED.lock() {
            *staged = Some((file, exe));
        }
        Ok(Some(version))
    }

    struct Response {
        status: u32,
        location: Option<String>,
        body: Vec<u8>,
    }

    impl Response {
        fn ok(self) -> Result<Vec<u8>, String> {
            if self.status == 200 {
                Ok(self.body)
            } else {
                Err(format!("téléchargement refusé (HTTP {})", self.status))
            }
        }
    }

    /// Ferme un handle WinHTTP en fin de portée.
    struct Handle(*mut core::ffi::c_void);

    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    fn last_error(what: &str) -> String {
        format!("{what} (erreur {})", std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
    }

    /// Requête GET sur https://github.com (WinHTTP : proxy et certificats du système).
    fn get(path: &str, follow_redirects: bool) -> Result<Response, String> {
        unsafe {
            let agent = wide(&format!("DS4Rust/{}", env!("CARGO_PKG_VERSION")));
            let session = Handle(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0));
            if session.0.is_null() {
                return Err(last_error("connexion internet indisponible"));
            }
            WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 60_000);
            let host = wide("github.com");
            let connect = Handle(WinHttpConnect(session.0, host.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0));
            if connect.0.is_null() {
                return Err(last_error("github.com injoignable"));
            }
            let verb = wide("GET");
            let object = wide(path);
            let request = Handle(WinHttpOpenRequest(
                connect.0,
                verb.as_ptr(),
                object.as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE,
            ));
            if request.0.is_null() {
                return Err(last_error("requête impossible"));
            }
            if !follow_redirects {
                let flag: u32 = WINHTTP_DISABLE_REDIRECTS;
                WinHttpSetOption(
                    request.0,
                    WINHTTP_OPTION_DISABLE_FEATURE,
                    (&flag as *const u32).cast(),
                    size_of::<u32>() as u32,
                );
            }
            if WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
                || WinHttpReceiveResponse(request.0, null_mut()) == 0
            {
                return Err(last_error("pas de réponse de github.com"));
            }

            let mut status: u32 = 0;
            let mut len = size_of::<u32>() as u32;
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status as *mut u32).cast(),
                &mut len,
                null_mut(),
            );

            let mut location = None;
            let mut buf = vec![0u16; 2048];
            let mut len = (buf.len() * 2) as u32;
            if WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_LOCATION,
                null(),
                buf.as_mut_ptr().cast(),
                &mut len,
                null_mut(),
            ) != 0
            {
                location = Some(String::from_utf16_lossy(&buf[..len as usize / 2]));
            }

            let mut body = Vec::new();
            if status == 200 {
                let mut chunk = vec![0u8; 64 * 1024];
                loop {
                    let mut read: u32 = 0;
                    if WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read) == 0 {
                        return Err(last_error("téléchargement interrompu"));
                    }
                    if read == 0 {
                        break;
                    }
                    body.extend_from_slice(&chunk[..read as usize]);
                    if body.len() > MAX_DOWNLOAD {
                        return Err("fichier trop gros".into());
                    }
                }
            }
            Ok(Response { status, location, body })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v1.2.0"), Some([1, 2, 0]));
        assert_eq!(parse_version("1.3"), Some([1, 3, 0]));
        assert_eq!(parse_version("2.0.1-beta"), Some([2, 0, 1]));
        assert_eq!(parse_version("abc"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        assert!(is_newer("1.3.0", "1.2.0"));
        assert!(is_newer("v1.10.0", "1.9.9"));
        assert!(is_newer("2.0.0", "1.99.99"));
        assert!(!is_newer("1.2.0", "1.2.0"));
        assert!(!is_newer("0.2.2", "1.2.0"));
        assert!(!is_newer("n'importe quoi", "1.2.0"));
    }

    #[test]
    fn location() {
        assert_eq!(
            version_from_location("https://github.com/luoxthedev/ds4rust/releases/tag/v1.3.0").as_deref(),
            Some("1.3.0")
        );
        assert_eq!(version_from_location("https://github.com/x/y/releases/tag/v2.0.1/").as_deref(), Some("2.0.1"));
        assert_eq!(version_from_location("https://github.com/x/y/releases"), None);
        assert_eq!(version_from_location("https://github.com/x/y/releases/tag/nightly"), None);
    }

    #[test]
    fn sums_file() {
        let sums = "7bbf7057977c0c5aa38aa38341ebb63000af126922039a95fd25e6cbf6e21654 *ds4rust.exe\n\
                    7b2685b89e0ee7389e6ea789d77cb8d8f3135a3478d723aa5f90781dd4b19627 *DS4Rust-1.2.0-windows-x64.zip\n";
        assert_eq!(
            expected_sum(sums, "ds4rust.exe").as_deref(),
            Some("7bbf7057977c0c5aa38aa38341ebb63000af126922039a95fd25e6cbf6e21654")
        );
        assert_eq!(expected_sum("ABCD  ds4rust.exe", "ds4rust.exe"), None);
        assert_eq!(expected_sum(sums, "autre.exe"), None);
    }

    #[test]
    fn sha256_vectors() {
        assert_eq!(to_hex(&sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(to_hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(
            to_hex(&sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        let million = vec![b'a'; 1_000_000];
        assert_eq!(to_hex(&sha256(&million)), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }
}
