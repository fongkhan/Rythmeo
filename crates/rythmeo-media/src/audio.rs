//! Sortie audio : FFmpeg décode et change la vitesse, cpal restitue.

use crate::command;
use crate::voices::Voices;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Son à lire : fichier, piste, instant de départ (négatif : silence avant le début du fichier), volume.
pub struct Input {
    pub path: PathBuf,
    pub track: usize,
    pub start: f64,
    pub gain: f32,
}

struct Session {
    buf: Mutex<VecDeque<[f32; 2]>>,
    played: AtomicU64,
    stop: AtomicBool,
    rate: f64,
}

/// Bip du décompte : échantillons restants, fréquence, position.
type Beep = (u32, f32, u32);

struct Shared {
    beep: Mutex<Option<Beep>>,
    rate: f32,
    session: Mutex<Option<Arc<Session>>>,
    volume: AtomicU32,
    /// Délai annoncé par la carte son, en microsecondes.
    latency: AtomicU32,
    /// Délai ajouté par l'utilisateur (Bluetooth…), en microsecondes.
    extra: AtomicU32,
    /// La carte son a signalé une erreur : elle ne demandera plus rien.
    broken: AtomicBool,
    opened: Instant,
    /// Dernière demande de la carte son, en millisecondes depuis l'ouverture.
    asked: AtomicU64,
}

/// Nom de la sortie muette des essais.
#[doc(hidden)]
pub const DEAF: &str = "Sortie muette des essais";

/// Une sortie vivante demande du son en continu, même à l'arrêt ; au-delà de ce silence, elle est perdue.
const LOST: Duration = Duration::from_millis(1000);

impl Shared {
    fn new(rate: u32) -> Shared {
        Shared {
            beep: Mutex::new(None), rate: rate as f32, session: Mutex::new(None), volume: AtomicU32::new(1f32.to_bits()), latency: AtomicU32::new(0), extra: AtomicU32::new(0),
            broken: AtomicBool::new(false), opened: Instant::now(), asked: AtomicU64::new(0),
        }
    }

    fn lost(&self, since_open: Duration) -> bool {
        self.broken.load(Relaxed) || since_open.saturating_sub(Duration::from_millis(self.asked.load(Relaxed))) > LOST
    }
}

pub struct AudioOut {
    shared: Arc<Shared>,
    sample_rate: u32,
    /// Nom de la sortie ouverte.
    device: String,
    _stream: cpal::Stream,
}

