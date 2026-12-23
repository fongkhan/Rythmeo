//! Tests de bout en bout avec FFmpeg ; ignorés si FFmpeg est absent.

use rythmeo_media::{probe, shots, video::VideoPlayer};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

/// Vidéo de 100 images dont le gris vaut 2 × numéro d'image, sauf un plan noir → blanc optionnel.
fn make(name: &str, lum: &str, extra: &[&str]) -> Option<PathBuf> {
    if !rythmeo_media::available() {
        eprintln!("FFmpeg absent : test ignoré");
        return None;
    }
    let p = std::env::temp_dir().join(format!("rythmeo-test-{}-{name}", std::process::id()));
    let st = Command::new(rythmeo_media::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("color=black:s=64x64:r=25:d=4,format=gray,geq=lum='{lum}'")])
        .args(extra).args(["-pix_fmt", "yuv420p", "-c:v", "mpeg4", "-g", "50", "-q:v", "1"]).arg(&p).status().unwrap();
    assert!(st.success());
    Some(p)
}

/// Comme `make`, en choisissant entièrement l'encodage.
fn make_raw(name: &str, lum: &str, args: &[&str]) -> Option<PathBuf> {
    if !rythmeo_media::available() {
        return None;
    }
    let p = std::env::temp_dir().join(format!("rythmeo-raw-{}-{name}", std::process::id()));
    let pix: &[&str] = if args.contains(&"-pix_fmt") { &[] } else { &["-pix_fmt", "yuv420p"] };
    let st = Command::new(rythmeo_media::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("color=black:s=64x64:r=25:d=4,format=gray,geq=lum='{lum}'")])
        .args(args).args(pix).arg(&p).status().unwrap();
    assert!(st.success(), "{name}");
    Some(p)
}

