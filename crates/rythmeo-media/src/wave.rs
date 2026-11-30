//! Forme d'onde : crêtes du son, calculées en arrière-plan.

use crate::command;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// Crêtes par seconde.
pub const RATE: usize = 100;
const SAMPLES: usize = 8000;

/// Crêtes d'une piste ; se remplit au fil du décodage.
pub struct Wave {
    pub path: PathBuf,
    pub track: usize,
    peaks: Arc<Mutex<Vec<u8>>>,
    child: Arc<Mutex<Child>>,
    done: Arc<AtomicBool>,
}

impl Wave {
    pub fn start(path: &Path, track: usize) -> Result<Self, String> {
        let mut child = command("ffmpeg")
            .args(["-v", "error", "-nostdin", "-i"]).arg(path)
            .args(["-map", &format!("0:a:{track}"), "-vn", "-ac", "1", "-ar", &SAMPLES.to_string(), "-f", "s16le", "pipe:1"])
            .spawn().map_err(|e| format!("FFmpeg est introuvable ({e})."))?;
        let mut out = child.stdout.take().unwrap();
        let peaks = Arc::new(Mutex::new(Vec::new()));
        let p2 = peaks.clone();
        let child = Arc::new(Mutex::new(child));
        let c2 = child.clone();
        let done = Arc::new(AtomicBool::new(false));
        let d2 = done.clone();
        std::thread::Builder::new().name("onde".into()).spawn(move || {
            // Une seconde à la fois, pour ne prendre le verrou que rarement.
            let mut buf = vec![0u8; SAMPLES * 2];
            loop {
                let n = fill(&mut out, &mut buf);
                if n == 0 {
                    break;
                }
                let new = peaks_of(&buf[..n]);
                p2.lock().unwrap().extend(new);
                if n < buf.len() {
                    break;
                }
            }
            let _ = c2.lock().unwrap().wait();
            d2.store(true, Relaxed);
        }).map_err(|e| e.to_string())?;
        Ok(Wave { path: path.to_path_buf(), track, peaks, child, done })
    }

    /// Crêtes (0 à 1) de `n` tranches régulières entre `from` et `to` secondes.
    pub fn slices(&self, from: f64, to: f64, n: usize) -> Vec<f32> {
        let p = self.peaks.lock().unwrap();
        let at = |t: f64| ((t * RATE as f64).floor().max(0.0) as usize).min(p.len());
        (0..n).map(|i| {
            let t = |k: usize| from + (to - from) * k as f64 / n as f64;
            if t(i + 1) <= 0.0 {
                return 0.0;
            }
            let (a, b) = (at(t(i)), at(t(i + 1)));
            p[a..b.max((a + 1).min(p.len()))].iter().copied().max().unwrap_or(0) as f32 / 255.0
        }).collect()
    }

    /// Vrai quand toute la piste est analysée.
    pub fn done(&self) -> bool {
        self.done.load(Relaxed)
    }

    pub fn len(&self) -> usize {
        self.peaks.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Drop for Wave {
    fn drop(&mut self) {
        let _ = self.child.lock().unwrap().kill();
    }
}

fn fill(r: &mut impl Read, buf: &mut [u8]) -> usize {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    n
}

/// Racine carrée de la crête : la parole, peu forte, reste lisible.
fn peaks_of(s16le: &[u8]) -> Vec<u8> {
    s16le.chunks(SAMPLES / RATE * 2).map(|c| {
        let max = c.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap_or(0);
        ((max as f32 / 32768.0).sqrt() * 255.0) as u8
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks() {
        let mut v = vec![0u8; 160];
        v.extend(16384i16.to_le_bytes().repeat(80));
        assert_eq!(peaks_of(&v), [0, 180]);
        assert_eq!(peaks_of(&i16::MIN.to_le_bytes()), [255]);
    }

    #[test]
    fn slices_stay_in_bounds() {
        let w = |p: Vec<u8>| Wave {
            path: PathBuf::new(),
            track: 0,
            peaks: Arc::new(Mutex::new(p)),
            done: Arc::default(),
            child: Arc::new(Mutex::new(command(if cfg!(windows) { "where" } else { "true" }).spawn().unwrap())),
        };
        let s = w((0..200).map(|i| if i < 100 { 0 } else { 255 }).collect());
        assert_eq!(s.slices(-1.0, 3.0, 4), [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(s.slices(0.995, 1.005, 2), [0.0, 1.0], "zoom plus fin que les crêtes");
        assert_eq!(w(vec![]).slices(0.0, 1.0, 3), [0.0; 3]);
    }
}
