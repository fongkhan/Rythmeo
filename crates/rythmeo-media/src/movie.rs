//! Export du film : image d'origine ou redessinée, plusieurs pistes de son, sous-titres.

use crate::command;
use crate::dub::{start, Film, Job, Watch, BLOCK, RATE};
use crate::takes::Take;
use crate::voices::Source;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;

/// Son : fichier, piste, et décalage entre le début du film et celui du fichier.
pub type Bed = (PathBuf, usize, f64);

pub enum Sound {
    /// Un son tel quel.
    Plain(Bed),
    /// Les voix enregistrées, sur ce son amené à ce volume.
    Mix(Option<(Bed, f32)>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Light,
    Good,
    Best,
    /// Pour un logiciel de montage : image et son presque sans perte.
    ProRes,
}

/// Image redessinée.
pub struct Picture {
    /// Taille du film, taille de l'image finale, et place du film dedans.
    pub size: (u32, u32),
    pub canvas: (u32, u32),
    pub at: (u32, u32),
    /// Secondes de noir avant le film, le temps du décompte.
    pub lead: u32,
    pub deinterlace: bool,
    /// Dessin au format ASS, et timecode à compter avec sa cadence.
    pub overlay: Option<String>,
    pub timecode: Option<(String, u32, u32)>,
}

impl Picture {
    fn filter(&self) -> String {
        let ((pw, ph), (w, h), (x, y)) = (self.size, self.canvas, self.at);
        let mut f = String::from("[0:V:0]");
        if self.deinterlace {
            f += "yadif=0:-1:0,";
        }
        f += &format!("scale={pw}:{ph}:flags=bicubic,setsar=1");
        if self.lead > 0 {
            f += &format!(",tpad=start_duration={}:color=black", self.lead);
        }
        if (pw, ph) != (w, h) {
            f += &format!(",pad={w}:{h}:{x}:{y}:black");
        }
        if self.overlay.is_some() {
            f += ",ass=f=dessin.ass:fontsdir=polices";
        }
        if let Some((tc, num, den)) = &self.timecode {
            let size = (ph as f32 * 0.035).max(12.0);
            f += &format!(",drawtext=fontfile=polices/Hack-Regular.ttf:timecode='{}':timecode_rate={num}/{den}:fontsize={size:.0}:fontcolor=white:box=1:boxcolor=black@0.6:boxborderw=8:x=w-tw-20:y=20", tc.replace(':', "\\:"));
        }
        f
    }

