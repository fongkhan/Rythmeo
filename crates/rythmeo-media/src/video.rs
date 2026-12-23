//! Lecture image par image : un fil décode autour de l'image demandée et garde un cache.

use crate::command;
use crate::probe::MediaInfo;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout};
use std::sync::{Arc, Condvar, Mutex};

pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

const AHEAD: i64 = 16;
const BACK: i64 = 40;
/// Au-delà, relancer FFmpeg coûte moins cher que décoder jusqu'à l'image voulue.
const MAX_SKIP: i64 = 75;

struct State {
    target: i64,
    backward: bool,
    quit: bool,
    end: i64,
    cache: BTreeMap<i64, Arc<Frame>>,
    error: Option<String>,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

pub struct VideoPlayer {
    shared: Arc<Shared>,
    pub info: MediaInfo,
    /// Fichier lu : le média d'origine ou sa copie de travail.
    pub path: PathBuf,
    /// Fichier choisi par l'utilisateur.
    pub source: PathBuf,
    pub width: usize,
    pub height: usize,
}

/// Dimensions d'affichage, paires, sans agrandir l'image.
pub fn fit(w: u32, h: u32, max_h: u32) -> (usize, usize) {
    let k = (max_h as f64 / h.max(1) as f64).min(1.0);
    let even = |x: f64| ((x / 2.0).round() as usize * 2).max(2);
    (even(w as f64 * k), even(h as f64 * k))
}

impl VideoPlayer {
    /// Ouvre un média directement, sans vérifier que l'accès y est exact (voir `source::plan`).
    pub fn open(path: &Path, max_height: u32, deinterlace: bool) -> Result<Self, String> {
        let info = crate::probe::probe_video(path)?;
        Self::with_info(path, info, max_height, deinterlace)
    }

    pub fn with_info(path: &Path, info: MediaInfo, max_height: u32, deinterlace: bool) -> Result<Self, String> {
        let (width, height) = fit(info.width, info.height, max_height);
        let end = if info.frames > 0 { info.frames } else { i64::MAX };
        let shared = Arc::new(Shared {
            state: Mutex::new(State { target: 0, backward: false, quit: false, end, cache: BTreeMap::new(), error: None }),
            wake: Condvar::new(),
        });
        let w = Worker {
            shared: shared.clone(),
            path: path.to_path_buf(),
            info: info.clone(),
            width,
            height,
            deinterlace,
            // Environ 300 Mo de cache.
            capacity: (300_000_000 / (width * height * 4)).clamp(24, 200),
            stream: None,
        };
        std::thread::Builder::new().name("video".into()).spawn(move || w.run()).map_err(|e| e.to_string())?;
        Ok(VideoPlayer { shared, info, path: path.to_path_buf(), source: path.to_path_buf(), width, height })
    }

    /// Demande l'image `index` ; `backward` oriente le préchargement.
    pub fn request(&self, index: i64, backward: bool) {
        let mut s = self.shared.state.lock().unwrap();
        let t = index.clamp(0, (s.end - 1).max(0));
        if s.target != t || s.backward != backward {
            s.target = t;
            s.backward = backward;
            self.shared.wake.notify_one();
        }
    }

    pub fn get(&self, index: i64) -> Option<Arc<Frame>> {
        let s = self.shared.state.lock().unwrap();
        s.cache.get(&index.clamp(0, (s.end - 1).max(0))).cloned()
    }

    /// Image la plus proche déjà décodée, pour la lecture rapide.
    pub fn nearest(&self, index: i64, within: i64) -> Option<(i64, Arc<Frame>)> {
        let s = self.shared.state.lock().unwrap();
        s.cache.range(index - within..=index + within).min_by_key(|(k, _)| (**k - index).abs()).map(|(k, f)| (*k, f.clone()))
    }

    /// Nombre d'images, corrigé si la fin réelle a été rencontrée. `None` s'il est inconnu.
    pub fn frames(&self) -> Option<i64> {
        let end = self.shared.state.lock().unwrap().end;
        (end != i64::MAX).then_some(end)
    }

