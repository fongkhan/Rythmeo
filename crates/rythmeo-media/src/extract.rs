//! Ce qui part vers DDD : le son d'un film, ou le film remis en Matroska. Sans nom ni métadonnées.

use crate::{command, probe::MediaInfo};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// Suivi d'une conversion : secondes faites ; rend faux pour l'arrêter.
pub type Step<'a> = &'a (dyn Fn(f64) -> bool + Sync);

/// Formats que demandent les travaux.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Stéréo 48 kHz.
    Wide,
    /// Mono 16 kHz.
    Speech,
}

/// Conteneurs que DDD accepte pour une vidéo.
const ACCEPTED: &[&str] = &["mov", "mp4", "m4a", "matroska", "webm", "avi"];

/// Vrai si le film doit d'abord être remis en Matroska.
pub fn needs_remux(info: &MediaInfo) -> bool {
    !info.container.split(',').any(|c| ACCEPTED.contains(&c))
}

/// Vrai si le fichier porte une pièce jointe, que DDD refuse. Les pistes de données, timecode compris, sont admises.
pub fn has_attachments(path: &Path) -> bool {
    let out = command("ffprobe").args(["-v", "error", "-show_entries", "stream=codec_type", "-of", "csv=p=0"]).arg(path).output();
    out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| l.trim().trim_end_matches(',') == "attachment"))
}

/// Écrit en FLAC la piste `track`, qui commence à la première image. `trim` : secondes à rogner.
pub fn sound(src: &Path, track: usize, trim: f64, shape: Shape, out: &Path, step: Step) -> Result<(), String> {
    let mut c = command("ffmpeg");
    c.args(["-v", "error", "-nostdin", "-y", "-i"]).arg(src).args(["-map", &format!("0:a:{track}"), "-vn", "-sn", "-dn"]);
    // Un son qui commence plus tard que le fichier, ou troué, garde sa place.
    let mut af = "aresample=async=1:first_pts=0".to_string();
    if trim > 0.0 {
        af += &format!(",atrim=start={trim:.6},asetpts=PTS-STARTPTS");
    }
    c.args(["-af", &af]);
    match shape {
        Shape::Wide => c.args(["-ac", "2", "-ar", "48000"]),
        Shape::Speech => c.args(["-ac", "1", "-ar", "16000"]),
    };
    c.args(["-c:a", "flac", "-sample_fmt", "s16"]);
    run(c, "flac", out, step)
}

/// Remet l'image et le son en Matroska, sans rien recompresser. Des métadonnées, seul le timecode de départ reste.
pub fn remux(src: &Path, info: &MediaInfo, out: &Path, step: Step) -> Result<(), String> {
    let mut c = command("ffmpeg");
    c.args(["-v", "error", "-nostdin", "-y", "-i"]).arg(src).args(["-map", "0:V:0", "-map", "0:a?", "-c", "copy"]);
    if let Some(tc) = &info.timecode {
        c.args(["-metadata", &format!("timecode={tc}")]);
    }
    run(c, "matroska", out, step).map_err(|e| match e.as_str() {
        "Arrêté." => e,
        _ => "Cette vidéo n'entre pas dans un fichier Matroska : DDD ne peut pas la recevoir telle quelle.".into(),
    })
}

fn run(mut c: Command, format: &str, out: &Path, step: Step) -> Result<(), String> {
    c.args(["-map_metadata", "-1", "-map_chapters", "-1", "-fflags", "+bitexact", "-flags:a", "+bitexact", "-progress", "pipe:1", "-f", format]).arg(out);
    let mut child = c.spawn().map_err(|e| format!("FFmpeg est introuvable ({e})."))?;
    let lines = child.stdout.take().map(|s| BufReader::new(s).lines());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in lines.into_iter().flatten().map_while(Result::ok) {
            if let Some(us) = l.strip_prefix("out_time_us=").and_then(|s| s.trim().parse::<f64>().ok()) {
                let _ = tx.send(us / 1e6);
            }
        }
    });
    let mut done = 0.0;
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        done = rx.try_iter().last().unwrap_or(done);
        if !step(done) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(out);
            return Err("Arrêté.".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    if status.success() && std::fs::metadata(out).is_ok_and(|m| m.len() > 0) {
        return Ok(());
    }
    let _ = std::fs::remove_file(out);
    Err("FFmpeg n'a pas pu préparer ce fichier pour l'envoi.".into())
}

