//! Nouvelles versions : recherche sur GitHub, téléchargement vérifié, lancement de l'installateur.
//!
//! Rien n'est téléchargé ni installé sans l'accord de l'utilisateur. Les échanges passent par le `curl`
//! fourni avec Windows et macOS, en HTTPS seulement.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const API: &str = "https://api.github.com/repos/fongkhan/Rythmeo/releases/latest";
const DOWNLOADS: &str = "https://github.com/fongkhan/Rythmeo/releases/download/";
const DAY: u64 = 24 * 3600;
/// Un installateur plus gros que cela n'en est pas un.
const MAX_SIZE: u64 = 500_000_000;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    /// Installateur Windows vérifiable.
    pub setup: Option<Asset>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

impl Release {
    pub fn page(&self) -> String {
        format!("{}/releases/tag/v{}", env!("CARGO_PKG_REPOSITORY"), self.version)
    }
}

/// « 1.2.3 », et rien d'autre : le texte sert ensuite à former des noms de fichiers.
fn numbers(v: &str) -> Option<[u32; 3]> {
    let mut p = v.split('.');
    let mut n = || {
        let s = p.next()?;
        (s.len() <= 6 && !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
    };
    let out = [n()?, n()?, n()?];
    p.next().is_none().then_some(out)
}

fn newer(v: &str, than: &str) -> bool {
    matches!((numbers(v), numbers(than)), (Some(a), Some(b)) if a > b)
}

/// Dernière version publiée, d'après la réponse de GitHub.
fn parse(json: &[u8]) -> Result<Release, String> {
    let bad = || "Réponse inattendue de GitHub.".to_string();
    let v: Value = serde_json::from_slice(json).map_err(|_| bad())?;
    let version = v["tag_name"].as_str().and_then(|t| t.strip_prefix('v')).filter(|t| numbers(t).is_some()).ok_or_else(bad)?.to_string();
    let name = format!("Rythmeo-Setup-{version}.exe");
    let setup = v["assets"].as_array().into_iter().flatten().find(|a| a["name"] == name.as_str()).and_then(|a| {
        let sha256 = a["digest"].as_str()?.strip_prefix("sha256:")?.to_lowercase();
        let size = a["size"].as_u64()?;
        // L'adresse est refaite ici, plutôt que crue sur parole.
        let url = format!("{DOWNLOADS}v{version}/{name}");
        let ok = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()) && size > 0 && size < MAX_SIZE && a["browser_download_url"] == url.as_str();
        ok.then_some(Asset { url, size, sha256 })
    });
    Ok(Release { version, notes: clean(v["body"].as_str().unwrap_or("")), setup })
}

/// Notes lisibles sans mise en forme, limitées aux nouveautés.
fn clean(notes: &str) -> String {
    let mut out = String::new();
    for l in notes.lines().map(str::trim_end) {
        // La suite (installation, sommes de contrôle) ne sert pas à qui a déjà Rythmeo.
        if l.starts_with("## Installation") || l.starts_with("SHA-256") {
            break;
        }
        let l = l.trim_start_matches('#').trim_start().replace("**", "").replace('`', "");
        let l = l.strip_prefix("- ").map_or(l.clone(), |t| format!("•  {t}"));
        out.push_str(&l);
        out.push('\n');
    }
    out.trim().chars().take(4000).collect()
}

fn curl() -> Command {
    // Celui du système, pas un autre qui traînerait dans le PATH.
    let exe = if cfg!(windows) {
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32").join("curl.exe")
    } else if cfg!(target_os = "macos") {
        PathBuf::from("/usr/bin/curl")
    } else {
        PathBuf::from("curl")
    };
    let mut c = Command::new(exe);
    // `-q` : ignore une configuration personnelle de curl.
    c.args(["-q", "-fsSL", "--proto", "=https", "--proto-redir", "=https", "--tlsv1.2", "--max-redirs", "5", "--connect-timeout", "15"]);
    c.args(["-A", "Rythmeo"]);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

fn latest() -> Result<Release, String> {
    let out = curl().args(["--max-time", "30", "--max-filesize", "2000000", "-H", "Accept: application/vnd.github+json", API]).output()
        .map_err(|e| format!("La recherche n'a pas pu démarrer : {e}"))?;
    if !out.status.success() {
        return Err("GitHub ne répond pas : vérifiez la connexion à Internet.".into());
    }
    parse(&out.stdout)
}

/// Recherche en arrière-plan.
pub struct Check {
    rx: Receiver<Result<Release, String>>,
    /// Demandée par l'utilisateur : le résultat s'affiche quel qu'il soit.
    pub asked: bool,
}

impl Check {
    pub fn start(asked: bool, done: impl FnOnce() + Send + 'static) -> Check {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(latest());
            done();
        });
        Check { rx, asked }
    }

    /// `Ok(None)` : la version installée est la dernière.
    pub fn poll(&self) -> Option<Result<Option<Release>, String>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r.map(|r| newer(&r.version, CURRENT).then_some(r))),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("La recherche a échoué.".into())),
        }
    }
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_secs()
}

