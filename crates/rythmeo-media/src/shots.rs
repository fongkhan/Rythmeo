//! Détection automatique des changements de plan.

use crate::command;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

const W: usize = 64;
const H: usize = 36;

/// Compare des vignettes successives ; un plan change sur un saut net par rapport au mouvement récent.
pub struct Detector {
    prev: Option<Vec<u8>>,
    recent: f32,
    index: i64,
    last_cut: i64,
    min_gap: i64,
}

impl Detector {
    pub fn new(min_gap: i64) -> Self {
        Detector { prev: None, recent: 0.0, index: 0, last_cut: 0, min_gap: min_gap.max(1) }
    }

    /// Renvoie vrai si cette image commence un nouveau plan.
    pub fn feed(&mut self, img: &[u8]) -> bool {
        let i = self.index;
        self.index += 1;
        let Some(prev) = self.prev.replace(img.to_vec()) else { return false };
        let diff = prev.iter().zip(img).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / img.len() as f32;
        let cut = diff > 7.0 && diff > 3.5 * self.recent + 4.0 && i - self.last_cut >= self.min_gap;
        if cut {
            self.last_cut = i;
        } else {
            self.recent += (diff - self.recent) * 0.2;
        }
        cut
    }
}

pub enum Event {
    Shot(i64),
    Progress(i64),
    Done,
    Error(String),
}

pub struct Job {
    pub events: Receiver<Event>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed);
    }
}

/// Analyse toute la vidéo en arrière-plan. `min_ms` : intervalle minimum entre deux plans.
pub fn detect(path: &Path, fps: f64, min_ms: u32) -> Result<Job, String> {
    let mut child = command("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"]).arg(path)
        .args(["-map", "0:V:0", "-an", "-sn", "-vf", &format!("scale={W}:{H}:flags=area"), crate::fps_mode(), "passthrough", "-pix_fmt", "gray", "-f", "rawvideo", "pipe:1"])
        .spawn().map_err(|e| format!("FFmpeg est introuvable ({e})."))?;
    let mut out = child.stdout.take().unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let c2 = cancel.clone();
    let (tx, events) = channel();
    let gap = (min_ms as f64 / 1000.0 * fps).round() as i64;
    std::thread::spawn(move || {
        let mut d = Detector::new(gap);
        let mut img = vec![0u8; W * H];
        let mut n = 0;
        while !c2.load(Relaxed) && out.read_exact(&mut img).is_ok() {
            if d.feed(&img) {
                let _ = tx.send(Event::Shot(n));
            }
            n += 1;
            if n % 25 == 0 {
                let _ = tx.send(Event::Progress(n));
            }
        }
        let cancelled = c2.load(Relaxed);
        if cancelled {
            let _ = child.kill();
        }
        let _ = child.wait();
        let _ = tx.send(if n == 0 && !cancelled { Event::Error("La vidéo n'a pas pu être analysée.".into()) } else { Event::Done });
    });
    Ok(Job { events, cancel })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_cuts_and_respects_gap() {
        let mut d = Detector::new(5);
        let mut cuts = Vec::new();
        for i in 0..40i64 {
            // Deux plans nets (10 et 30) et un flash trop proche (12).
            let base: u8 = match i { 10..=11 => 200, 12..=29 => 40, 30.. => 150, _ => 90 };
            let img: Vec<u8> = (0..W * H).map(|p| base + ((p as i64 + i) % 3) as u8).collect();
            if d.feed(&img) {
                cuts.push(i);
            }
        }
        assert_eq!(cuts, [10, 30]);
    }
}
