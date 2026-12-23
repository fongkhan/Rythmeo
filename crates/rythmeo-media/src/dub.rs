//! Export des voix : un WAV par rôle.

use crate::takes::{encode, Take};
use crate::voices::Source;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

pub(crate) const RATE: u32 = 48000;
pub(crate) const BLOCK: usize = RATE as usize / 2;

pub struct Job {
    pub done: Receiver<Result<PathBuf, String>>,
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    /// De 0 à 1.
    pub fn progress(&self) -> f32 {
        f32::from_bits(self.progress.load(Relaxed))
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Relaxed);
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub(crate) struct Watch {
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
}

impl Watch {
    pub(crate) fn at(&self, p: f64) -> Result<(), String> {
        self.progress.store((p as f32).clamp(0.0, 1.0).to_bits(), Relaxed);
        if self.cancel.load(Relaxed) { Err("Export annulé.".into()) } else { Ok(()) }
    }
}

pub(crate) fn start(f: impl FnOnce(&Watch) -> Result<PathBuf, String> + Send + 'static) -> Job {
    let (tx, done) = channel();
    let (progress, cancel) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
    let w = Watch { progress: progress.clone(), cancel: cancel.clone() };
    std::thread::spawn(move || {
        let _ = tx.send(f(&w));
    });
    Job { done, progress, cancel }
}

/// Film à exporter.
#[derive(Debug, Clone)]
pub struct Film {
    /// Timecode de la première image, en secondes depuis minuit.
    pub timestamp: f64,
    /// Durée, en secondes ; au moins jusqu'à la dernière prise.
    pub duration: f64,
    /// AAAA-MM-JJ et HH:MM:SS.
    pub date: (String, String),
}

/// Nom de fichier sans caractère interdit.
pub fn file_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let t = t.trim().trim_end_matches('.').to_string();
    if t.is_empty() { "Sans nom".into() } else { t }
}

/// Un WAV 48 kHz 24 bits par rôle, tous de la durée du film, horodatés (Broadcast Wave).
pub fn wavs(dir: PathBuf, stem: String, roles: Vec<(String, Vec<Take>)>, source: Source, normalize: bool, film: Film) -> Job {
    start(move |w| {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut used: Vec<String> = Vec::new();
        let count = roles.len() as f64;
        for (k, (name, takes)) in roles.iter().enumerate() {
            let mut base = file_name(&format!("{stem} - {name}"));
            while used.contains(&base.to_lowercase()) {
                base.push_str(" bis");
            }
            used.push(base.to_lowercase());
            let path = dir.join(format!("{base}.wav"));
            let tmp = dir.join(format!("{base}.wav.tmp"));
            let r = wav(&tmp, name, takes, &source, normalize, &film, |p| w.at((k as f64 + p) / count));
            if let Err(e) = r.and_then(|_| std::fs::rename(&tmp, &path).map_err(|e| e.to_string())) {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        }
        Ok(dir)
    })
}

fn wav(path: &Path, name: &str, takes: &[Take], source: &Source, normalize: bool, film: &Film, at: impl Fn(f64) -> Result<(), String>) -> Result<(), String> {
    let mut v = source.voices(takes, normalize);
    let frames = (film.duration.max(v.end()) * RATE as f64).ceil() as u64;
    if frames * 3 > u32::MAX as u64 - 4096 {
        return Err("Le film est trop long pour un fichier WAV.".into());
    }
    let e = |e: std::io::Error| format!("Impossible d'écrire « {} » : {e}", path.display());
    let mut f = BufWriter::new(File::create(path).map_err(e)?);
    f.write_all(&header(name, frames, film)).map_err(e)?;
    let mut n = 0u64;
    while n < frames {
        let mut b = vec![0f32; BLOCK.min((frames - n) as usize)];
        v.mix(n as f64 / RATE as f64, RATE as f64, &mut b);
        f.write_all(&encode(&b)).map_err(e)?;
        n += b.len() as u64;
        at(n as f64 / frames as f64)?;
    }
    if (frames * 3) % 2 == 1 {
        f.write_all(&[0]).map_err(e)?;
    }
    f.into_inner().map_err(|e| e.to_string())?.sync_all().map_err(e)
}

/// En-tête Broadcast Wave mono 24 bits.
fn header(name: &str, frames: u64, film: &Film) -> Vec<u8> {
    let data = (frames * 3) as u32;
    let mut b = Vec::new();
    let text = |b: &mut Vec<u8>, s: &str, n: usize| {
        // Le bloc bext est en ASCII.
        let mut t: Vec<u8> = s.chars().map(|c| if c.is_ascii() { c as u8 } else { b'?' }).take(n).collect();
        t.resize(n, 0);
        b.extend(t);
    };
    text(&mut b, name, 256);
    text(&mut b, "Rythmeo", 32);
    text(&mut b, "", 32);
    text(&mut b, &film.date.0, 10);
    text(&mut b, &film.date.1, 8);
    b.extend_from_slice(&((film.timestamp * RATE as f64).round() as u64).to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.resize(602, 0);
    let mut h = Vec::new();
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(4 + 8 + 602 + 8 + 16 + 8 + data + (data & 1)).to_le_bytes());
    h.extend_from_slice(b"WAVEbext");
    h.extend_from_slice(&602u32.to_le_bytes());
    h.extend(b);
    h.extend_from_slice(b"fmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    for n in [1u16, 1] {
        h.extend_from_slice(&n.to_le_bytes());
    }
    h.extend_from_slice(&RATE.to_le_bytes());
    h.extend_from_slice(&(RATE * 3).to_le_bytes());
    for n in [3u16, 24] {
        h.extend_from_slice(&n.to_le_bytes());
    }
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data.to_le_bytes());
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voices::tests::sample;

    fn film() -> Film {
        Film { timestamp: 3600.0, duration: 14.0, date: ("2026-11-30".into(), "20:00:00".into()) }
    }

    fn finish(j: Job) -> PathBuf {
        j.done.recv().unwrap().unwrap()
    }

    /// Niveau moyen d'un passage, en valeur efficace.
    fn level(s: &[f32], from: f64, to: f64) -> f64 {
        let v = &s[(from * 48000.0) as usize..(to * 48000.0) as usize];
        (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
    }

    #[test]
    fn wav_carries_its_timecode() {
        let (d, s, _) = sample("wav", 48000);
        let src = Source { base: s.base().into(), side: None };
        let dir = finish(wavs(d.join("out"), "film".into(), vec![("Zoé / 1".into(), s.takes()), ("zoé _ 1".into(), s.takes())], src, false, film()));
        let p = dir.join("film - Zoé _ 1.wav");
        assert!(dir.join("film - zoé _ 1 bis.wav").exists());
        assert!((crate::bwf::time_reference(&p).unwrap() - 3600.0).abs() < 1e-6);
        let b = std::fs::read(&p).unwrap();
        let at = b.windows(4).position(|w| w == b"data").unwrap() + 8;
        let v = crate::takes::decode(&b[at..]);
        assert_eq!(v.len(), 14 * 48000);
        assert!((u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize + 8) == b.len());
        assert!(level(&v, 0.0, 8.9) < 1e-6 && (level(&v, 10.0, 12.0) - 0.3535).abs() < 0.01 && level(&v, 12.6, 14.0) < 1e-6);
        drop(s);
        std::fs::remove_dir_all(d).unwrap();
    }
}
