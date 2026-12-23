//! Rend n'importe quelle vidéo lisible à l'image près.
//!
//! Beaucoup de formats se positionnent mal (flux sans index, cadence variable, images décalées) et
//! montreraient une image fausse sans erreur. On vérifie donc l'accès direct sur le fichier lui-même ;
//! s'il n'est pas fiable, on prépare une copie de travail à cadence constante, gardée en cache.

use crate::command;
use crate::probe::MediaInfo;
use crate::video::fit;
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver};
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// À augmenter si la façon de préparer les copies change.
const VERSION: u32 = 3;
const HEIGHT: u32 = 720;
/// Au-delà, le retard de l'image est voulu : la copie garde l'attente, sur la première image.
const LATE: f64 = 0.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    Direct,
    /// Une copie de travail est nécessaire, avec la raison à afficher.
    Proxy(&'static str),
}

/// Secondes rognées au début du son, pour que les deux commencent à la première image.
/// En AVI le retard n'est qu'un effet du réordonnancement des images, le son n'y est pas décalé.
pub fn sound_trim(info: &MediaInfo) -> f64 {
    if info.video_start > 0.0 && info.video_start <= LATE && info.container != "avi" { info.video_start } else { 0.0 }
}

/// Conteneurs indexés, où le positionnement direct peut être fiable.
const INDEXED: &[&str] = &["mov", "mp4", "matroska", "webm", "avi", "mxf", "asf", "flv", "yuv4mpegpipe", "gif", "nut"];

pub fn plan(path: &Path, info: &MediaInfo) -> Plan {
    if info.variable {
        return Plan::Proxy("sa cadence est variable");
    }
    if !info.container.split(',').any(|c| INDEXED.contains(&c)) {
        return Plan::Proxy("son format ne permet pas un positionnement exact");
    }
    if info.video_start > LATE {
        return Plan::Proxy("l'image y commence après le son");
    }
    if info.frames == 0 {
        return Plan::Proxy("sa durée est inconnue");
    }
    if !seek_is_exact(path, info) {
        return Plan::Proxy("son positionnement n'est pas exact");
    }
    Plan::Direct
}

const W: usize = 48;
const H: usize = 32;

fn decode(path: &Path, seek: Option<f64>, frames: i64) -> Option<Vec<Vec<u8>>> {
    let mut c = command("ffmpeg");
    c.args(["-v", "error", "-nostdin"]);
    if let Some(s) = seek {
        c.args(["-ss", &format!("{s:.6}")]);
    }
    c.arg("-i").arg(path).args(["-map", "0:V:0", "-an", "-sn", "-frames:v", &frames.to_string()]);
    c.args(["-vf", &format!("scale={W}:{H}:flags=area"), crate::fps_mode(), "passthrough", "-pix_fmt", "gray", "-f", "rawvideo", "pipe:1"]);
    let out = c.output().ok()?;
    let v: Vec<Vec<u8>> = out.stdout.as_chunks::<{ W * H }>().0.iter().map(|c| c.to_vec()).collect();
    (!v.is_empty()).then_some(v)
}

/// Compare des images obtenues par saut à celles de la lecture continue du début du fichier.
fn seek_is_exact(path: &Path, info: &MediaInfo) -> bool {
    let n = info.frames.min(90);
    let Some(seq) = decode(path, None, n) else { return false };
    // Les dernières images peuvent manquer (durée arrondie) : on teste dans ce qui est sorti.
    let last = seq.len() as i64 - 1;
    [last / 5, last / 2, last - 1].into_iter().filter(|i| *i > 0).all(|i| {
        decode(path, Some(seek_time(info, i)), 1).is_some_and(|f| same_frame(&f[0], &seq, i as usize))
    })
}