fn wait(v: &VideoPlayer, n: i64, backward: bool) -> u8 {
    v.request(n, backward);
    let t = Instant::now();
    loop {
        if let Some(f) = v.get(n) {
            return f.rgba[(f.width * (f.height / 2) + f.width / 2) * 4];
        }
        assert!(t.elapsed() < Duration::from_secs(20), "image {n} jamais reçue : {:?}", v.error());
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn seeks_are_frame_accurate() {
    let Some(p) = make("a.mp4", "20+2*N", &["-timecode", "01:00:00:00"]) else { return };
    let v = VideoPlayer::open(&p, 540, false).unwrap();
    assert_eq!(v.info.frames, 100);
    assert_eq!(v.info.start_frame(Default::default()), 90000);
    // Les luminances sont croissantes : chaque image doit donner une valeur unique et ordonnée.
    let seq: Vec<u8> = (0..100).map(|n| wait(&v, n, false)).collect();
    assert!(seq.windows(2).all(|w| w[0] < w[1]), "{seq:?}");
    // Accès aléatoires, nouvelle instance à chaque fois pour vider le cache.
    for n in [99, 0, 51, 50, 49, 7, 73] {
        let v = VideoPlayer::open(&p, 540, false).unwrap();
        assert_eq!(wait(&v, n, false), seq[n as usize], "image {n}");
    }
    let v = VideoPlayer::open(&p, 540, false).unwrap();
    for n in (0..100).rev() {
        assert_eq!(wait(&v, n, true), seq[n as usize], "lecture arrière, image {n}");
    }
    // Hors limites : dernière image, sans blocage.
    assert_eq!(wait(&v, 5000, false), seq[99]);
    let _ = std::fs::remove_file(p);
}

#[test]
fn detects_a_cut() {
    let Some(p) = make("b.mp4", "if(lt(N,40),30,220)", &[]) else { return };
    let info = probe::probe_video(&p).unwrap();
    let job = shots::detect(&p, info.fps(), 200).unwrap();
    let mut cuts = Vec::new();
    for e in job.events.iter() {
        match e {
            shots::Event::Shot(n) => cuts.push(n),
            shots::Event::Error(e) => panic!("{e}"),
            shots::Event::Done => break,
            shots::Event::Progress(_) => {}
        }
    }
    assert_eq!(cuts, [40]);
    let _ = std::fs::remove_file(p);
}

#[test]
fn missing_file_is_an_error() {
    assert!(probe::probe_video(&PathBuf::from("inexistant.mov")).is_err());
}

/// Formats variés, codecs présents dans toutes les versions de FFmpeg : chaque image demandée doit être la bonne.
#[test]
fn any_format_is_frame_accurate() {
    use rythmeo_media::source::{self, Event, Plan};
    let cache = std::env::temp_dir().join(format!("rythmeo-formats-{}", std::process::id()));
    let cases: &[(&str, &[&str], bool)] = &[
        ("m.avi", &["-c:v", "mjpeg", "-q:v", "2", "-pix_fmt", "yuvj420p"], true),
        ("x.avi", &["-c:v", "mpeg4", "-q:v", "2", "-bf", "2"], false),
        ("t.ts", &["-c:v", "mpeg2video", "-q:v", "2"], false),
        ("v.vob", &["-c:v", "mpeg2video", "-q:v", "2", "-f", "vob"], false),
        ("r.m2v", &["-c:v", "mpeg2video", "-q:v", "2"], false),
        ("f.mkv", &["-c:v", "ffv1"], true),
        ("g.mkv", &["-vf", "select='not(gt(n,40)*eq(mod(n,3),1))'", rythmeo_media::fps_mode(), "vfr", "-c:v", "ffv1"], false),
    ];
    for (name, args, direct) in cases {
        let Some(p) = make_raw(name, "20+2*N", args) else { return };
        let info = probe::probe_video(&p).unwrap();
        let plan = source::plan(&p, &info);
        assert_eq!(plan == Plan::Direct, *direct, "{name} : {plan:?}");
        let file = if plan == Plan::Direct {
            p.clone()
        } else {
            let out = source::proxy_path(&cache, &p);
            let job = source::prepare(&p, &info, &out).unwrap();
            loop {
                match job.events.recv().unwrap() {
                    Event::Done => break,
                    Event::Error(e) => panic!("{name} : {e}"),
                    Event::Progress(_) => {}
                }
            }
            out
        };
        for n in [95, 3, 50, 51, 12, 77] {
            let v = VideoPlayer::open(&file, 64, false).unwrap();
            let got = wait(&v, n, false) as i32;
            // Une image de tolérance en cadence variable : les images retirées n'existent plus.
            let full = 20 + 2 * n as i32;
            assert!((got - full).abs() <= if name.starts_with('g') { 3 } else { 1 }, "{name} image {n} : {got} au lieu de {full}");
        }
        let _ = std::fs::remove_file(p);
    }
    let _ = std::fs::remove_dir_all(cache);
}

/// Annuler une conversion l'arrête et ne laisse rien derrière.
#[test]
fn cancelled_preparation_leaves_nothing() {
    use rythmeo_media::source;
    let Some(p) = make_raw("long.ts", "20+mod(N,200)", &["-c:v", "mpeg2video", "-q:v", "2"]) else { return };
    let cache = std::env::temp_dir().join(format!("rythmeo-annule-{}", std::process::id()));
    let out = source::proxy_path(&cache, &p);
    drop(source::prepare(&p, &probe::probe_video(&p).unwrap(), &out).unwrap());
    std::thread::sleep(Duration::from_millis(800));
    assert!(!out.exists());
    assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(cache);
    let _ = std::fs::remove_file(p);
}

/// Deux montages compressés autrement : les scènes se retrouvent, à moins d'une image près.
#[test]
fn a_new_cut_is_found_in_compressed_files() {
    use rythmeo_media::{conform::scenes, wave::Wave};
    if !rythmeo_media::available() {
        return;
    }
    // Des bruits de force et de durée variées, comme des répliques.
    let mut x = 77u32;
    let mut next = || {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        x >> 8
    };
    let mut sound: Vec<i16> = Vec::new();
    while sound.len() < 90 * 8000 {
        let (gain, len) = ((next() % 100) as f32 / 100.0, 800 + next() as usize % 5000);
        sound.extend((0..len).map(|_| ((next() % 40000) as f32 - 20000.0) * gain).map(|v| v as i16));
    }
    sound.truncate(90 * 8000);
    let part = |a: usize, b: usize| &sound[a * 8000..b * 8000];
    let save = |name: &str, s: &[i16], codec: &[&str]| {
        let raw = std::env::temp_dir().join(format!("rythmeo-montage-{}-{name}.raw", std::process::id()));
        std::fs::write(&raw, s.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        let p = raw.with_extension("mka");
        let ok = Command::new(rythmeo_media::tool("ffmpeg")).args(["-v", "error", "-y", "-f", "s16le", "-ar", "8000", "-ac", "1", "-i"]).arg(&raw).args(codec).arg(&p).status().unwrap();
        assert!(ok.success());
        let w = Wave::start(&p, 0).unwrap();
        let t = Instant::now();
        while !w.done() && t.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let v = w.peaks();
        let _ = (std::fs::remove_file(&raw), std::fs::remove_file(&p));
        v
    };
    let old = save("ancien", &sound, &["-c:a", "pcm_s16le"]);
    // 30..42 coupé, trois secondes de silence au début, et un son un peu plus faible.
    let new = save("nouveau", &[&vec![0; 3 * 8000][..], part(0, 30), part(42, 90)].concat(), &["-af", "volume=0.7", "-c:a", "aac", "-b:a", "64k", "-ar", "48000"]);
    let s = scenes(&old, &new);
    assert_eq!(s.len(), 2, "{s:?}");
    assert!((s[0].to - 30.0).abs() < 0.4 && (s[1].from - 42.0).abs() < 0.4, "{s:?}");
    // Le codec AAC ajoute un petit retard, commun à tout le fichier.
    let (a, b) = (s[0].at - s[0].from - 3.0, s[1].at - s[1].from + 9.0);
    assert!(a.abs() < 0.04 && b.abs() < 0.04, "{a} {b}");
}
