//! Entrée micro.

use crate::takes::{Finished, Places, Take, Writer};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Échantillons captés, et l'instant du premier.
struct Block {
    at: Instant,
    data: Vec<f32>,
}

type Tap = Box<dyn FnMut(Instant, &[f32]) + Send>;

#[derive(Default)]
struct Shared {
    /// Crête depuis la dernière lecture.
    peak: AtomicU32,
    sink: Mutex<Option<Sender<Block>>>,
    tap: Mutex<Option<Tap>>,
    failed: AtomicBool,
}

pub struct Mic {
    shared: Arc<Shared>,
    pub name: String,
    pub rate: u32,
    pub channels: u16,
    _stream: Option<cpal::Stream>,
}

/// Micros branchés.
pub fn list() -> Vec<String> {
    crate::audio::keep_audio_system();
    cpal::default_host().input_devices().map(|d| d.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}

impl Mic {
    /// Ouvre un micro. S'il a disparu, celui du système : voir `name`.
    pub fn open(name: Option<&str>, channel: usize) -> Result<Mic, String> {
        crate::audio::keep_audio_system();
        let host = cpal::default_host();
        let chosen = name.and_then(|n| host.input_devices().ok()?.find(|d| d.name().is_ok_and(|x| x == n)));
        let dev = chosen.or_else(|| host.default_input_device()).ok_or("Aucun micro n'est branché.")?;
        let cfg = dev.default_input_config().map_err(|e| format!("Le micro n'est pas disponible : {e}"))?;
        let shared = Arc::new(Shared::default());
        let (c, n) = (cfg.config(), cfg.channels() as usize);
        let channel = channel.min(n.saturating_sub(1));
        use cpal::SampleFormat as F;
        let stream = match cfg.sample_format() {
            F::F32 => build::<f32>(&dev, &c, shared.clone(), channel),
            F::F64 => build::<f64>(&dev, &c, shared.clone(), channel),
            F::I16 => build::<i16>(&dev, &c, shared.clone(), channel),
            F::U16 => build::<u16>(&dev, &c, shared.clone(), channel),
            F::I32 => build::<i32>(&dev, &c, shared.clone(), channel),
            F::U8 => build::<u8>(&dev, &c, shared.clone(), channel),
            f => return Err(format!("Format de micro non pris en charge : {f:?}")),
        }.map_err(|e| format!("Le micro refuse de s'ouvrir ({e}). Vérifiez l'autorisation du micro dans les réglages du système."))?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Mic { shared, name: dev.name().unwrap_or_default(), rate: c.sample_rate.0, channels: c.channels, _stream: Some(stream) })
    }

    /// Micro sans matériel, alimenté par `feed` : pour les essais.
    pub fn fake(rate: u32) -> Mic {
        Mic { shared: Arc::default(), name: "Essai".into(), rate, channels: 1, _stream: None }
    }

    pub fn feed(&self, at: Instant, data: Vec<f32>) {
        self.shared.receive(at, data);
    }

    /// Crête depuis le dernier appel, de 0 à 1.
    pub fn peak(&self) -> f32 {
        f32::from_bits(self.shared.peak.swap(0, Relaxed))
    }

    /// Micro débranché ou en erreur.
    pub fn failed(&self) -> bool {
        self.shared.failed.load(Relaxed)
    }

    /// Fait suivre chaque bloc capté, avec l'instant de son premier échantillon.
    pub fn tap(&self, f: impl FnMut(Instant, &[f32]) + Send + 'static) {
        *self.shared.tap.lock().unwrap() = Some(Box::new(f));
    }

    /// Commence une prise. `base` absente : la prise va directement en secours.
    pub fn record(&self, base: Option<PathBuf>, places: &Places, film: &str, doc: &str, take: Take) -> Recording {
        let (tx, rx) = channel::<Block>();
        let first = Arc::new(OnceLock::new());
        let start = Arc::new(Mutex::new(None));
        let (done_tx, done) = channel();
        let gaps = Arc::new(AtomicU32::new(0));
        let (f2, s2, g2, rate) = (first.clone(), start.clone(), gaps.clone(), take.rate as f64);
        let (places, film, doc) = (places.clone(), film.to_string(), doc.to_string());
        std::thread::spawn(move || {
            let mut w = Writer::new(base.as_deref(), &places, &film, &doc, take);
            while let Ok(b) = rx.recv() {
                let at: Instant = *f2.get_or_init(|| b.at);
                // Un trou dans la capture : du silence garde la suite à sa place.
                let late = b.at.saturating_duration_since(at).as_secs_f64() - w.frames() as f64 / rate;
                if late > 0.06 && late < 10.0 {
                    g2.fetch_add(1, Relaxed);
                    w.push(&vec![0.0; (late * rate).round() as usize]);
                }
                w.push(&b.data);
            }
            let exact = *s2.lock().unwrap();
            let _ = done_tx.send(w.finish(exact));
        });
        *self.shared.sink.lock().unwrap() = Some(tx);
        Recording { shared: self.shared.clone(), first, start, done, gaps, offsets: Vec::new() }
    }
}