/// L'image est bien la `i`-ième : identique à elle, ou au moins plus proche d'elle que de ses voisines.
fn same_frame(f: &[u8], seq: &[Vec<u8>], i: usize) -> bool {
    let d = |a: &[u8]| a.iter().zip(f).map(|(x, y)| x.abs_diff(*y) as u32).sum::<u32>();
    let own = d(&seq[i]);
    let near = [i.checked_sub(1), Some(i + 1)].into_iter().flatten().filter_map(|k| seq.get(k)).map(|s| d(s)).min().unwrap_or(u32::MAX);
    own <= near && own <= (W * H * 2) as u32
}

/// Instant à demander à FFmpeg pour que la première image sortie soit `index`.
/// Un quart d'image avant : une demi-image tomberait pile entre deux graduations des conteneurs
/// dont l'unité de temps est l'image (AVI), et l'arrondi donnerait parfois l'image précédente.
pub fn seek_time(info: &MediaInfo, index: i64) -> f64 {
    ((index as f64 - 0.25) / info.fps() + info.video_start).max(0.0)
}

/// Flux à cadence fixe dont les horodatages manquent ou sont approximatifs : on compte les images.
/// Le PS à 29,97 i/s peut être télécinémé, ses horodatages restent alors la bonne source.
fn counted(info: &MediaInfo) -> bool {
    let is = |c: &[&str]| info.container.split(',').any(|x| c.contains(&x));
    is(&["h264", "hevc", "mpegvideo", "m4v", "av1", "obu", "vvc", "h263", "mjpeg", "dirac"]) || (is(&["mpeg"]) && info.fps_num == 25 * info.fps_den)
}

/// Ce qu'est un média, déterminé sans bloquer l'interface.
pub enum Media {
    /// Vidéo à lire dans `file` : le média lui-même ou sa copie de travail.
    Video { file: PathBuf, info: MediaInfo },
    /// Vidéo à préparer d'abord.
    Prepare { info: MediaInfo, why: &'static str },
    Sound,
    Unreadable(String),
}

/// Examine un média ; peut prendre quelques secondes.
pub fn examine(path: &Path, cache: &Path) -> Media {
    let info = match crate::probe::probe_video(path) {
        Ok(i) => i,
        Err(_) if crate::probe::has_audio(path) => return Media::Sound,
        Err(e) => return Media::Unreadable(e),
    };
    let proxy = proxy_path(cache, path);
    if proxy.is_file() {
        touch(&proxy);
        return Media::Video { file: proxy, info };
    }
    match plan(path, &info) {
        Plan::Direct => Media::Video { file: path.to_path_buf(), info },
        Plan::Proxy(why) => Media::Prepare { info, why },
    }
}

/// Emplacement de la copie de travail d'un fichier ; change si le fichier change.
pub fn proxy_path(cache: &Path, source: &Path) -> PathBuf {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    VERSION.hash(&mut h);
    source.hash(&mut h);
    if let Ok(m) = std::fs::metadata(source) {
        m.len().hash(&mut h);
        m.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_secs()).hash(&mut h);
    }
    cache.join(format!("{:016x}.mkv", h.finish()))
}

pub enum Event {
    /// Secondes déjà converties.
    Progress(f64),
    Done,
    Error(String),
}

pub struct Job {
    pub events: Receiver<Event>,
    cancel: Arc<AtomicBool>,
    child: Arc<Mutex<Child>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed);
        // Tout de suite : l'application est peut-être en train de se fermer.
        let _ = self.child.lock().unwrap().kill();
    }
}