/// Une recherche automatique par jour au plus. Une horloge revenue en arrière n'empêche pas de chercher.
pub fn due(last: u64, now: u64) -> bool {
    last > now || now - last >= DAY
}

fn folder() -> PathBuf {
    crate::settings::data_dir().join("Updates")
}

/// Supprime les installateurs des mises à jour passées.
pub fn clean_up() {
    let _ = std::fs::remove_dir_all(folder());
}

/// Vrai si cette copie vient de l'installateur, qui saura la remplacer.
pub fn can_install() -> bool {
    cfg!(windows) && std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("unins000.exe").is_file())).unwrap_or(false)
}

fn verify(path: &Path, asset: &Asset) -> Result<(), String> {
    let bad = |e: std::io::Error| format!("Fichier illisible : {e}");
    let mut f = std::fs::File::open(path).map_err(bad)?;
    let (mut hash, mut buf, mut size) = (Sha256::new(), vec![0u8; 1 << 16], 0u64);
    loop {
        let n = f.read(&mut buf).map_err(bad)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        size += n as u64;
    }
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if size == asset.size && got == asset.sha256 {
        Ok(())
    } else {
        Err("Le fichier reçu ne correspond pas à celui publié : il n'a pas été installé.".into())
    }
}

/// Téléchargement en cours ; l'abandonner l'interrompt.
pub struct Download {
    child: Child,
    part: PathBuf,
    path: PathBuf,
    asset: Asset,
}

impl Download {
    pub fn start(asset: &Asset) -> Result<Download, String> {
        Self::into(&folder(), asset)
    }

    fn into(dir: &Path, asset: &Asset) -> Result<Download, String> {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).map_err(|e| format!("Dossier de téléchargement inaccessible : {e}"))?;
        let path = dir.join(asset.url.rsplit('/').next().unwrap_or("setup.exe"));
        let part = path.with_extension("part");
        // Abandonne si plus rien n'arrive pendant une minute.
        let child = curl().args(["--speed-limit", "1", "--speed-time", "60", "--max-filesize"]).arg(asset.size.to_string())
            .arg("-o").arg(&part).arg(&asset.url).stdout(Stdio::null()).spawn()
            .map_err(|e| format!("Le téléchargement n'a pas pu démarrer : {e}"))?;
        Ok(Download { child, part, path, asset: asset.clone() })
    }

    pub fn progress(&self) -> f32 {
        let n = std::fs::metadata(&self.part).map_or(0, |m| m.len());
        (n as f32 / self.asset.size as f32).min(1.0)
    }

    /// Installateur reçu et vérifié, une fois le téléchargement terminé.
    pub fn poll(&mut self) -> Option<Result<PathBuf, String>> {
        let status = match self.child.try_wait() {
            Ok(None) => return None,
            Ok(Some(s)) => s,
            Err(e) => return Some(Err(e.to_string())),
        };
        if !status.success() {
            return Some(Err("Le téléchargement a été interrompu.".into()));
        }
        Some(verify(&self.part, &self.asset).and_then(|_| {
            std::fs::rename(&self.part, &self.path).map_err(|e| e.to_string())?;
            Ok(self.path.clone())
        }))
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.part);
    }
}

