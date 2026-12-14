//! Export des voix : un WAV par rôle, ou une maquette vidéo.

use crate::command;
use crate::takes::{encode, Take};
use crate::voices::Source;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

const RATE: u32 = 48000;
const BLOCK: usize = RATE as usize / 2;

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

struct Watch {
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
}

impl Watch {
    fn at(&self, p: f64) -> Result<(), String> {
        self.progress.store((p as f32).clamp(0.0, 1.0).to_bits(), Relaxed);
        if self.cancel.load(Relaxed) { Err("Export annulé.".into()) } else { Ok(()) }
    }
}

fn start(f: impl FnOnce(&Watch) -> Result<PathBuf, String> + Send + 'static) -> Job {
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

/// Son placé sous les voix : fichier, piste, et décalage entre le début du film et celui du fichier.
pub type Bed = (PathBuf, usize, f64);

/// Maquette : l'image, le son choisi et les voix. L'image est copiée telle quelle si le format de sortie l'accepte.
pub fn video(out: PathBuf, film_file: PathBuf, bed: Option<Bed>, takes: Vec<Take>, source: Source, normalize: bool, film: Film) -> Job {
    start(move |w| {
        let tmp = out.with_file_name(format!("{}.tmp.{}", out.file_stem().unwrap_or_default().to_string_lossy(), out.extension().unwrap_or_default().to_string_lossy()));
        let video_start = crate::probe::probe_video(&film_file)?.video_start;
        let mut last = String::new();
        for copy in [true, false] {
            match mux(&tmp, &film_file, video_start, bed.as_ref(), &takes, &source, normalize, &film, copy, w) {
                Ok(()) => {
                    return std::fs::rename(&tmp, &out).map(|_| out.clone()).map_err(|e| {
                        let _ = std::fs::remove_file(&tmp);
                        format!("Impossible d'écrire « {} » : {e}", out.display())
                    });
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    w.at(0.0)?;
                    last = e;
                }
            }
        }
        Err(last)
    })
}

#[allow(clippy::too_many_arguments)]
fn mux(out: &Path, film_file: &Path, video_start: f64, bed: Option<&Bed>, takes: &[Take], source: &Source, normalize: bool, film: &Film, copy: bool, w: &Watch) -> Result<(), String> {
    let mut c = command("ffmpeg");
    c.args(["-v", "error", "-nostdin", "-y", "-i"]).arg(film_file);
    c.args(["-f", "f32le", "-ar", &RATE.to_string(), "-ac", "1", "-i", "pipe:0"]);
    // L'image part `video_start` secondes après le début du fichier : tout le son s'y cale.
    let delay = |s: f64| if s > 0.0 { format!("adelay={:.0}:all=1", s * 1000.0) } else { "anull".into() };
    let voice = format!("[1:a]{},pan=stereo|c0=c0|c1=c0[v]", delay(video_start));
    let filter = match bed {
        Some((path, track, offset)) => {
            let input = if path == film_file { 0 } else { 2 };
            if input == 2 {
                if *offset > video_start {
                    c.args(["-ss", &format!("{:.6}", offset - video_start)]);
                }
                c.arg("-i").arg(path);
            }
            let late = if input == 2 { video_start - offset } else { 0.0 };
            format!("{voice};[{input}:a:{track}]{},aformat=channel_layouts=stereo:sample_rates={RATE}[b];[b][v]amix=inputs=2:duration=longest:normalize=0,alimiter=limit=0.95:level=0[a]", delay(late))
        }
        None => format!("{voice};[v]alimiter=limit=0.95:level=0[a]"),
    };
    c.args(["-filter_complex", &filter, "-map", "0:V:0", "-map", "[a]"]);
    c.args(if copy { &["-c:v", "copy"][..] } else { &["-c:v", "mpeg4", "-q:v", "3", "-pix_fmt", "yuv420p"][..] });
    c.args(["-c:a", "aac", "-b:a", "256k"]);
    c.arg(out);
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("FFmpeg est introuvable ({e})."))?;
    let mut err = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = err.read_to_string(&mut s);
        s
    });
    let mut input = child.stdin.take().unwrap();
    let mut v = source.voices(takes, normalize);
    let frames = (film.duration.max(v.end()) * RATE as f64).ceil() as u64;
    let mut n = 0u64;
    let mut stopped = Ok(());
    while n < frames {
        let mut b = vec![0f32; BLOCK.min((frames - n) as usize)];
        v.mix(n as f64 / RATE as f64, RATE as f64, &mut b);
        let bytes: Vec<u8> = b.iter().flat_map(|x| x.to_le_bytes()).collect();
        // Une erreur d'écriture : FFmpeg s'est arrêté, et dira pourquoi.
        if input.write_all(&bytes).is_err() {
            break;
        }
        n += b.len() as u64;
        stopped = w.at(n as f64 / frames as f64 * 0.99);
        if stopped.is_err() {
            let _ = child.kill();
            break;
        }
    }
    drop(input);
    let status = child.wait().map_err(|e| e.to_string())?;
    stopped?;
    if status.success() && n >= frames {
        return Ok(());
    }
    let text = errors.join().unwrap_or_default();
    Err(format!("La vidéo n'a pas pu être écrite. {}", text.lines().last().unwrap_or_default()))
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

    #[test]
    fn video_mixes_voices_over_the_bed() {
        if !crate::available() {
            return;
        }
        let (d, s, _) = sample("video", 48000);
        let src = Source { base: s.base().into(), side: None };
        // VI plus courte que le film, et qui commence une seconde avant lui.
        let make = |name: &str, args: &[&str]| {
            let p = d.join(name);
            assert!(command("ffmpeg").args(["-v", "error", "-y"]).args(args).arg(&p).status().unwrap().success());
            p
        };
        let film_file = make("film.mp4", &["-f", "lavfi", "-i", "testsrc2=s=320x180:r=25:d=14", "-f", "lavfi", "-i", "sine=f=1000:d=14", "-pix_fmt", "yuv420p", "-c:v", "mpeg4", "-c:a", "aac"]);
        let vi = make("vi.wav", &["-f", "lavfi", "-i", "aevalsrc='if(gt(t,3),0.2*sin(2*PI*300*t),0)':d=9"]);
        let read = |p: &Path| -> Vec<f32> {
            let o = command("ffmpeg").args(["-v", "error", "-i"]).arg(p).args(["-ac", "1", "-ar", "48000", "-f", "f32le", "pipe:1"]).output().unwrap();
            o.stdout.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
        };
        for (name, bed, quiet) in [("a.mp4", None, 1e-3), ("b.mkv", Some((vi.clone(), 0, 1.0)), 1e-3), ("c.mp4", Some((film_file.clone(), 0, 0.0)), 1.0)] {
            let out = finish(video(d.join(name), film_file.clone(), bed.clone(), s.takes(), src.clone(), false, film()));
            let v = read(&out);
            assert!(level(&v, 0.2, 1.8) < quiet, "{name}");
            assert!(level(&v, 10.2, 11.8) > 0.3, "{name} {}", level(&v, 10.2, 11.8));
            if name == "b.mkv" {
                assert!((level(&v, 2.2, 7.8) - 0.1414).abs() < 0.02, "la VI commence à 2 s : {}", level(&v, 2.2, 7.8));
                assert!(level(&v, 12.8, 13.8) < 1e-3);
            }
            assert!(crate::probe::probe_video(&out).unwrap().frames > 345);
        }
        // Annulation : rien ne reste.
        let j = video(d.join("z.mp4"), film_file, None, s.takes(), src, false, film());
        j.cancel();
        assert!(j.done.recv().unwrap().is_err());
        assert!(!d.join("z.mp4").exists() && !d.join("z.tmp.mp4").exists());
        drop(s);
        std::fs::remove_dir_all(d).unwrap();
    }
}
