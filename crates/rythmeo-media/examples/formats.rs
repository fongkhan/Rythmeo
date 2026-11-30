//! Mesure la fiabilité d'un dossier de médias : `cargo run -p rythmeo-media --example formats -- dossier ou fichiers`.
//! Pour chaque vidéo, l'accès aléatoire doit rendre exactement les images de la lecture continue.

use rythmeo_media::{probe, source, video::VideoPlayer};
use std::path::Path;
use std::time::{Duration, Instant};

fn pixel(v: &VideoPlayer, n: i64) -> Option<u8> {
    v.request(n, false);
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(8) {
        if let Some(f) = v.get(n) {
            return Some(f.rgba[(f.width * (f.height / 2) + f.width / 2) * 4]);
        }
        if v.error().is_some() {
            return None;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    None
}

fn check(p: &Path) -> Result<String, String> {
    let info = match probe::probe_video(p) {
        Ok(i) => i,
        Err(e) => return if probe::has_audio(p) { Ok("son seul".into()) } else { Err(e) },
    };
    let t = Instant::now();
    let plan = source::plan(p, &info);
    let how = format!("{plan:?} en {} ms", t.elapsed().as_millis());
    let file = match plan {
        source::Plan::Direct => p.to_path_buf(),
        source::Plan::Proxy(_) => {
            let out = source::proxy_path(&std::env::temp_dir().join("rythmeo-formats"), p);
            let job = source::prepare(p, &info, &out)?;
            loop {
                match job.events.recv().map_err(|e| e.to_string())? {
                    source::Event::Done => break,
                    source::Event::Error(e) => return Err(e),
                    source::Event::Progress(_) => {}
                }
            }
            out
        }
    };
    let p = file.as_path();
    let info = probe::probe_video(p)?;
    let v = VideoPlayer::open(p, 240, false)?;
    let head = format!("{how}, {}x{} {:.3} i/s, {} images, affiché {}x{}", info.width, info.height, info.fps(), info.frames, v.width, v.height);
    let n = v.frames().unwrap_or(1).clamp(1, 96);
    let seq: Vec<Option<u8>> = (0..n).map(|i| pixel(&v, i)).collect();
    if let Some(i) = seq.iter().position(Option::is_none) {
        return Err(format!("{head} : image {i} illisible"));
    }
    let seq: Vec<u8> = seq.into_iter().flatten().collect();
    // Luminance attendue : croissante (le tramage d'un GIF la perturbe un peu).
    let order = seq.windows(2).filter(|w| w[1] < w[0]).count();
    if order > n as usize / 4 {
        return Err(format!("{head} : {order} images dans le désordre"));
    }
    // Échantillons de `mkformats.py` : l'image n a une luminance de 20 + 2n. Écart moyen, en images.
    let drift = seq.iter().enumerate().map(|(i, v)| (*v as f64 - 20.0) / 2.0 - i as f64).sum::<f64>() / seq.len() as f64;
    let head = format!("{head}, écart {drift:+.2}");
    let mut bad = Vec::new();
    for i in [n - 1, 0, n / 2, n / 2 - 1, n / 3, 7, n * 3 / 4].into_iter().filter(|i| (0..n).contains(i)) {
        let v = VideoPlayer::open(p, 240, false)?;
        let got = pixel(&v, i);
        if got.is_none_or(|g| g.abs_diff(seq[i as usize]) > 1) {
            bad.push(format!("{i}: {got:?} au lieu de {}", seq[i as usize]));
        }
    }
    if bad.is_empty() { Ok(head) } else { Err(format!("{head} : accès faux {}", bad.join(", "))) }
}

fn main() {
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    for a in std::env::args_os().skip(1).map(std::path::PathBuf::from) {
        if a.is_dir() {
            files.extend(std::fs::read_dir(a).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_file()));
        } else {
            files.push(a);
        }
    }
    files.sort();
    let mut failed = 0;
    for p in &files {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        match check(p) {
            Ok(m) => println!("ok     {name:24} {m}"),
            Err(m) => {
                failed += 1;
                println!("ECHEC  {name:24} {m}");
            }
        }
    }
    println!("{} fichiers, {failed} échecs", files.len());
}
