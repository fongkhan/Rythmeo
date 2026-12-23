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

    /// Toutes les crêtes, `RATE` par seconde.
    pub fn peaks(&self) -> Vec<u8> {
        self.peaks.lock().unwrap().clone()
    }

    /// Passages où l'on parle, en secondes de fichier, hors de ceux de `taken`.
    pub fn speech(&self, taken: &[(f64, f64)]) -> Vec<(f64, f64)> {
        speech(&self.peaks.lock().unwrap(), taken)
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

/// Niveau sous lequel tombe la part `q` des crêtes.
fn level(peaks: &[u8], q: f64) -> u8 {
    let mut counts = [0usize; 256];
    peaks.iter().for_each(|p| counts[*p as usize] += 1);
    let mut left = (peaks.len() as f64 * q) as usize;
    counts.iter().position(|n| {
        let here = left < *n;
        left = left.saturating_sub(*n);
        here
    }).unwrap_or(0) as u8
}

/// Passages plus forts que le fond sonore qui les entoure.
/// shortcut: mesure le volume, pas la parole ; passer à un détecteur de voix si la musique en propose trop.
fn speech(peaks: &[u8], taken: &[(f64, f64)]) -> Vec<(f64, f64)> {
    const QUIET: u8 = 20; // -44 dB
    const CONTRAST: f32 = 25.0;
    let at = |s: f64| ((s * RATE as f64).round().max(0.0) as usize).min(peaks.len());
    let (pause, shortest, around) = (RATE * 2 / 5, RATE / 5, 10 * RATE);
    let heard: Vec<u8> = peaks.iter().copied().filter(|p| *p > QUIET).collect();
    let loud = level(&heard, 0.95) as f32;
    // Un quart de seconde de marge : le début et la fin posés à la main ne tombent pas juste sur le son.
    let mut hidden = vec![false; peaks.len()];
    for (a, b) in taken {
        hidden[at(a - 0.25)..at(b + 0.25)].fill(true);
    }
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (k, second) in peaks.chunks(RATE).enumerate() {
        let i = k * RATE;
        let floor = level(&peaks[i.saturating_sub(around)..(i + around).min(peaks.len())], 0.2) as f32;
        let limit = (floor + ((loud - floor) * 0.25).max(CONTRAST)).max(QUIET as f32);
        for (j, _) in second.iter().enumerate().filter(|(j, p)| **p as f32 > limit && !hidden[i + j]) {
            match runs.last_mut() {
                Some(r) if i + j - r.1 < pause => r.1 = i + j + 1,
                _ => runs.push((i + j, i + j + 1)),
            }
        }
    }
    let sec = |i: usize| i as f64 / RATE as f64;
    runs.into_iter().filter(|(a, b)| b - a >= shortest).map(|(a, b)| ((sec(a) - 0.05).max(0.0), sec(b) + 0.1)).collect()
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
        let max = c.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap_or(0);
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

    /// Crêtes d'un son : (durée en secondes, niveau).
    fn sound(v: &[(f64, u8)]) -> Vec<u8> {
        v.iter().flat_map(|(s, l)| vec![*l; (s * RATE as f64) as usize]).collect()
    }

    #[test]
    fn speech_is_found_over_the_background() {
        // Un clic bref est ignoré, une courte pause ne coupe pas, une longue si.
        let p = sound(&[(2.0, 12), (0.8, 140), (0.2, 12), (0.7, 120), (3.0, 12), (0.05, 200), (2.0, 12), (1.0, 100), (2.0, 12)]);
        let v = speech(&p, &[]);
        assert_eq!(v.len(), 2, "{v:?}");
        assert!((v[0].0 - 1.95).abs() < 0.02 && (v[0].1 - 3.8).abs() < 0.02, "{v:?}");
        assert!((v[1].0 - 8.7).abs() < 0.02 && (v[1].1 - 9.85).abs() < 0.02, "{v:?}");
        // Une phrase déjà posée n'est pas proposée de nouveau.
        let v = speech(&p, &[(2.1, 3.6)]);
        assert!(v.len() == 1 && v[0].0 > 8.0, "{v:?}");
    }

    #[test]
    fn speech_follows_the_level_of_each_scene() {
        // Scène calme, puis la même voix sur une musique constante.
        let p = sound(&[(20.0, 10), (1.0, 90), (20.0, 10), (20.0, 100), (1.0, 200), (20.0, 100)]);
        let v = speech(&p, &[]);
        assert!(v.iter().any(|x| (x.0 - 19.95).abs() < 0.02) && v.iter().any(|x| (x.0 - 60.95).abs() < 0.02), "{v:?}");
        assert!(v.len() <= 3, "la musique constante n'est pas une suite de phrases : {v:?}");
    }

    #[test]
    fn silence_proposes_nothing() {
        assert!(speech(&[], &[]).is_empty());
        assert!(speech(&sound(&[(60.0, 0)]), &[]).is_empty());
        assert!(speech(&sound(&[(60.0, 15)]), &[]).is_empty(), "souffle");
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