/// Prépare la copie de travail en arrière-plan. `out` n'existe qu'une fois complète.
pub fn prepare(source: &Path, info: &MediaInfo, out: &Path) -> Result<Job, String> {
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = out.with_extension(format!("{}.tmp", std::process::id()));
    let (w, h) = fit(info.width, info.height, HEIGHT);
    let mut c = command("ffmpeg");
    c.args(["-v", "error", "-nostdin", "-y", "-i"]).arg(source);
    c.args(["-map", "0:V:0", "-map", "0:a?", "-sn", "-dn"]);
    // Un petit retard d'image est absorbé : la copie commence à la première image, le son est rogné d'autant.
    let absorb = info.video_start <= LATE;
    let trim = sound_trim(info);
    if trim > 0.0 && info.has_audio {
        c.args(["-af", &format!("atrim=start={trim:.6},asetpts=PTS-STARTPTS")]);
    }
    let origin = match (counted(info), absorb) {
        (true, _) => format!("setpts=N*{}/({}*TB),", info.fps_den, info.fps_num),
        (false, true) => "setpts=PTS-STARTPTS,".to_string(),
        (false, false) => String::new(),
    };
    c.args(["-vf", &format!("{origin}fps={}/{}:start_time=0,scale={w}:{h}:flags=bilinear,setsar=1,format=yuv420p", info.fps_num, info.fps_den)]);
    // Codecs présents dans toutes les versions de FFmpeg, images clés rapprochées pour des sauts rapides.
    c.args(["-c:v", "mpeg4", "-q:v", "3", "-g", "12", "-bf", "0", "-c:a", "flac"]);
    c.args(["-progress", "pipe:1", "-f", "matroska"]).arg(&tmp);
    let mut child = c.spawn().map_err(|e| format!("FFmpeg est introuvable ({e})."))?;
    let stdout = child.stdout.take().unwrap();
    let child = Arc::new(Mutex::new(child));
    let proc = child.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let (tx, events) = channel();
    let out = out.to_path_buf();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(us) = line.strip_prefix("out_time_us=").and_then(|s| s.trim().parse::<f64>().ok()) {
                let _ = tx.send(Event::Progress(us / 1e6));
            }
        }
        // La sortie est fermée : le processus se termine, l'attente est brève.
        let ok = proc.lock().unwrap().wait().is_ok_and(|s| s.success()) && !stop.load(Relaxed);
        let done = if ok { std::fs::rename(&tmp, &out).map_err(|e| e.to_string()) } else { Err("La vidéo n'a pas pu être convertie.".into()) };
        if done.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        let _ = tx.send(match done {
            Ok(()) => Event::Done,
            Err(e) => Event::Error(e),
        });
    });
    Ok(Job { events, cancel, child })
}

/// Supprime les copies inutilisées depuis `age`, et les conversions interrompues. Renvoie les octets libérés.
pub fn clean_cache(cache: &Path, age: Duration) -> u64 {
    let Ok(dir) = std::fs::read_dir(cache) else { return 0 };
    let mut freed = 0;
    for e in dir.flatten() {
        let Ok(m) = e.metadata() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        // Une conversion interrompue ne sert plus à rien après un jour.
        let age = if name.ends_with(".tmp") { age.min(Duration::from_secs(24 * 3600)) } else { age };
        let old = m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d >= age);
        if m.is_file() && old && (name.ends_with(".mkv") || name.ends_with(".tmp")) && std::fs::remove_file(e.path()).is_ok() {
            freed += m.len();
        }
    }
    freed
}

/// Marque une copie comme utilisée.
pub fn touch(proxy: &Path) {
    if let Ok(f) = std::fs::File::options().append(true).open(proxy) {
        let _ = f.set_modified(SystemTime::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_only_drops_old_copies() {
        let d = std::env::temp_dir().join(format!("rythmeo-cache-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for n in ["a.mkv", "b.1.tmp", "important.txt"] {
            std::fs::write(d.join(n), "1234").unwrap();
        }
        assert_eq!(clean_cache(&d, Duration::from_secs(3600)), 0);
        assert_eq!(clean_cache(&d, Duration::ZERO), 8);
        assert!(d.join("important.txt").exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn proxy_follows_file_changes() {
        let d = std::env::temp_dir().join(format!("rythmeo-proxy-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("x.ts");
        std::fs::write(&f, "1").unwrap();
        let a = proxy_path(&d, &f);
        assert_eq!(a, proxy_path(&d, &f));
        std::fs::write(&f, "12").unwrap();
        assert_ne!(a, proxy_path(&d, &f));
        std::fs::remove_dir_all(d).unwrap();
    }
}