impl Shared {
    fn receive(&self, at: Instant, data: Vec<f32>) {
        let p = data.iter().fold(0f32, |m, x| m.max(x.abs()));
        self.peak.fetch_max(p.to_bits(), Relaxed);
        if let Some(f) = self.tap.lock().unwrap().as_mut() {
            f(at, &data);
        }
        if let Some(s) = self.sink.lock().unwrap().as_ref() {
            let _ = s.send(Block { at, data });
        }
    }
}

fn build<T>(dev: &cpal::Device, cfg: &cpal::StreamConfig, shared: Arc<Shared>, channel: usize) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    let n = cfg.channels.max(1) as usize;
    let s2 = shared.clone();
    dev.build_input_stream(cfg, move |input: &[T], info: &cpal::InputCallbackInfo| {
        let t = info.timestamp();
        // Un délai absurde vient d'un pilote qui ne sait pas le dire : on suppose le bloc tout juste rempli.
        let late = t.callback.duration_since(&t.capture).filter(|d| d.as_millis() < 1000);
        let now = Instant::now();
        let at = now.checked_sub(late.unwrap_or(Duration::ZERO)).unwrap_or(now);
        let data = input.chunks_exact(n).map(|f| cpal::Sample::to_sample::<f32>(f[channel])).collect();
        shared.receive(at, data);
    }, move |_| s2.failed.store(true, Relaxed), None)
}

/// Prise en cours d'écriture.
pub struct Recording {
    shared: Arc<Shared>,
    first: Arc<OnceLock<Instant>>,
    start: Arc<Mutex<Option<f64>>>,
    done: Receiver<Finished>,
    /// Trous comblés dans la capture.
    pub gaps: Arc<AtomicU32>,
    offsets: Vec<f64>,
}

impl Recording {
    /// Note que l'instant `film` du film s'entend et se voit en ce moment.
    pub fn observe(&mut self, now: Instant, film: f64) {
        if let Some(t) = self.first.get() {
            self.offsets.push(film - now.saturating_duration_since(*t).as_secs_f64());
        }
    }

    /// Vrai si le micro envoie du son.
    pub fn hears(&self) -> bool {
        self.first.get().is_some()
    }

    /// Arrête la capture. `latency` : retard du micro que le pilote n'annonce pas, en secondes.
    pub fn stop(&mut self, latency: f64) {
        let mut v = std::mem::take(&mut self.offsets);
        if !v.is_empty() {
            v.sort_by(f64::total_cmp);
            *self.start.lock().unwrap() = Some(v[v.len() / 2] - latency);
        }
        *self.shared.sink.lock().unwrap() = None;
    }

    /// Résultat, une fois tout écrit.
    pub fn poll(&self) -> Option<Finished> {
        match self.done.try_recv() {
            Ok(f) => Some(f),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Finished::Lost),
        }
    }

    /// Attend la fin de l'écriture.
    pub fn wait(&self) -> Finished {
        self.done.recv_timeout(Duration::from_secs(20)).unwrap_or(Finished::Lost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::takes::*;

    #[test]
    fn recording_is_placed_and_gaps_are_filled() {
        let d = std::env::temp_dir().join(format!("rythmeo-micro-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let p = Places::new(&d);
        let s = Store::open(&p, None, "", None, true).unwrap().unwrap();
        let take = Take {
            id: new_id(), role: "z".into(), role_name: "Z".into(), number: 1, start: 8.0, from: 10.0, to: 12.0, rate: 48000, frames: 0, status: Status::Proposed,
            kept: false, nudge: 0, parts: vec![], issues: String::new(), lufs: None, peak: None, created: 0, touched: 0, state: State::Recording,
        };
        let m = Mic::fake(48000);
        let mut r = m.record(Some(s.base().to_path_buf()), &p, &s.film, "", take);
        let t0 = Instant::now();
        // Un bloc manque : 100 ms.
        for k in (0..100u64).filter(|k| !(50..60).contains(k)) {
            m.feed(t0 + Duration::from_millis(k * 10), vec![0.25; 480]);
            while !r.hears() {
                std::thread::sleep(Duration::from_millis(2));
            }
            // À la seconde k/100, le film en est à 8,5 s de plus, à peu près.
            r.observe(t0 + Duration::from_millis(k * 10), 8.5 + k as f64 * 0.01 + if k % 2 == 0 { 0.002 } else { -0.002 });
        }
        assert!((m.peak() - 0.25).abs() < 1e-6 && m.peak() == 0.0);
        r.stop(0.1);
        let Finished::Stored(_) = r.wait() else { panic!() };
        let t = &s.takes()[0];
        assert_eq!((t.frames, r.gaps.load(Relaxed)), (48000, 1));
        assert!((t.start - 8.4).abs() < 0.003, "{}", t.start);
        let v = s.sound(t);
        assert!(v[24_100].abs() < 1e-6 && (v[30_000] - 0.25).abs() < 1e-5);
        drop(s);
        std::fs::remove_dir_all(d).unwrap();
    }
}
