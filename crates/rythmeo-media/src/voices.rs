//! Prises placées dans le film : écoute et export.

use crate::takes::{Reader, State, Take};
use std::path::{Path, PathBuf};

/// Ce qu'on garde autour du passage visé, en secondes.
pub const BEFORE: f64 = 1.0;
pub const AFTER: f64 = 0.5;
/// Fondu aux extrémités.
const FADE: f64 = 0.01;

struct Placed {
    id: String,
    rate: f64,
    /// Instant du premier échantillon, réglage fin compris.
    start: f64,
    /// Bornes entendues.
    from: f64,
    to: f64,
    gain: f32,
}

pub struct Voices {
    items: Vec<Placed>,
    reader: Reader,
}

/// Gain qui amène une prise à −16 LUFS sans dépasser −1,5 dB en crête.
pub fn normal_gain(t: &Take) -> f32 {
    let Some(l) = t.lufs.filter(|l| *l > -70.0) else { return 1.0 };
    let db = (-16.0 - l).min(t.peak.map_or(0.0, |p| -1.5 - p)).clamp(-40.0, 40.0);
    10f64.powf(db / 20.0) as f32
}

impl Voices {
    pub fn new(base: &Path, side: Option<&Path>, takes: &[Take], normalize: bool) -> Self {
        let items = takes.iter().filter(|t| t.state == State::Ready && t.frames > 0).map(|t| {
            let start = t.start + t.nudge as f64 / 1000.0;
            Placed {
                id: t.id.clone(), rate: t.rate as f64, start, from: (t.from - BEFORE).max(start), to: (t.to + AFTER).min(start + t.duration()),
                gain: if normalize { normal_gain(t) } else { 1.0 },
            }
        }).filter(|p| p.to > p.from).collect();
        Voices { items, reader: Reader::open(base, side) }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Fin de la dernière prise, en secondes de film.
    pub fn end(&self) -> f64 {
        self.items.iter().map(|p| p.to).fold(0.0, f64::max)
    }

    /// Ajoute à `out` (mono) les voix à partir de l'instant `at`.
    pub fn mix(&mut self, at: f64, rate: f64, out: &mut [f32]) {
        let end = at + out.len() as f64 / rate;
        for p in &self.items {
            if p.to <= at || p.from >= end {
                continue;
            }
            let i0 = ((p.from - at) * rate).ceil().max(0.0) as usize;
            let i1 = (((p.to - at) * rate).ceil() as usize).min(out.len());
            if i0 >= i1 {
                continue;
            }
            let src = |i: usize| (at + i as f64 / rate - p.start) * p.rate;
            let first = src(i0);
            let same = (p.rate - rate).abs() < 1e-6;
            let margin = if same { 0 } else { (HALF as f64 * (p.rate / rate).max(1.0)).ceil() as i64 + 1 };
            let from = first.round() as i64 - margin;
            let mut buf = vec![0f32; (src(i1) - first).ceil() as usize + 2 * margin as usize + 2];
            self.reader.read(&p.id, from, &mut buf);
            for (k, o) in out[i0..i1].iter_mut().enumerate() {
                let v = if same { buf[k] } else { resample(&buf, first + k as f64 * p.rate / rate - from as f64, rate / p.rate) };
                let t = at + (i0 + k) as f64 / rate;
                let fade = ((t - p.from).min(p.to - t) / FADE).clamp(0.0, 1.0) as f32;
                *o += v * p.gain * fade;
            }
        }
    }
}

const HALF: usize = 16;

/// Valeur de `s` à la position `x`, par sinus cardinal fenêtré ; `k` < 1 quand la cadence baisse.
pub(crate) fn resample(s: &[f32], x: f64, k: f64) -> f32 {
    let cut = k.min(1.0);
    let half = HALF as f64 / cut;
    let (a, b) = ((x - half).ceil().max(0.0) as usize, ((x + half).floor().max(0.0) as usize + 1).min(s.len()));
    let mut sum = 0.0;
    for (i, v) in s.iter().enumerate().take(b).skip(a) {
        let d = x - i as f64;
        let t = std::f64::consts::PI * d * cut;
        let sinc = if t.abs() < 1e-9 { 1.0 } else { t.sin() / t };
        let w = 0.5 + 0.5 * (std::f64::consts::PI * d / half).cos();
        sum += *v as f64 * sinc * w * cut;
    }
    sum as f32
}

/// Où lire les prises.
#[derive(Debug, Clone)]
pub struct Source {
    pub base: PathBuf,
    pub side: Option<PathBuf>,
}

impl Source {
    pub fn voices(&self, takes: &[Take], normalize: bool) -> Voices {
        Voices::new(&self.base, self.side.as_deref(), takes, normalize)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::takes::*;

    /// Une prise d'un son de 440 Hz, à la cadence donnée, avec son dossier.
    pub fn sample(name: &str, rate: u32) -> (PathBuf, Store, Places) {
        let d = std::env::temp_dir().join(format!("rythmeo-voix-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let p = Places::new(&d);
        let s = Store::open(&p, None, "", None, true).unwrap().unwrap();
        let t = Take {
            id: new_id(), role: "zoe".into(), role_name: "Zoé".into(), number: 1, start: 8.0, from: 10.0, to: 12.0, rate, frames: 0, status: Status::Proposed,
            kept: true, nudge: 0, parts: vec![], issues: String::new(), lufs: None, peak: None, created: 0, touched: 0, state: State::Recording,
        };
        let mut w = Writer::new(Some(s.base()), &p, &s.film, "", t);
        let v: Vec<f32> = (0..rate * 5).map(|i| 0.5 * (i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin()).collect();
        v.chunks(1000).for_each(|c| w.push(c));
        assert!(matches!(w.finish(None), Finished::Stored(_)));
        (d, s, p)
    }

    #[test]
    fn voices_fall_in_place_at_any_rate() {
        for rate in [48000, 44100, 96000] {
            let (d, s, _) = sample(&rate.to_string(), rate);
            let mut v = Voices::new(s.base(), None, &s.takes(), false);
            assert!((v.end() - 12.5).abs() < 1e-9);
            let (mut whole, mut blocks) = (vec![0f32; 48000 * 2], vec![0f32; 48000 * 2]);
            v.mix(10.0, 48000.0, &mut whole);
            // Par blocs : mêmes échantillons, sans raccord audible.
            blocks.chunks_mut(1024).enumerate().for_each(|(k, b)| v.mix(10.0 + k as f64 * 1024.0 / 48000.0, 48000.0, b));
            for i in 0..whole.len() {
                let want = 0.5 * ((2.0 + i as f64 / 48000.0) * 440.0 * std::f64::consts::TAU).sin() as f32;
                assert!((whole[i] - want).abs() < 0.002, "{rate} {i} {} {want}", whole[i]);
                assert!((whole[i] - blocks[i]).abs() < 0.002);
            }
            let mut out = vec![1f32; 480];
            v.mix(8.0, 48000.0, &mut out);
            assert!(out.iter().all(|x| *x == 1.0), "l'élan ne s'entend pas");
            drop((v, s));
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn gain_reaches_the_level_without_clipping() {
        let (d, s, _) = sample("gain", 48000);
        let mut t = s.takes().remove(0);
        t.lufs = Some(-26.0);
        t.peak = Some(-20.0);
        assert!((normal_gain(&t) - 10f32.powf(0.5)).abs() < 1e-4);
        t.peak = Some(-3.0);
        assert!((20.0 * normal_gain(&t).log10() - 1.5).abs() < 1e-3);
        drop(s);
        std::fs::remove_dir_all(d).unwrap();
    }
}
