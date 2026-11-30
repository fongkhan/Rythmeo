//! Sortie audio : FFmpeg décode et change la vitesse, cpal restitue.

use crate::command;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Session {
    buf: Mutex<VecDeque<[f32; 2]>>,
    /// Échantillons de silence restant à jouer avant le début du fichier.
    silence: AtomicU64,
    played: AtomicU64,
    stop: AtomicBool,
    rate: f64,
}

struct Shared {
    session: Mutex<Option<Arc<Session>>>,
    volume: AtomicU32,
    /// Délai annoncé par la carte son, en microsecondes.
    latency: AtomicU32,
    /// Délai ajouté par l'utilisateur (Bluetooth…), en microsecondes.
    extra: AtomicU32,
}

pub struct AudioOut {
    shared: Arc<Shared>,
    sample_rate: u32,
    _stream: cpal::Stream,
}

impl AudioOut {
    pub fn new() -> Result<Self, String> {
        keep_audio_system();
        let dev = cpal::default_host().default_output_device().ok_or("Aucune sortie audio.")?;
        let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
        let (sample_rate, channels) = (cfg.sample_rate().0, cfg.channels() as usize);
        let shared = Arc::new(Shared { session: Mutex::new(None), volume: AtomicU32::new(1f32.to_bits()), latency: AtomicU32::new(0), extra: AtomicU32::new(0) });
        let s2 = shared.clone();
        use cpal::SampleFormat as F;
        let c = cfg.config();
        let stream = match cfg.sample_format() {
            F::F32 => build::<f32>(&dev, &c, s2, channels),
            F::F64 => build::<f64>(&dev, &c, s2, channels),
            F::I16 => build::<i16>(&dev, &c, s2, channels),
            F::U16 => build::<u16>(&dev, &c, s2, channels),
            F::I32 => build::<i32>(&dev, &c, s2, channels),
            F::U8 => build::<u8>(&dev, &c, s2, channels),
            f => return Err(format!("Format de sortie non pris en charge : {f:?}")),
        }.map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(AudioOut { shared, sample_rate, _stream: stream })
    }

    pub fn set_volume(&self, v: f32) {
        self.shared.volume.store(v.to_bits(), Relaxed);
    }

    /// Délai supplémentaire entre l'envoi du son et son écoute, en millisecondes.
    pub fn set_extra_latency(&self, ms: u32) {
        self.shared.extra.store(ms.min(2000) * 1000, Relaxed);
    }

    /// Délai total pris en compte, en secondes.
    pub fn latency(&self) -> f64 {
        (self.shared.latency.load(Relaxed) + self.shared.extra.load(Relaxed)) as f64 / 1e6
    }

    /// Lance la lecture à `start` secondes (négatif : silence avant le début du fichier).
    pub fn play(&self, path: &Path, track: usize, start: f64, rate: f64) -> Result<(), String> {
        self.stop();
        let sr = self.sample_rate;
        let mut c = command("ffmpeg");
        c.args(["-v", "error", "-nostdin"]);
        if start > 0.0 {
            c.args(["-ss", &format!("{start:.6}")]);
        }
        c.arg("-i").arg(path).args(["-map", &format!("0:a:{track}"), "-vn"]);
        let af = tempo_filter(rate);
        if !af.is_empty() {
            c.args(["-af", &af]);
        }
        c.args(["-ac", "2", "-ar", &sr.to_string(), "-f", "f32le", "pipe:1"]);
        let mut child = c.spawn().map_err(|e| format!("FFmpeg est introuvable ({e})."))?;
        let mut out = child.stdout.take().unwrap();
        let silence = (-start / rate * sr as f64).max(0.0) as u64;
        let session = Arc::new(Session { buf: Mutex::default(), silence: AtomicU64::new(silence), played: AtomicU64::new(0), stop: AtomicBool::new(false), rate });
        let s = session.clone();
        std::thread::Builder::new().name("audio".into()).spawn(move || {
            let mut chunk = [0u8; 8192];
            while !s.stop.load(Relaxed) && out.read_exact(&mut chunk).is_ok() {
                let frames = chunk.chunks_exact(8).map(|b| {
                    let f = |i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
                    [f(0), f(4)]
                });
                s.buf.lock().unwrap().extend(frames);
                while !s.stop.load(Relaxed) && s.buf.lock().unwrap().len() > sr as usize / 2 {
                    std::thread::sleep(Duration::from_millis(15));
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        }).map_err(|e| e.to_string())?;
        *self.shared.session.lock().unwrap() = Some(session);
        Ok(())
    }

    pub fn stop(&self) {
        if let Some(s) = self.shared.session.lock().unwrap().take() {
            s.stop.store(true, Relaxed);
        }
    }

    /// Durée de média entendue depuis `play`, en secondes ; `None` tant que rien ne s'entend.
    pub fn elapsed(&self) -> Option<f64> {
        let g = self.shared.session.lock().unwrap();
        let s = g.as_ref()?;
        let n = s.played.load(Relaxed);
        heard(n as f64 / self.sample_rate as f64, self.latency()).map(|t| t * s.rate)
    }
}

/// Secondes entendues, sur `sent` secondes confiées à la carte son.
fn heard(sent: f64, latency: f64) -> Option<f64> {
    Some(sent - latency).filter(|t| sent > 0.0 && *t > 0.0)
}

impl Drop for AudioOut {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Garde le système audio de Windows (COM) ouvert jusqu'à la fin du processus.
/// cpal conserve un énumérateur global, mais referme COM avec le fil qui l'a ouvert : sans carte son
/// pour le retenir, l'énumérateur pourrait désigner une bibliothèque déjà déchargée.
fn keep_audio_system() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        let keeper = std::thread::Builder::new().name("système audio".into()).spawn(move || {
            drop(cpal::default_host().default_output_device());
            let _ = tx.send(());
            loop {
                std::thread::park();
            }
        });
        if keeper.is_ok() {
            let _ = rx.recv();
        }
    });
}