/// Sorties branchées.
pub fn outputs() -> Vec<String> {
    keep_audio_system();
    cpal::default_host().output_devices().map(|d| d.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}

fn output(wanted: Option<&str>) -> Option<cpal::Device> {
    let host = cpal::default_host();
    // Les essais peuvent jouer ailleurs que dans la sortie de l'ordinateur.
    #[cfg(debug_assertions)]
    let test = std::env::var("RYTHMEO_SORTIE").ok();
    #[cfg(debug_assertions)]
    let wanted = wanted.or(test.as_deref());
    wanted.and_then(|n| host.output_devices().ok()?.find(|d| d.name().is_ok_and(|x| x == n))).or_else(|| host.default_output_device())
}

impl AudioOut {
    pub fn new() -> Result<Self, String> {
        Self::open(None)
    }

    /// Ouvre la sortie `wanted`, ou celle de l'ordinateur si elle n'est pas choisie ou pas branchée.
    pub fn open(wanted: Option<&str>) -> Result<Self, String> {
        keep_audio_system();
        let dev = output(wanted).ok_or("Aucune sortie audio.")?;
        let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
        let (sample_rate, channels) = (cfg.sample_rate().0, cfg.channels() as usize);
        let device = dev.name().unwrap_or_default();
        let shared = Arc::new(Shared::new(sample_rate));
        // Pour les essais : une sortie ouverte qui ne demande jamais de son.
        let s2 = if cfg!(debug_assertions) && wanted == Some(DEAF) { Arc::new(Shared::new(sample_rate)) } else { shared.clone() };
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
        Ok(AudioOut { shared, sample_rate, device, _stream: stream })
    }

    /// Vrai si la carte son ne joue plus : débranchée, réglages changés, pilote relancé… Il faut la rouvrir.
    pub fn lost(&self) -> bool {
        self.shared.lost(self.shared.opened.elapsed())
    }

    /// Vrai si la carte son s'est tue presque dès l'ouverture, sans signaler d'erreur : la rouvrir n'y changera rien.
    pub fn stalled(&self) -> bool {
        self.lost() && !self.shared.broken.load(Relaxed) && self.shared.asked.load(Relaxed) < LOST.as_millis() as u64
    }

    /// Nom de la sortie ouverte.
    pub fn device(&self) -> &str {
        &self.device
    }

    /// Fait comme si la carte son s'était arrêtée, pour les essais.
    #[doc(hidden)]
    pub fn simulate_loss(&self) {
        self.shared.broken.store(true, Relaxed);
    }

    /// Vrai si la sortie à utiliser n'est plus celle-ci.
    pub fn moved(&self, wanted: Option<&str>) -> bool {
        output(wanted).and_then(|d| d.name().ok()).is_some_and(|n| n != self.device)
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

    /// Bip court, par-dessus le reste.
    pub fn beep(&self, hertz: f32) {
        *self.shared.beep.lock().unwrap() = Some((self.sample_rate * 3 / 20, hertz, 0));
    }

    /// Lance la lecture de sons mêlés, qui partent du même instant, avec des voix à partir de l'instant donné du film.
    /// Sans son : du silence, sous les voix.
    pub fn play(&self, inputs: &[Input], voices: Option<(Voices, f64)>, rate: f64) -> Result<(), String> {
        self.stop();
        let sr = self.sample_rate;
        let mut child = None;
        let mut silence = 0;
        if let Some(first) = inputs.first() {
            let start = first.start;
            let mut c = command("ffmpeg");
            c.args(["-v", "error", "-nostdin"]);
            for i in inputs {
                if i.start > 0.0 {
                    c.args(["-ss", &format!("{:.6}", i.start)]);
                }
                c.arg("-i").arg(&i.path);
            }
            c.args(["-filter_complex", &mix_filter(inputs, rate), "-map", "[son]"]);
            c.args(["-ac", "2", "-ar", &sr.to_string(), "-f", "f32le", "pipe:1"]);
            child = Some(c.spawn().map_err(|e| format!("FFmpeg est introuvable ({e})."))?);
            silence = (-start / rate * sr as f64).max(0.0) as u64;
        }
        let session = Arc::new(Session { buf: Mutex::default(), played: AtomicU64::new(0), stop: AtomicBool::new(false), rate });
        let s = session.clone();
        std::thread::Builder::new().name("audio".into()).spawn(move || {
            let mut out = child.as_mut().and_then(|c| c.stdout.take());
            let mut voices = voices;
            let mut sent = 0u64;
            let mut bytes = [0u8; 8192];
            while !s.stop.load(Relaxed) {
                let mut frames = vec![[0f32; 2]; 1024];
                let quiet = silence.min(frames.len() as u64) as usize;
                silence -= quiet as u64;
                let room = &mut bytes[..(frames.len() - quiet) * 8];
                let got = out.as_mut().map_or(0, |o| read_full(o, room));
                if got < room.len() {
                    // Son plus court que le film : la lecture continue en silence.
                    out = None;
                }
                for (f, b) in frames[quiet..].iter_mut().zip(room[..got].as_chunks::<8>().0) {
                    let at = |i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
                    *f = [at(0), at(4)];
                }
                if let Some((v, from)) = &mut voices {
                    let mut mono = [0f32; 1024];
                    v.mix(*from + sent as f64 / sr as f64, sr as f64, &mut mono);
                    for (f, m) in frames.iter_mut().zip(mono) {
                        f[0] += m;
                        f[1] += m;
                    }
                }
                sent += frames.len() as u64;
                s.buf.lock().unwrap().extend(frames);
                while !s.stop.load(Relaxed) && s.buf.lock().unwrap().len() > sr as usize / 2 {
                    std::thread::sleep(Duration::from_millis(15));
                }
            }
            if let Some(mut c) = child {
                let _ = c.kill();
                let _ = c.wait();
            }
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
        // Une sortie perdue n'avance plus : la lecture suit alors sa propre horloge.
        if self.lost() {
            return None;
        }
        let g = self.shared.session.lock().unwrap();
        let s = g.as_ref()?;
        let n = s.played.load(Relaxed);
        heard(n as f64 / self.sample_rate as f64, self.latency()).map(|t| t * s.rate)
    }
}

/// Mélange des sons, à la vitesse voulue.
fn mix_filter(inputs: &[Input], rate: f64) -> String {
    let mut f: String = inputs.iter().enumerate().map(|(k, i)| format!("[{k}:a:{}]volume={:.3}[s{k}];", i.track, i.gain)).collect();
    f.extend((0..inputs.len()).map(|k| format!("[s{k}]")));
    f += &format!("amix=inputs={}:duration=longest:normalize=0", inputs.len());
    let tempo = tempo_filter(rate);
    if !tempo.is_empty() {
        f += &format!(",{tempo}");
    }
    f + "[son]"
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

/// Lit jusqu'à remplir `b`, ou jusqu'à la fin.
fn read_full(r: &mut impl Read, b: &mut [u8]) -> usize {
    let mut n = 0;
    while n < b.len() {
        match r.read(&mut b[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    n / 8 * 8
}

/// Garde le système audio de Windows (COM) ouvert jusqu'à la fin du processus.
/// cpal conserve un énumérateur global, mais referme COM avec le fil qui l'a ouvert : sans carte son
/// pour le retenir, l'énumérateur pourrait désigner une bibliothèque déjà déchargée.
pub(crate) fn keep_audio_system() {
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
    let failed = shared.clone();
    dev.build_output_stream(cfg, move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
        shared.asked.store(shared.opened.elapsed().as_millis() as u64, Relaxed);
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
    }, move |_| failed.broken.store(true, Relaxed), None)
}

fn fill(shared: &Shared, out: &mut [f32], channels: usize) {
    out.fill(0.0);
    session(shared, out, channels);
    let mut beep = shared.beep.lock().unwrap();
    if let Some((left, hertz, n)) = &mut *beep {
        for frame in out.chunks_mut(channels) {
            if *left == 0 {
                break;
            }
            // Attaque et chute de quelques millisecondes, sans claquement.
            let shape = (*n as f32 / 400.0).min(*left as f32 / 2000.0).min(1.0);
            let v = 0.2 * shape * (*n as f32 * *hertz * std::f32::consts::TAU / shared.rate).sin();
            frame.iter_mut().take(2).for_each(|x| *x += v);
            *left -= 1;
            *n += 1;
        }
    }
    if beep.is_some_and(|b| b.0 == 0) {
        *beep = None;
    }
}

fn session(shared: &Shared, out: &mut [f32], channels: usize) {
    let Some(s) = shared.session.lock().unwrap().clone() else { return };
    let v = f32::from_bits(shared.volume.load(Relaxed));
    let mut buf = s.buf.lock().unwrap();
    let mut n = 0;
    for frame in out.chunks_mut(channels) {
        let Some([l, r]) = buf.pop_front() else { break };
        n += 1;
        if channels == 1 {
            frame[0] = (l + r) * 0.5 * v;
        } else {
            frame[0] = l * v;
            frame[1] = r * v;
        }
    }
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
    fn a_dead_output_is_noticed() {
        let s = Shared::new(48_000);
        let ms = Duration::from_millis;
        assert!(!s.lost(ms(900)), "elle s'ouvre");
        assert!(s.lost(ms(1100)), "elle n'a jamais rien demandé");
        s.asked.store(60_000, Relaxed);
        assert!(!s.lost(ms(60_020)) && !s.lost(ms(59_990)) && s.lost(ms(61_500)));
        s.broken.store(true, Relaxed);
        assert!(s.lost(ms(60_000)), "erreur signalée");
    }

    #[test]
    fn sound_is_heard_after_the_latency() {
        assert_eq!(heard(0.0, 0.0), None);
        assert_eq!(heard(0.1, 0.25), None, "pas encore entendu");
        assert!((heard(0.5, 0.2).unwrap() - 0.3).abs() < 1e-9);
        assert_eq!(heard(0.01, 0.0), Some(0.01));
    }

    #[test]
    fn sounds_are_mixed() {
        let i = |track, gain| Input { path: "x".into(), track, start: 0.0, gain };
        assert_eq!(mix_filter(&[i(2, 1.0)], 1.0), "[0:a:2]volume=1.000[s0];[s0]amix=inputs=1:duration=longest:normalize=0[son]");
        assert_eq!(mix_filter(&[i(0, 1.0), i(0, 0.25)], 3.0), "[0:a:0]volume=1.000[s0];[1:a:0]volume=0.250[s1];[s0][s1]amix=inputs=2:duration=longest:normalize=0,atempo=3.000000[son]");
    }

    #[test]
    fn tempo() {
        assert_eq!(tempo_filter(1.0), "");
        assert_eq!(tempo_filter(0.25), "atempo=0.5,atempo=0.500000");
        assert_eq!(tempo_filter(0.75), "atempo=0.750000");
        assert_eq!(tempo_filter(3.0), "atempo=3.000000");
    }
}