    pub fn error(&self) -> Option<String> {
        self.shared.state.lock().unwrap().error.clone()
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().quit = true;
        self.shared.wake.notify_one();
    }
}

struct Stream {
    child: Child,
    out: ChildStdout,
    next: i64,
    started_at: i64,
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Worker {
    shared: Arc<Shared>,
    path: PathBuf,
    info: MediaInfo,
    width: usize,
    height: usize,
    deinterlace: bool,
    capacity: usize,
    stream: Option<Stream>,
}

impl Worker {
    fn run(mut self) {
        loop {
            let want = {
                let mut s = self.shared.state.lock().unwrap();
                loop {
                    if s.quit {
                        return;
                    }
                    match next_wanted(&s) {
                        Some(w) => break (w, s.backward),
                        None => s = self.shared.wake.wait(s).unwrap(),
                    }
                }
            };
            self.step(want.0, want.1);
        }
    }

    /// Décode une image en direction de `want`.
    fn step(&mut self, want: i64, backward: bool) {
        let usable = self.stream.as_ref().is_some_and(|s| s.next <= want && want <= s.next + MAX_SKIP);
        if !usable {
            let start = if backward { (want - BACK + 1).max(0) } else { want };
            self.stream = None;
            match self.spawn(start) {
                Ok(s) => self.stream = Some(s),
                Err(e) => {
                    let mut st = self.shared.state.lock().unwrap();
                    st.error = Some(e);
                    st.end = 0;
                    return;
                }
            }
        }
        let stream = self.stream.as_mut().unwrap();
        let mut rgba = vec![0; self.width * self.height * 4];
        let ok = stream.out.read_exact(&mut rgba).is_ok();
        let (index, started_at) = (stream.next, stream.started_at);
        let mut st = self.shared.state.lock().unwrap();
        if ok {
            stream.next += 1;
            let f = Arc::new(Frame { width: self.width, height: self.height, rgba });
            st.cache.insert(index, f);
            let target = st.target;
            while st.cache.len() > self.capacity {
                // On retire l'extrémité la plus éloignée de la cible.
                let (lo, hi) = (*st.cache.keys().next().unwrap(), *st.cache.keys().next_back().unwrap());
                let k = if (target - lo).abs() > (hi - target).abs() { lo } else { hi };
                st.cache.remove(&k);
            }
        } else {
            self.stream = None;
            // Fin de flux : l'image n'existe pas, sauf si le flux venait de plus loin.
            if index == started_at || index >= st.end - 2 {
                st.end = index;
                if index == 0 {
                    st.error = Some("Aucune image n'a pu être décodée.".into());
                }
                st.target = st.target.min((index - 1).max(0));
            }
        }
    }

    fn spawn(&self, start: i64) -> Result<Stream, String> {
        let mut c = command("ffmpeg");
        c.args(["-v", "error", "-nostdin"]);
        if start > 0 {
            c.args(["-ss", &format!("{:.6}", crate::source::seek_time(&self.info, start))]);
        }
        c.arg("-i").arg(&self.path);
        let mut vf = String::new();
        if self.deinterlace {
            vf.push_str("yadif=0:-1:0,");
        }
        vf.push_str(&format!("scale={}:{}:flags=bilinear", self.width, self.height));
        c.args(["-map", "0:V:0", "-an", "-sn", "-vf", &vf, crate::fps_mode(), "passthrough", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"]);
        let mut child = c.spawn().map_err(|e| format!("FFmpeg est introuvable ({e})."))?;
        let out = child.stdout.take().unwrap();
        Ok(Stream { child, out, next: start, started_at: start })
    }
}

/// Première image manquante, la cible d'abord puis le préchargement.
fn next_wanted(s: &State) -> Option<i64> {
    let dir = if s.backward { -1 } else { 1 };
    (0..AHEAD).map(|k| s.target + dir * k).find(|i| *i >= 0 && *i < s.end && !s.cache.contains_key(i))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_without_upscaling() {
        assert_eq!(fit(1920, 1080, 540), (960, 540));
        assert_eq!(fit(320, 240, 540), (320, 240));
        assert_eq!(fit(1439, 1080, 540), (720, 540));
    }

    #[test]
    fn prefetch_order() {
        let mut s = State { target: 2, backward: false, quit: false, end: 4, cache: BTreeMap::new(), error: None };
        assert_eq!(next_wanted(&s), Some(2));
        let f = Arc::new(Frame { width: 0, height: 0, rgba: vec![] });
        s.cache.insert(2, f.clone());
        assert_eq!(next_wanted(&s), Some(3));
        s.backward = true;
        assert_eq!(next_wanted(&s), Some(1));
        for i in 0..4 {
            s.cache.insert(i, f.clone());
        }
        assert_eq!(next_wanted(&s), None);
    }
}