    fn prepare(&self, fonts: &Fonts) -> Result<Work, String> {
        let work = Work::new().map_err(|e| format!("Impossible de préparer l'export : {e}"))?;
        if let Some(t) = &self.overlay {
            work.put("dessin.ass", t.as_bytes())?;
        }
        for (name, data) in fonts {
            work.put(&format!("polices/{name}"), data)?;
        }
        Ok(work)
    }
}

/// Polices du dessin : nom de fichier et contenu.
pub type Fonts = Vec<(&'static str, Vec<u8>)>;

/// L'image que donnerait l'export, `at` secondes après le début du fichier : largeur, hauteur et points RVBA.
/// Elle tient dans `room`.
pub fn preview(film: &Path, at: f64, p: &Picture, fonts: &Fonts, room: (u32, u32)) -> Result<(usize, usize, Vec<u8>), String> {
    let work = p.prepare(fonts)?;
    let k = (room.0 as f64 / p.canvas.0 as f64).min(room.1 as f64 / p.canvas.1 as f64).min(1.0);
    let (w, h) = [p.canvas.0, p.canvas.1].map(|x| ((x as f64 * k) as usize).max(2)).into();
    let o = command("ffmpeg").current_dir(&work.0).args(["-v", "error", "-nostdin", "-ss", &format!("{:.6}", (at - 0.002).max(0.0)), "-i"]).arg(full(film))
        .args(["-filter_complex", &format!("{},scale={w}:{h}:flags=area[image]", p.filter()), "-map", "[image]", "-frames:v", "1", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"])
        .output().map_err(|e| format!("FFmpeg est introuvable ({e})."))?;
    if o.stdout.len() == w * h * 4 { Ok((w, h, o.stdout)) } else { Err("Pas d'aperçu à cet endroit du film.".into()) }
}

pub struct Movie {
    pub out: PathBuf,
    pub film_file: PathBuf,
    pub film: Film,
    /// Sans elle, l'image est copiée si le format de sortie l'accepte.
    pub picture: Option<Picture>,
    /// Taille d'affichage du film, pour le débit.
    pub size: (u32, u32),
    pub quality: Quality,
    /// Pistes, avec leur nom ; la première est celle qu'on entend d'abord.
    pub sounds: Vec<(&'static str, Sound)>,
    pub voices: Option<(Source, Vec<Take>, bool)>,
    /// Sous-titres SRT à activer dans le lecteur.
    pub subtitles: Option<String>,
    /// Passage du film, en secondes.
    pub range: Option<(f64, f64)>,
    /// Timecode inscrit dans le fichier.
    pub timecode: Option<String>,
    pub fonts: Fonts,
}

/// Vrai si ce FFmpeg sait écrire dans l'image.
pub fn can_draw() -> bool {
    static CAN: OnceLock<bool> = OnceLock::new();
    *CAN.get_or_init(|| {
        let Ok(o) = command("ffmpeg").args(["-hide_banner", "-filters"]).output() else { return false };
        let t = String::from_utf8_lossy(&o.stdout);
        ["ass", "drawtext"].iter().all(|f| t.lines().any(|l| l.split_whitespace().nth(1) == Some(f)))
    })
}

/// Premier encodeur H.264 qui marche sur cet ordinateur, carte graphique d'abord.
fn h264() -> Option<&'static str> {
    static NAME: OnceLock<Option<&str>> = OnceLock::new();
    *NAME.get_or_init(|| {
        ["h264_nvenc", "h264_qsv", "h264_amf", "h264_videotoolbox", "libx264", "h264_mf", "libopenh264"].into_iter().find(|n| {
            command("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=s=1280x720:r=25:d=0.4", "-pix_fmt", "yuv420p", "-c:v", n, "-b:v", "4M", "-f", "null", "-"])
                .status().is_ok_and(|s| s.success())
        })
    })
}

/// FFmpeg tourne dans le dossier de travail : un chemin relatif s'y perdrait.
fn full(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.into())
}

/// Dossier de travail, effacé à la fin.
struct Work(PathBuf);

impl Work {
    fn new() -> std::io::Result<Self> {
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("rythmeo-export-{}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
        std::fs::create_dir_all(d.join("polices"))?;
        Ok(Work(d))
    }

    fn put(&self, name: &str, data: &[u8]) -> Result<(), String> {
        std::fs::write(self.0.join(name), data).map_err(|e| format!("Impossible de préparer l'export : {e}"))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn export(m: Movie) -> Job {
    start(move |w| {
        let tmp = m.out.with_file_name(format!("{}.tmp.{}", m.out.file_stem().unwrap_or_default().to_string_lossy(), m.out.extension().unwrap_or_default().to_string_lossy()));
        let info = crate::probe::probe_video(&m.film_file)?;
        let work = match &m.picture {
            Some(p) => p.prepare(&m.fonts)?,
            None => Work::new().map_err(|e| format!("Impossible de préparer l'export : {e}"))?,
        };
        if let Some(t) = &m.subtitles {
            work.put("sous-titres.srt", t.as_bytes())?;
        }
        // Copie d'abord, si rien ne touche l'image ; puis H.264 ; en dernier le MPEG-4, que tout FFmpeg sait écrire.
        let mut tries = Vec::new();
        if m.quality == Quality::ProRes {
            tries.push("prores_ks");
        } else {
            if m.picture.is_none() && m.range.is_none() {
                tries.push("copy");
            }
            tries.extend(h264());
            tries.push("mpeg4");
        }
        let mut last = String::new();
        for codec in tries {
            let r = mux(&m, &tmp, &info, codec, &work.0, w).and_then(|_| {
                std::fs::rename(&tmp, &m.out).map_err(|e| format!("Impossible d'écrire « {} » : {e}", m.out.display()))
            });
            match r {
                Ok(()) => return Ok(m.out.clone()),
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

fn mux(m: &Movie, out: &Path, info: &crate::probe::MediaInfo, codec: &str, work: &Path, w: &Watch) -> Result<(), String> {
    let mut c = command("ffmpeg");
    // Les fichiers du dessin sont nommés depuis ce dossier : pas de chemin à échapper dans les filtres.
    c.current_dir(work);
    c.args(["-v", "error", "-nostdin", "-y", "-progress", "pipe:1"]);
    let voices = m.voices.as_ref().map(|(s, t, n)| s.voices(t, *n));
    let whole = m.film.duration.max(voices.as_ref().map_or(0.0, |v| v.end()));
    let (from, to) = m.range.unwrap_or((0.0, whole));
    // Instant du film où commence la sortie. L'image part parfois un peu après le début du fichier : une copie garde
    // ce retard, et tout le son s'y cale ; une image redessinée commence pile à la première image voulue.
    let begin = if m.picture.is_some() || m.range.is_some() { from } else { -info.video_start };
    let film_at = begin + info.video_start;
    if film_at > 0.002 {
        c.args(["-ss", &format!("{:.6}", film_at - 0.002)]);
    }
    c.arg("-i").arg(full(&m.film_file));
    let mut inputs = 1;
    // Pendant le décompte, tout le son attend.
    let lead = m.picture.as_ref().map_or(0.0, |p| p.lead as f64);
    let delay = |s: f64| if s > 0.0005 { format!("adelay={:.0}:all=1", s * 1000.0) } else { "anull".into() };

    let mut graph: Vec<String> = Vec::new();
    let mixes = m.sounds.iter().filter(|s| matches!(s.1, Sound::Mix(_))).count();
    let voices = voices.filter(|_| mixes > 0);
    if voices.is_some() {
        c.args(["-f", "f32le", "-ar", &RATE.to_string(), "-ac", "1", "-i", "pipe:0"]);
        let outs: String = (0..mixes).map(|k| format!("[v{k}]")).collect();
        graph.push(format!("[{inputs}:a]{},pan=stereo|c0=c0|c1=c0,asplit={mixes}{outs}", delay((-begin).max(0.0) + lead)));
        inputs += 1;
    }
    let mut bed = |c: &mut std::process::Command, (path, track, offset): &Bed| {
        if *path == m.film_file {
            return format!("[0:a:{track}]{}", if lead > 0.0 { format!("aresample=async=1:first_pts=0,{}", delay(lead)) } else { "anull".into() });
        }
        let at = begin + offset;
        if at > 0.0 {
            c.args(["-ss", &format!("{at:.6}")]);
        }
        c.arg("-i").arg(full(path));
        inputs += 1;
        format!("[{}:a:{track}]{}", inputs - 1, delay((-at).max(0.0) + lead))
    };
    let mut k = 0;
    for (i, (_, s)) in m.sounds.iter().enumerate() {
        match s {
            Sound::Plain(b) => {
                let b = bed(&mut c, b);
                graph.push(format!("{b}[s{i}]"));
            }
            Sound::Mix(b) => {
                let v = if voices.is_some() { format!("[v{k}]") } else { return Err("Aucune voix à exporter.".into()) };
                k += 1;
                match b {
                    Some((b, gain)) => {
                        let b = bed(&mut c, b);
                        graph.push(format!("{b},aformat=channel_layouts=stereo:sample_rates={RATE},volume={gain:.4}[b{i}]"));
                        graph.push(format!("[b{i}]{v}amix=inputs=2:duration=longest:normalize=0,alimiter=limit=0.95:level=0[s{i}]"));
                    }
                    None => graph.push(format!("{v}alimiter=limit=0.95:level=0[s{i}]")),
                }
            }
        }
    }
    if m.subtitles.is_some() {
        if begin < 0.0 {
            c.args(["-itsoffset", &format!("{:.6}", -begin)]);
        }
        c.args(["-i", "sous-titres.srt"]);
        inputs += 1;
    }

    let copy = codec == "copy";
    if let Some(p) = &m.picture {
        graph.push(p.filter() + "[image]");
    }
    if !graph.is_empty() {
        c.args(["-filter_complex", &graph.join(";")]);
    }
    c.args(["-map", if m.picture.is_some() { "[image]" } else { "0:V:0" }]);
    c.args(["-c:v", codec]);
    let (wide, high) = m.picture.as_ref().map_or(m.size, |p| p.canvas);
    match m.quality {
        _ if copy => {}
        Quality::ProRes => {
            c.args(["-profile:v", "3", "-pix_fmt", "yuv422p10le"]);
        }
        q => {
            let bits = match q { Quality::Light => 0.05, Quality::Good => 0.1, _ => 0.2 } * if codec == "mpeg4" { 1.8 } else { 1.0 };
            let rate = (wide as f64 * high as f64 * info.fps().clamp(12.0, 120.0) * bits).max(800_000.0);
            c.args(["-b:v", &format!("{rate:.0}"), "-pix_fmt", "yuv420p"]);
        }
    }
    for (i, (name, _)) in m.sounds.iter().enumerate() {
        c.args(["-map", &format!("[s{i}]")]);
        for tag in ["title", "handler_name"] {
            c.args([&format!("-metadata:s:a:{i}"), &format!("{tag}={name}")]);
        }
        c.args([format!("-disposition:a:{i}").as_str(), if i == 0 { "default" } else { "0" }]);
    }
    c.args(if m.quality == Quality::ProRes { &["-c:a", "pcm_s24le"][..] } else { &["-c:a", "aac", "-b:a", "256k"][..] });
    let ext = out.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if m.subtitles.is_some() {
        c.args(["-map", &format!("{}:s:0", inputs - 1), "-c:s", if ext == "mkv" { "srt" } else { "mov_text" }]);
    }
    if let Some(t) = &m.timecode {
        c.args(["-timecode", t]);
    }
    if ext != "mkv" {
        c.args(["-movflags", "+faststart"]);
    }
    if m.range.is_some() {
        c.args(["-t", &format!("{:.6}", to - from + lead)]);
    }
    c.arg(full(out));

    c.stdin(if voices.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("FFmpeg est introuvable ({e})."))?;
    let mut err = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = err.read_to_end(&mut s);
        String::from_utf8_lossy(&s).into_owned()
    });
    let feeding = voices.map(|mut v| {
        let mut input = child.stdin.take().unwrap();
        let first = begin.max(0.0);
        let frames = ((to - first) * RATE as f64).ceil().max(0.0) as u64;
        std::thread::spawn(move || {
            let mut n = 0u64;
            while n < frames {
                let mut b = vec![0f32; BLOCK.min((frames - n) as usize)];
                v.mix(first + n as f64 / RATE as f64, RATE as f64, &mut b);
                let bytes: Vec<u8> = b.iter().flat_map(|x| x.to_le_bytes()).collect();
                // Une erreur d'écriture : FFmpeg s'est arrêté, et dira pourquoi.
                if input.write_all(&bytes).is_err() {
                    return;
                }
                n += b.len() as u64;
            }
        })
    });
    let mut stopped = Ok(());
    for l in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
        let done = l.strip_prefix("out_time_us=").and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0) / 1e6;
        if l.starts_with("out_time_us=") {
            stopped = w.at((done / (to - from + lead).max(0.1)).min(0.99));
        }
        if stopped.is_err() {
            let _ = child.kill();
            break;
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if let Some(t) = feeding {
        let _ = t.join();
    }
    let text = errors.join().unwrap_or_default();
    stopped?;
    if status.success() {
        return Ok(());
    }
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

    fn read(p: &Path, track: usize) -> Vec<f32> {
        let o = command("ffmpeg").args(["-v", "error", "-i"]).arg(p).args(["-map", &format!("0:a:{track}"), "-ac", "1", "-ar", "48000", "-f", "f32le", "pipe:1"]).output().unwrap();
        o.stdout.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
    }

    /// Image `t` secondes après le début, en gris.
    fn grey(p: &Path, t: f64, w: usize, h: usize) -> Vec<u8> {
        let o = command("ffmpeg").args(["-v", "error", "-ss", &t.to_string(), "-i"]).arg(p).args(["-frames:v", "1", "-pix_fmt", "gray", "-f", "rawvideo", "pipe:1"]).output().unwrap();
        assert_eq!(o.stdout.len(), w * h);
        o.stdout
    }

    fn make(p: PathBuf, args: &[&str]) -> PathBuf {
        assert!(command("ffmpeg").args(["-v", "error", "-y"]).args(args).arg(&p).status().unwrap().success());
        p
    }

    #[test]
    fn the_movie_mixes_voices_over_the_bed() {
        if !crate::available() {
            return;
        }
        let (d, s, _) = sample("video", 48000);
        let src = Source { base: s.base().into(), side: None };
        // VI plus courte que le film, et qui commence une seconde avant lui.
        let film_file = make(d.join("film.mp4"), &["-f", "lavfi", "-i", "testsrc2=s=320x180:r=25:d=14", "-f", "lavfi", "-i", "sine=f=1000:d=14", "-pix_fmt", "yuv420p", "-c:v", "mpeg4", "-c:a", "aac"]);
        let vi = make(d.join("vi.wav"), &["-f", "lavfi", "-i", "aevalsrc='if(gt(t,3),0.2*sin(2*PI*300*t),0)':d=9"]);
        let movie = |name: &str, sounds| Movie {
            out: d.join(name), film_file: film_file.clone(), film: film(), picture: None, size: (320, 180), quality: Quality::Good, sounds,
            voices: Some((src.clone(), s.takes(), false)), subtitles: None, range: None, timecode: None, fonts: Vec::new(),
        };
        for (name, bed, quiet) in [("a.mp4", None, 1e-3), ("b.mkv", Some(((vi.clone(), 0, 1.0), 1.0)), 1e-3), ("c.mp4", Some(((film_file.clone(), 0, 0.0), 1.0)), 1.0)] {
            let out = finish(export(movie(name, vec![("Doublage", Sound::Mix(bed))])));
            let v = read(&out, 0);
            assert!(level(&v, 0.2, 1.8) < quiet, "{name}");
            assert!(level(&v, 10.2, 11.8) > 0.3, "{name} {}", level(&v, 10.2, 11.8));
            if name == "b.mkv" {
                assert!((level(&v, 2.2, 7.8) - 0.1414).abs() < 0.02, "la VI commence à 2 s : {}", level(&v, 2.2, 7.8));
                assert!(level(&v, 12.8, 13.8) < 1e-3);
            }
            assert!(crate::probe::probe_video(&out).unwrap().frames > 345);
        }
        // Trois pistes, des sous-titres et un timecode, sans toucher à l'image.
        let own = (film_file.clone(), 0, 0.0);
        let mut m = movie("d.mp4", vec![("Doublage", Sound::Mix(Some(((vi.clone(), 0, 1.0), 0.5)))), ("Son d'origine", Sound::Plain(own.clone())), ("Voix seules", Sound::Mix(None))]);
        m.subtitles = Some("1\r\n00:00:02,000 --> 00:00:04,000\r\nVoilà\r\n\r\n".into());
        m.timecode = Some("01:00:00:00".into());
        let out = finish(export(m));
        let i = crate::probe::probe_video(&out).unwrap();
        assert_eq!((i.audio_tracks.len(), i.timecode.as_deref()), (3, Some("01:00:00:00")));
        assert!((level(&read(&out, 0), 2.2, 7.8) - 0.0707).abs() < 0.01, "VI baissée de moitié");
        assert!(level(&read(&out, 1), 1.0, 13.0) > 0.05 && level(&read(&out, 2), 1.0, 8.0) < 1e-3);
        let subs = command("ffmpeg").args(["-v", "error", "-i"]).arg(&out).args(["-map", "0:s:0", "-f", "srt", "pipe:1"]).output().unwrap();
        assert!(String::from_utf8_lossy(&subs.stdout).replace("\r\n", "\n").contains("00:00:02,000 --> 00:00:04,000\nVoilà"));
        // Un passage : l'image et chaque son partent au même endroit du film.
        let mut m = movie("e.mp4", vec![("Doublage", Sound::Mix(Some(((vi.clone(), 0, 1.0), 1.0)))), ("Son d'origine", Sound::Plain(own))]);
        m.range = Some((7.0, 12.0));
        let out = finish(export(m));
        let i = crate::probe::probe_video(&out).unwrap();
        assert!((124..=126).contains(&i.frames), "{}", i.frames);
        let v = read(&out, 0);
        assert!((level(&v, 0.1, 0.9) - 0.1414).abs() < 0.02 && level(&v, 1.2, 1.8) < 1e-3 && level(&v, 3.2, 4.8) > 0.3, "{} {} {}", level(&v, 0.1, 0.9), level(&v, 1.2, 1.8), level(&v, 3.2, 4.8));
        assert!((i.duration - 5.0).abs() < 0.1);
        // Annulation : rien ne reste.
        let j = export(movie("z.mp4", vec![("Doublage", Sound::Mix(None))]));
        j.cancel();
        assert!(j.done.recv().unwrap().is_err());
        assert!(!d.join("z.mp4").exists() && !d.join("z.tmp.mp4").exists());
        drop(s);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_picture_is_redrawn() {
        if !crate::available() || !can_draw() {
            return;
        }
        let d = std::env::temp_dir().join(format!("rythmeo-movie-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        // Noir pendant 2 s, blanc ensuite.
        let film_file = make(d.join("l'été.mp4"), &["-f", "lavfi", "-i", "color=black:s=640x360:r=25:d=2", "-f", "lavfi", "-i", "color=white:s=640x360:r=25:d=2", "-filter_complex", "[0][1]concat", "-pix_fmt", "yuv420p", "-c:v", "mpeg4"]);
        // Un carré blanc dans le bandeau, une seconde après le début du passage.
        let overlay = "[Script Info]\nScriptType: v4.00+\nPlayResX: 320\nPlayResY: 240\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: B,Arial,20,&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,7,0,0,0,1\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:03.00,B,,0,0,0,,{\\pos(100,190)\\p1}m 0 0 l 40 0 40 40 0 40{\\p0}\n";
        for (name, quality) in [("a.mp4", Quality::Light), ("b.mov", Quality::ProRes)] {
            let out = finish(export(Movie {
                out: d.join(name), film_file: film_file.clone(), film: Film { duration: 4.0, ..film() },
                picture: Some(Picture { size: (320, 180), canvas: (320, 240), at: (0, 0), lead: 0, deinterlace: false, overlay: Some(overlay.into()), timecode: None }),
                size: (640, 360), quality, sounds: Vec::new(), voices: None, subtitles: None, range: Some((1.0, 3.5)), timecode: None, fonts: Vec::new(),
            }));
            let i = crate::probe::probe_video(&out).unwrap();
            assert_eq!((i.width, i.height, i.has_audio), (320, 240, false));
            let at = |p: &[u8], x: usize, y: usize| p[y * 320 + x];
            let (early, late) = (grey(&out, 0.5, 320, 240), grey(&out, 1.5, 320, 240));
            assert!(at(&early, 160, 90) < 40 && at(&early, 120, 210) < 40, "{name}");
            assert!(at(&late, 160, 90) > 210 && at(&late, 120, 210) > 210 && at(&late, 20, 210) < 40, "{name}");
        }
        // Même image en aperçu, sans fichier : film blanc au milieu d'une image haute, réduite de moitié.
        let p = Picture { size: (320, 180), canvas: (320, 480), at: (0, 100), lead: 0, deinterlace: false, overlay: None, timecode: None };
        let (w, h, px) = preview(&film_file, 3.0, &p, &Vec::new(), (1000, 240)).unwrap();
        assert_eq!((w, h), (160, 240));
        let at = |y: usize| px[(y * w + 80) * 4];
        assert!(at(20) < 40 && at(90) > 210 && at(200) < 40, "{} {} {}", at(20), at(90), at(200));
        assert!(preview(&film_file, 60.0, &p, &Vec::new(), (100, 100)).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }

    /// L'image de ce film commence 0,4 s après son fichier : elle passe au blanc quand le son démarre, à 2 s de film.
    #[test]
    fn picture_and_sound_stay_together() {
        if !crate::available() {
            return;
        }
        let d = std::env::temp_dir().join(format!("rythmeo-together-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let film_file = make(d.join("film.mkv"), &["-f", "lavfi", "-i", "aevalsrc='if(gte(t,2.4),0.3*sin(2*PI*500*t),0)':d=6.4", "-itsoffset", "0.4", "-f", "lavfi", "-i", "color=black:s=320x180:r=25:d=2,format=yuv420p[a];color=white:s=320x180:r=25:d=4,format=yuv420p[b];[a][b]concat", "-map", "1:v", "-map", "0:a", "-c:v", "mpeg4", "-c:a", "pcm_s16le"]);
        let start = crate::probe::probe_video(&film_file).unwrap().video_start;
        assert!((start - 0.4).abs() < 0.02, "{start}");
        let vi = make(d.join("vi.wav"), &["-f", "lavfi", "-i", "aevalsrc='if(gte(t,2),0.3*sin(2*PI*500*t),0)':d=6"]);
        for (name, redraw, range, lead) in [("copie.mp4", false, None, 0), ("copie.mkv", false, None, 0), ("passage.mp4", false, Some((1.0, 5.0)), 0), ("dessin.mp4", true, None, 0),
            ("dessin2.mp4", true, Some((1.0, 5.0)), 0), ("decompte.mp4", true, None, 3), ("decompte2.mp4", true, Some((1.0, 5.0)), 3), ("decompte-vi.mp4", true, Some((1.0, 5.0)), 3)] {
            let out = finish(export(Movie {
                out: d.join(name), film_file: film_file.clone(), film: Film { duration: 6.0, ..film() },
                picture: redraw.then_some(Picture { size: (320, 180), canvas: (320, 180), at: (0, 0), lead, deinterlace: false, overlay: None, timecode: None }),
                size: (320, 180), quality: Quality::Good, sounds: vec![("Son d'origine", Sound::Plain(if name.contains("vi") { (vi.clone(), 0, 0.0) } else { (film_file.clone(), 0, start) }))],
                voices: None, subtitles: None, range, timecode: None, fonts: Vec::new(),
            }));
            // Horodatages du fichier : image et son sur la même horloge.
            let o = command("ffmpeg").args(["-hide_banner", "-copyts", "-i"]).arg(&out).args(["-filter_complex", "[0:v]blackdetect=d=0.3:pix_th=0.2[v];[0:a]silencedetect=n=-40dB:d=0.3[a]", "-map", "[v]", "-map", "[a]", "-f", "null", "-"]).stderr(Stdio::piped()).output().unwrap();
            let log = String::from_utf8_lossy(&o.stderr).into_owned();
            let after = |k: &str| log.split(k).nth(1).and_then(|x| x.trim_start().split([' ', '\n', '\r']).next()?.parse::<f64>().ok()).unwrap_or_else(|| panic!("{name} {k} {log}"));
            let (white, sound) = (after("black_end:"), after("silence_end:"));
            assert!((white - sound).abs() < 0.045, "{name} : image {white}, son {sound}");
            if lead > 0 {
                let want = lead as f64 + 2.0 - range.map_or(0.0, |r| r.0);
                assert!((white - want).abs() < 0.06, "{name} : {white} au lieu de {want}");
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