/// Lance l'installateur, qui attend la fermeture de l'application puis la rouvre.
/// Le fichier est vérifié une dernière fois juste avant.
pub fn install(path: &Path, asset: &Asset) -> Result<(), String> {
    verify(path, asset)?;
    Command::new(path).args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/RELANCER=1"]).spawn()
        .map(|_| ()).map_err(|e| format!("L'installateur n'a pas pu démarrer : {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(tag: &str, name: &str, url: &str, digest: &str) -> Vec<u8> {
        serde_json::json!({
            "tag_name": tag, "body": "Présentation.\n\n## Nouveautés\n\n- **Sous-titres** `SRT`\n\n## Installation\n\nSuite",
            "assets": [{ "name": name, "size": 3, "digest": digest, "browser_download_url": url }],
        }).to_string().into_bytes()
    }
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(newer("0.10.0", "0.9.9") && newer("1.0.0", "0.99.0"));
        assert!(!newer("0.4.0", "0.4.0") && !newer("0.3.9", "0.4.0"));
        for bad in ["1.0", "1.0.0.0", "1.0.0-beta", "a.b.c", "", "1..0", "+1.0.0", "1.0.0/../x", "9999999.0.0"] {
            assert!(!newer(bad, "0.0.1"), "{bad}");
        }
    }

    #[test]
    fn only_the_expected_file_is_accepted() {
        let url = format!("{DOWNLOADS}v9.1.0/Rythmeo-Setup-9.1.0.exe");
        let d = format!("sha256:{ABC}");
        let r = parse(&answer("v9.1.0", "Rythmeo-Setup-9.1.0.exe", &url, &d)).unwrap();
        assert_eq!(r.setup, Some(Asset { url: url.clone(), size: 3, sha256: ABC.into() }));
        assert_eq!(r.notes, "Présentation.\n\nNouveautés\n\n•  Sous-titres SRT");
        for (name, url, digest) in [
            ("Rythmeo-Setup-9.1.0.exe", "https://exemple.org/Rythmeo-Setup-9.1.0.exe", d.as_str()),
            ("Autre.exe", &url, &d),
            ("Rythmeo-Setup-9.1.0.exe", &url, ""),
            ("Rythmeo-Setup-9.1.0.exe", &url, "md5:00"),
            ("Rythmeo-Setup-9.1.0.exe", &url, "sha256:zz"),
        ] {
            assert_eq!(parse(&answer("v9.1.0", name, url, digest)).unwrap().setup, None);
        }
        assert!(parse(&answer("v9.1.0/..", "x", "x", "x")).is_err());
        assert!(parse(b"<html>").is_err() && parse(b"{}").is_err());
    }

    #[test]
    fn altered_files_are_refused() {
        let p = std::env::temp_dir().join(format!("rythmeo-maj-{}", std::process::id()));
        let a = Asset { url: String::new(), size: 3, sha256: ABC.into() };
        std::fs::write(&p, "abc").unwrap();
        assert!(verify(&p, &a).is_ok());
        std::fs::write(&p, "abd").unwrap();
        assert!(verify(&p, &a).is_err() && install(&p, &a).is_err(), "jamais lancé");
        std::fs::write(&p, "abcd").unwrap();
        assert!(verify(&p, &a).is_err());
        std::fs::remove_file(&p).unwrap();
        assert!(verify(&p, &a).is_err());
    }

    #[test]
    fn one_search_a_day() {
        assert!(due(0, 1_800_000_000) && due(1000, 1000 + DAY) && due(5000, 10));
        assert!(!due(1000, 1000 + DAY - 1));
    }

    /// Le vrai GitHub, sans rien installer : `cargo test -p rythmeo-app real_release -- --ignored`.
    #[test]
    #[ignore]
    fn real_release() {
        let r = latest().unwrap();
        println!("{} : {:?}\n{}", r.version, r.setup, r.notes);
        let a = r.setup.unwrap();
        let dir = std::env::temp_dir().join(format!("rythmeo-maj-reelle-{}", std::process::id()));
        let mut d = Download::into(&dir, &a).unwrap();
        let p = loop {
            if let Some(p) = d.poll() {
                break p.unwrap();
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        assert_eq!(std::fs::metadata(&p).unwrap().len(), a.size);
        drop(d);
        let part = Download::into(&dir, &a).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        drop(part);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "un abandon ne laisse rien");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