/// WAV mono 24 bits sans métadonnées, à 48 kHz au plus.
pub fn wav(sound: &[f32], rate: u32) -> Vec<u8> {
    const MAX: u32 = 48_000;
    let down: Vec<f32>;
    let (sound, rate) = if rate > MAX {
        let k = rate as f64 / MAX as f64;
        down = (0..(sound.len() as f64 / k) as usize).map(|i| crate::voices::resample(sound, i as f64 * k, 1.0 / k)).collect();
        (&down[..], MAX)
    } else {
        (sound, rate)
    };
    let data = crate::takes::encode(sound);
    let mut h = Vec::with_capacity(44 + data.len() + 1);
    let n = data.len() as u32;
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + n + (n & 1)).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    for x in [1u16, 1] {
        h.extend_from_slice(&x.to_le_bytes());
    }
    for x in [rate, rate * 3] {
        h.extend_from_slice(&x.to_le_bytes());
    }
    for x in [3u16, 24] {
        h.extend_from_slice(&x.to_le_bytes());
    }
    h.extend_from_slice(b"data");
    h.extend_from_slice(&n.to_le_bytes());
    h.extend(data);
    if n % 2 == 1 {
        h.push(0);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("rythmeo-extrait-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn ffmpeg(args: &[&str], out: &Path) {
        assert!(command("ffmpeg").args(["-v", "error", "-y"]).args(args).arg(out).status().unwrap().success());
    }
    fn samples(p: &Path, rate: &str) -> Vec<i16> {
        let o = command("ffmpeg").args(["-v", "error", "-i"]).arg(p).args(["-ac", "1", "-ar", rate, "-f", "s16le", "pipe:1"]).output().unwrap();
        o.stdout.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
    }

    #[test]
    fn sound_is_extracted_trimmed_and_anonymous() {
        if !crate::available() {
            return;
        }
        let d = dir("son");
        let src = d.join("a.mkv");
        // Un claquement à 1 s, sur la seconde piste, dans un fichier bavard.
        ffmpeg(&["-f", "lavfi", "-i", "testsrc=s=64x48:r=25:d=3", "-f", "lavfi", "-i", "anullsrc=d=3", "-f", "lavfi", "-i", "aevalsrc='between(t,1,1.02)':s=48000:d=3",
            "-map", "0", "-map", "1", "-map", "2", "-metadata", "title=SECRET", "-metadata:s:a:1", "title=SECRET2", "-c:v", "mpeg4", "-c:a", "flac"], &src);
        for (shape, rate, channels) in [(Shape::Wide, 48000, 2), (Shape::Speech, 16000, 1)] {
            let out = d.join("x.flac");
            sound(&src, 1, 0.5, shape, &out, &|_| true).unwrap();
            let s = samples(&out, "16000");
            let at = s.iter().position(|x| *x > 8000).unwrap() as f64 / 16000.0;
            assert!((at - 0.5).abs() < 0.003, "{at}");
            let b = std::fs::read(&out).unwrap();
            assert!(!b.windows(6).any(|w| w == b"SECRET") && !b.windows(4).any(|w| w == b"Lavf"));
            // Deux extractions du même son sont identiques.
            let again = d.join("y.flac");
            sound(&src, 1, 0.5, shape, &again, &|_| true).unwrap();
            assert_eq!(std::fs::read(&again).unwrap(), b);
            let o = command("ffprobe").args(["-v", "error", "-show_entries", "stream=sample_rate,channels", "-of", "csv=p=0"]).arg(&out).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), format!("{rate},{channels}"));
        }
        let out = d.join("z.flac");
        assert!(sound(&src, 5, 0.0, Shape::Wide, &out, &|_| true).is_err() && sound(&src, 0, 0.0, Shape::Wide, &out, &|_| false).is_err() && !out.exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn late_sound_keeps_its_place() {
        if !crate::available() {
            return;
        }
        let d = dir("tard");
        let src = d.join("a.mkv");
        ffmpeg(&["-f", "lavfi", "-i", "testsrc=s=64x48:r=25:d=3", "-itsoffset", "1.2", "-f", "lavfi", "-i", "aevalsrc='between(t,0,0.02)':s=48000:d=1", "-map", "0", "-map", "1", "-c:v", "mpeg4", "-c:a", "flac"], &src);
        let out = d.join("x.flac");
        sound(&src, 0, 0.2, Shape::Speech, &out, &|_| true).unwrap();
        let at = samples(&out, "16000").iter().position(|x| *x > 8000).unwrap() as f64 / 16000.0;
        assert!((at - 1.0).abs() < 0.01, "{at}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn other_containers_are_remuxed() {
        if !crate::available() {
            return;
        }
        let d = dir("remux");
        let (mxf, mov) = (d.join("a.mxf"), d.join("a.mov"));
        ffmpeg(&["-f", "lavfi", "-i", "testsrc=s=720x576:r=25:d=1", "-f", "lavfi", "-i", "sine=d=1:r=48000", "-timecode", "10:00:00:00", "-c:v", "mpeg2video", "-c:a", "pcm_s16le"], &mxf);
        ffmpeg(&["-f", "lavfi", "-i", "testsrc=s=64x48:r=25:d=1", "-timecode", "01:00:00:00", "-c:v", "mpeg4"], &mov);
        let info = probe::probe_video(&mxf).unwrap();
        assert!(needs_remux(&info) && !needs_remux(&probe::probe_video(&mov).unwrap()));
        assert!(!has_attachments(&mov), "la piste de timecode est admise");
        let (note, joined) = (d.join("note.txt"), d.join("jointe.mkv"));
        std::fs::write(&note, "note").unwrap();
        assert!(command("ffmpeg").args(["-v", "error", "-y", "-i"]).arg(&mov).args(["-map", "0:v", "-c", "copy", "-attach"]).arg(&note).args(["-metadata:s:t", "mimetype=text/plain"]).arg(&joined).status().unwrap().success());
        assert!(has_attachments(&joined));
        let whole = d.join("sans.mkv");
        remux(&joined, &probe::probe_video(&joined).unwrap(), &whole, &|_| true).unwrap();
        assert!(!has_attachments(&whole) && probe::probe_video(&whole).unwrap().timecode.as_deref() == Some("01:00:00:00"));
        let out = d.join("a.mkv");
        remux(&mxf, &info, &out, &|_| true).unwrap();
        let i = probe::probe_video(&out).unwrap();
        assert!(i.timecode.as_deref() == Some("10:00:00:00"), "{:?}", i.timecode);
        assert!(!needs_remux(&i) && !has_attachments(&out) && i.has_audio && (i.duration - 1.0).abs() < 0.1);
        assert!(remux(&note, &info, &d.join("x.mkv"), &|_| true).unwrap_err().contains("n'entre pas"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn takes_become_plain_wavs() {
        let s: Vec<f32> = (0..96_000).map(|i| 0.5 * (i as f32 / 96_000.0 * 440.0 * std::f32::consts::TAU).sin()).collect();
        let w = wav(&s, 96_000);
        assert_eq!((&w[..4], u32::from_le_bytes(w[24..28].try_into().unwrap()), w.len()), (&b"RIFF"[..], 48_000, 44 + 48_000 * 3));
        let back = crate::takes::decode(&w[44..]);
        assert!(back.iter().enumerate().skip(100).take(1000).all(|(i, x)| (x - 0.5 * (i as f32 / 48_000.0 * 440.0 * std::f32::consts::TAU).sin()).abs() < 0.002));
        let w = wav(&[0.0; 3], 44_100);
        assert!(w.len() == 44 + 10 && u32::from_le_bytes(w[40..44].try_into().unwrap()) == 9 && u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize == w.len() - 8);
    }
}