/// Sortie dans le format natif de la carte son.
fn build<T>(dev: &cpal::Device, cfg: &cpal::StreamConfig, shared: Arc<Shared>, channels: usize) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let mut mix: Vec<f32> = Vec::new();
    dev.build_output_stream(cfg, move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
        let t = info.timestamp();
        // Un délai absurde vient d'un pilote qui ne sait pas le dire.
        if let Some(d) = t.playback.duration_since(&t.callback).filter(|d| d.as_millis() < 1000) {
            shared.latency.store(d.as_micros() as u32, Relaxed);
        }
        mix.resize(out.len(), 0.0);
        fill(&shared, &mut mix, channels);
        for (o, s) in out.iter_mut().zip(&mix) {
            *o = T::from_sample(s.clamp(-1.0, 1.0));
        }
    }, |_| {}, None)
}

fn fill(shared: &Shared, out: &mut [f32], channels: usize) {
    out.fill(0.0);
    let Some(s) = shared.session.lock().unwrap().clone() else { return };
    let v = f32::from_bits(shared.volume.load(Relaxed));
    let mut buf = s.buf.lock().unwrap();
    let mut silence = s.silence.load(Relaxed);
    let mut n = 0;
    for frame in out.chunks_mut(channels) {
        if silence > 0 {
            silence -= 1;
            n += 1;
            continue;
        }
        let Some([l, r]) = buf.pop_front() else { break };
        n += 1;
        if channels == 1 {
            frame[0] = (l + r) * 0.5 * v;
        } else {
            frame[0] = l * v;
            frame[1] = r * v;
        }
    }
    s.silence.store(silence, Relaxed);
    s.played.fetch_add(n, Relaxed);
}

/// `atempo` n'accepte pas moins de 0,5 : on enchaîne les filtres.
fn tempo_filter(rate: f64) -> String {
    let mut r = rate.abs();
    if (r - 1.0).abs() < 1e-6 {
        return String::new();
    }
    let mut v = Vec::new();
    while r < 0.5 {
        v.push("atempo=0.5".to_string());
        r /= 0.5;
    }
    v.push(format!("atempo={r:.6}"));
    v.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_is_heard_after_the_latency() {
        assert_eq!(heard(0.0, 0.0), None);
        assert_eq!(heard(0.1, 0.25), None, "pas encore entendu");
        assert!((heard(0.5, 0.2).unwrap() - 0.3).abs() < 1e-9);
        assert_eq!(heard(0.01, 0.0), Some(0.01));
    }

    #[test]
    fn tempo() {
        assert_eq!(tempo_filter(1.0), "");
        assert_eq!(tempo_filter(0.25), "atempo=0.5,atempo=0.500000");
        assert_eq!(tempo_filter(0.75), "atempo=0.750000");
        assert_eq!(tempo_filter(3.0), "atempo=3.000000");
    }
}
