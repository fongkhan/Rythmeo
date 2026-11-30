//! Scénarios joués dans la vraie interface (sans fenêtre), avec FFmpeg si présent.
//! `RYTHMEO_SHOTS=dossier` enregistre des captures.

use crate::app::App;
use crate::command::Cmd;
use rythmeo_core::{detx, SignKind};
use eframe::egui::{Context, Event, Key, Modifiers, Vec2};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

type H = Harness<'static, App>;

fn dir() -> PathBuf {
    static D: OnceLock<PathBuf> = OnceLock::new();
    D.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("rythmeo-ui-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::env::set_var("RYTHMEO_DATA", d.join("data"));
        d
    }).clone()
}

fn harness(file: Option<PathBuf>) -> H {
    dir();
    let mut h = Harness::builder().with_size(Vec2::new(1360.0, 860.0)).with_max_steps(4).build_eframe(move |cc| App::new(cc, file));
    for _ in 0..4 {
        h.step();
    }
    settle(&mut h);
    h.state_mut().settings.ask_role = false;
    h
}

fn key(h: &mut H, key: Key, m: Modifiers) {
    h.state_mut().keys.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: m });
    h.step();
}

fn text(h: &mut H, t: &str) {
    for c in t.chars() {
        h.state_mut().keys.push(Event::Text(c.to_string()));
    }
    h.step();
}

fn shot(h: &mut H, name: &str) {
    if let Ok(d) = std::env::var("RYTHMEO_SHOTS") {
        h.step();
        h.render().expect("rendu").save(Path::new(&d).join(format!("{name}.png"))).unwrap();
    }
}

/// Film d'essai de 300 images à 25 i/s, avec son et timecode 01:00:00:00.
fn video() -> Option<PathBuf> {
    static V: OnceLock<Option<PathBuf>> = OnceLock::new();
    V.get_or_init(|| {
        if !rythmeo_media::available() {
            return None;
        }
        let p = dir().join("film.mp4");
        let ok = std::process::Command::new(rythmeo_media::tool("ffmpeg"))
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=1280x720:r=25:d=12"])
            .args(["-f", "lavfi", "-i", "sine=f=330:d=12", "-timecode", "01:00:00:00"])
            .args(["-pix_fmt", "yuv420p", "-c:v", "mpeg4", "-c:a", "aac"]).arg(&p).status().unwrap();
        assert!(ok.success());
        Some(p)
    }).clone()
}

fn wait_video(h: &mut H) {
    let t = Instant::now();
    while h.state().video_pending() {
        assert!(t.elapsed() < Duration::from_secs(20), "vidéo jamais décodée");
        std::thread::sleep(Duration::from_millis(5));
        h.step();
    }
    h.step();
}

/// Ouvre un média et attend la fin de son examen.
fn open_media(h: &mut H, p: &Path) {
    h.state_mut().set_video(p, true);
    settle(h);
}

fn settle(h: &mut H) {
    let t = Instant::now();
    while h.state().opening() {
        assert!(t.elapsed() < Duration::from_secs(20), "média jamais examiné");
        std::thread::sleep(Duration::from_millis(5));
        h.step();
    }
}

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

/// Le parcours complet d'une détection, au clavier.
#[test]
fn detection_session() {
    let mut h = harness(None);
    if let Some(v) = video() {
        open_media(&mut h, &v);
        assert_eq!(h.state().doc.header.timestamp, 90000, "timecode de la vidéo adopté");
        wait_video(&mut h);
    } else {
        h.state_mut().goto(90000);
    }
    text(&mut h, "0");
    let role = h.state_mut().doc.add_role("Zoé").unwrap();
    let bob = h.state_mut().doc.add_role("Bob").unwrap();
    for _ in 0..10 {
        key(&mut h, Key::ArrowRight, Modifiers::ALT);
    }
    assert_eq!(h.state().transport.frame(), 90010);
    text(&mut h, "2");
    key(&mut h, Key::Enter, Modifiers::NONE);
    text(&mut h, "Bonjour à tous");
    key(&mut h, Key::Home, Modifiers::NONE);
    text(&mut h, "Eh, ");
    key(&mut h, Key::Delete, Modifiers::NONE);
    text(&mut h, "b");
    shot(&mut h, "edition");
    key(&mut h, Key::Enter, Modifiers::NONE);
    assert!(h.state().editing.is_none());
    assert_eq!(h.state().doc.lines[0].text, "Eh, bonjour à tous");
    for (f, k) in [(90030, "4"), (90040, "8"), (90060, "3")] {
        h.state_mut().goto(f);
        text(&mut h, k);
    }
    h.state_mut().goto(90030);
    key(&mut h, Key::ArrowRight, Modifiers { alt: true, ..CTRL });
    let l = h.state().doc.lines[0].clone();
    assert_eq!(l.signs.iter().map(|s| s.kind).collect::<Vec<_>>(), [SignKind::InOpen, SignKind::Mpb, SignKind::O, SignKind::OutOpen]);
    assert!(l.signs[1].anchor.is_some(), "signe accroché");
    h.state_mut().run(Cmd::SetRole(Some(role)), &Context::default());

    // Réaction sur la piste 2, voix off, copie vers la piste 3.
    key(&mut h, Key::F6, Modifiers::NONE);
    text(&mut h, "i");
    h.state_mut().goto(90050);
    text(&mut h, "i");
    h.state_mut().goto(90040);
    key(&mut h, Key::U, CTRL);
    h.state_mut().run(Cmd::SetRole(Some(bob)), &Context::default());
    let r = h.state().doc.lines.iter().find(|l| l.track == 1).unwrap().clone();
    assert!(r.reac && r.off && r.text == "(rire)" && !r.is_open());
    h.state_mut().keys.push(Event::Copy);
    h.step();
    key(&mut h, Key::F7, Modifiers::NONE);
    h.state_mut().goto(90080);
    h.state_mut().keys.push(Event::Paste("(rire)".into()));
    h.step();
    assert_eq!(h.state().doc.lines.iter().filter(|l| l.track == 2).count(), 1);
    h.state_mut().goto(90100);
    text(&mut h, "1");
    h.state_mut().goto(90045);
    wait_video(&mut h);
    shot(&mut h, "detection");

    // Annuler / rétablir.
    let full = h.state().doc.clone();
    key(&mut h, Key::Z, CTRL);
    assert!(h.state().doc.shots.is_empty());
    key(&mut h, Key::Y, CTRL);
    assert_eq!(h.state().doc, full);

    // Enregistrer, relire, rouvrir.
    let p = dir().join("essai.detx");
    h.state_mut().path = Some(p.clone());
    h.state_mut().save(false);
    assert!(!h.state().dirty);
    let back = detx::load(&std::fs::read_to_string(&p).unwrap(), None).unwrap();
    assert_eq!(back.lines, h.state().doc.lines);
    let h2 = harness(Some(p));
    assert_eq!(h2.state().doc.lines, back.lines);
    assert_eq!(h2.state().transport.frame(), 90045, "dernière position rétablie");
    assert_eq!(h2.state().video.is_some(), video().is_some(), "vidéo liée rouverte");
}

#[test]
fn playback_advances_and_stops() {
    let Some(v) = video() else { return };
    let mut h = harness(None);
    open_media(&mut h, &v);
    wait_video(&mut h);
    key(&mut h, Key::Space, Modifiers::NONE);
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(2500) {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    let f = h.state().transport.frame() - 90000;
    assert!((25..=63).contains(&f), "après 2,5 s : {f} images");
    key(&mut h, Key::Space, Modifiers::NONE);
    assert!(!h.state().transport.playing());
    // Fin de film : arrêt sur la dernière image.
    h.state_mut().goto(90296);
    h.state_mut().play(1.0);
    let t = Instant::now();
    while h.state().transport.playing() {
        assert!(t.elapsed() < Duration::from_secs(6));
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(h.state().transport.frame(), 90299);
    // Lecture arrière.
    h.state_mut().play(-1.0);
    std::thread::sleep(Duration::from_millis(400));
    h.step();
    assert!(h.state().transport.frame() < 90299);
}

#[test]
fn every_dialog_opens() {
    let mut h = harness(None);
    h.state_mut().doc.add_role("Zoé").unwrap();
    text(&mut h, "2");
    let ctx = h.ctx.clone();
    for (c, name) in [
        (Cmd::Goto, "goto"), (Cmd::Find, "find"), (Cmd::Replace, "replace"), (Cmd::Roles, "roles"), (Cmd::Properties, "props"), (Cmd::ExportScript, "export"),
        (Cmd::Shift, "shift"), (Cmd::Prefs, "prefs"), (Cmd::Verify, "verify"), (Cmd::Stats, "stats"), (Cmd::Shortcuts, "shortcuts"), (Cmd::About, "about"), (Cmd::Tablets, "tablettes"),
        (Cmd::Mark, "mark"), (Cmd::DeleteMark, "marks"), (Cmd::Timestamp, "timestamp"),
    ] {
        h.state_mut().run(c, &ctx);
        assert!(h.state().dialog.is_some(), "{name}");
        for _ in 0..6 {
            h.step();
        }
        shot(&mut h, &format!("dlg-{name}"));
        h.state_mut().dialog = None;
        h.step();
    }
}

#[test]
fn themes_and_views() {
    let mut h = harness(None);
    h.state_mut().settings.dark = false;
    text(&mut h, "2");
    for c in [Cmd::ToggleText, Cmd::ToggleGrid, Cmd::Zoom(1.25), Cmd::Zoom(0.01)] {
        let ctx = h.ctx.clone();
        h.state_mut().run(c, &ctx);
        h.step();
    }
    shot(&mut h, "clair");
}

/// Ouvre un vrai projet : `RYTHMEO_SAMPLE=fichier.detx` (vidéo exclue, rien n'est écrit).
#[test]
fn real_project() {
    let Ok(f) = std::env::var("RYTHMEO_SAMPLE") else { return };
    let text = detx::decode(&std::fs::read(f).unwrap());
    let mut doc = detx::load(&text, None).unwrap();
    doc.header.video.clear();
    let p = dir().join("projet.detx");
    std::fs::write(&p, detx::store(&doc, "test")).unwrap();
    let mut h = harness(Some(p));
    assert_eq!(h.state().doc.lines, doc.lines);
    let ctx = h.ctx.clone();
    let t = Instant::now();
    for i in 0..60 {
        h.state_mut().run(Cmd::Line(1), &ctx);
        h.step();
        if i == 5 || i == 40 {
            shot(&mut h, &format!("projet-{i}"));
        }
    }
    eprintln!("{:.1} ms par image", t.elapsed().as_secs_f64() * 1000.0 / 60.0);
    h.state_mut().run(Cmd::Roles, &ctx);
    if let Some(crate::dialogs::Dialog::Roles { sel, .. }) = &mut h.state_mut().dialog {
        *sel = doc.roles.iter().find(|r| r.image.is_some()).map(|r| r.id.clone());
    }
    for _ in 0..6 {
        h.step();
    }
    shot(&mut h, "projet-roles");
}

/// Vidéo à 23,976 i/s : le document reste à 25 i/s et rien n'est perdu.
#[test]
fn film_rate_video_keeps_document_at_25() {
    if !rythmeo_media::available() {
        return;
    }
    let p = dir().join("film23.mp4");
    let ok = std::process::Command::new(rythmeo_media::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=320x240:r=24000/1001:d=10", "-pix_fmt", "yuv420p", "-c:v", "mpeg4"]).arg(&p).status().unwrap();
    assert!(ok.success());
    let mut doc = rythmeo_core::Document::new();
    doc.header.video = p.display().to_string();
    doc.add_sign(0, 24, SignKind::InOpen).unwrap();
    doc.add_sign(0, 49, SignKind::OutOpen).unwrap();
    let f = dir().join("film23.detx");
    std::fs::write(&f, detx::store(&doc, "test")).unwrap();
    let mut h = harness(Some(f));
    assert_eq!((h.state().doc.rate, &h.state().doc.lines), (doc.rate, &doc.lines));
    h.state_mut().goto(125);
    assert_eq!(h.state().video_index(125.0), 119, "5 secondes = image 119 à 23,976 i/s");
    wait_video(&mut h);
    h.state_mut().goto(247);
    h.state_mut().play(1.0);
    let t = Instant::now();
    while h.state().transport.playing() {
        assert!(t.elapsed() < Duration::from_secs(5));
        h.step();
    }
    let f = h.state().transport.frame();
    assert_eq!(h.state().video_index(f as f64), h.state().video.as_ref().unwrap().info.frames - 1);
}

/// Le chemin réel : événements bruts de la fenêtre, sans indication de répétition.
#[test]
fn raw_key_repeat_is_detected() {
    use eframe::App as _;
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let key = |pressed| Event::Key { key: Key::R, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    let send = |h: &mut H, events: Vec<Event>| {
        let mut raw = eframe::egui::RawInput { events, ..Default::default() };
        h.state_mut().raw_input_hook(&ctx, &mut raw);
        h.step();
        raw.events.len()
    };
    h.state_mut().goto(100);
    for f in 0..20 {
        h.state_mut().transport.seek(100.0 + 3.0 * f as f64);
        send(&mut h, vec![key(true), Event::Text("r".into())]);
    }
    assert_eq!(h.state().doc.lines.len(), 1, "une touche maintenue ne crée qu'une réaction");
    h.state_mut().settings.ask_role = true;
    send(&mut h, vec![key(false)]);
    assert!(h.state().doc.lines[0].out().is_some());
    assert!(h.state().dialog.is_some());
    // Touche maintenue à l'ouverture d'une boîte : ignorée jusqu'au relâchement.
    h.state_mut().dialog = None;
    h.state_mut().goto(400);
    let enter = |pressed| Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    send(&mut h, vec![enter(true)]);
    assert!(h.state().dialog.is_some());
    assert_eq!(send(&mut h, vec![enter(true)]), 0);
    send(&mut h, vec![enter(false)]);
    assert_eq!(send(&mut h, vec![enter(true)]), 1);
}

fn release(h: &mut H, key: Key) {
    h.state_mut().keys.push(Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE });
    h.step();
}

fn press(h: &mut H, key: Key, t: &str) {
    h.state_mut().keys.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    h.state_mut().keys.push(Event::Text(t.into()));
    h.step();
}

/// Maintenir une réaction pendant la lecture, relâcher, choisir le rôle.
#[test]
fn held_reaction_then_role() {
    let mut h = harness(None);
    h.state_mut().settings.ask_role = true;
    let zoe = h.state_mut().doc.add_role("Zoé").unwrap();
    h.state_mut().goto(1000);
    h.state_mut().play(1.0);
    press(&mut h, Key::R, "r");
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(1300) {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(h.state().transport.playing());
    release(&mut h, Key::R);
    assert!(!h.state().transport.playing(), "relâcher met en pause");
    let l = h.state().doc.lines[0].clone();
    assert!(l.text.starts_with("(réac__") && l.text.ends_with(')'), "{}", l.text);
    assert_eq!(l.out(), Some(h.state().transport.frame()));
    assert!(matches!(&h.state().dialog, Some(crate::dialogs::Dialog::Roles { .. })));
    for _ in 0..4 {
        h.step();
    }
    shot(&mut h, "role-demande");
    h.press_key(Key::Z);
    h.input_mut().events.push(Event::Text("z".into()));
    h.step();
    h.press_key(Key::Enter);
    h.step();
    h.step();
    assert!(h.state().dialog.is_none());
    assert_eq!(h.state().doc.lines[0].role, Some(zoe.clone()));

    // Échap sur le rôle d'une nouvelle phrase la supprime ; le dernier rôle est proposé.
    h.state_mut().goto(2000);
    text(&mut h, "2");
    assert!(matches!(&h.state().dialog, Some(crate::dialogs::Dialog::Roles { sel, .. }) if *sel == Some(zoe)));
    h.press_key(Key::Escape);
    h.step();
    h.step();
    assert_eq!(h.state().doc.lines.len(), 1);
}

/// Entrée ouvre, puis termine la phrase ; V, B, N et « , » ne jouent que maintenus.
#[test]
fn enter_flow_and_held_shuttle() {
    let mut h = harness(None);
    h.state_mut().goto(500);
    key(&mut h, Key::Enter, Modifiers::NONE);
    text(&mut h, "Oui");
    h.state_mut().transport.seek(520.0);
    key(&mut h, Key::Enter, Modifiers::NONE);
    let l = &h.state().doc.lines[0];
    assert_eq!((l.text.as_str(), l.out()), ("Oui", Some(520)));
    press(&mut h, Key::N, "n");
    assert_eq!(h.state().transport.rate, 0.25);
    release(&mut h, Key::N);
    assert!(!h.state().transport.playing());
}

#[test]
fn delete_order_timestamp_and_live_shift() {
    let mut h = harness(None);
    h.state_mut().goto(1000);
    text(&mut h, "2");
    text(&mut h, "01");
    text(&mut h, "0");
    assert_eq!(h.state().doc.loops.len(), 1, "0 n'est pas une bascule");
    key(&mut h, Key::Delete, Modifiers::NONE);
    assert!(h.state().doc.loops.is_empty() && h.state().doc.shots.len() == 1);
    key(&mut h, Key::Delete, Modifiers::NONE);
    assert!(h.state().doc.shots.is_empty() && h.state().doc.lines.len() == 1);
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::Shift, &ctx);
    let before = h.state().doc.clone();
    if let Some(crate::dialogs::Dialog::Shift { tc, .. }) = &mut h.state_mut().dialog {
        *tc = "00:00:01:00".into();
    }
    h.step();
    h.press_key(Key::Escape);
    h.step();
    h.step();
    assert_eq!(h.state().doc, before, "annuler rétablit tout");
    assert!(h.state().dialog.is_none());
}

fn generate(name: &str, args: &[&str]) -> Option<PathBuf> {
    if !rythmeo_media::available() {
        return None;
    }
    let p = dir().join(name);
    // `-strict -2` : sans libopus, FFmpeg n'a qu'un encodeur Opus expérimental.
    let ok = std::process::Command::new(rythmeo_media::tool("ffmpeg")).args(["-v", "error", "-y"]).args(args).args(["-strict", "-2"]).arg(&p).status().unwrap();
    assert!(ok.success(), "{name}");
    Some(p)
}

fn wait_dialog(h: &mut H) {
    let t = Instant::now();
    while h.state().dialog.is_some() {
        assert!(t.elapsed() < Duration::from_secs(30), "préparation sans fin");
        std::thread::sleep(Duration::from_millis(10));
        h.step();
    }
}

const PICTURE: [&str; 4] = ["-f", "lavfi", "-i", "testsrc2=s=320x240:r=25:d=6"];

/// Un flux sans index passe par une copie de travail, une seule fois, et garde son chemin d'origine.
#[test]
fn difficult_video_is_prepared_once() {
    let Some(p) = generate("flux.ts", &[&PICTURE[..], &["-f", "lavfi", "-i", "sine=d=6", "-c:v", "mpeg2video", "-c:a", "mp2"]].concat()) else { return };
    let mut h = harness(None);
    open_media(&mut h, &p);
    assert!(matches!(h.state().dialog, Some(crate::dialogs::Dialog::Preparing { .. })));
    h.step();
    shot(&mut h, "preparation");
    wait_dialog(&mut h);
    let v = h.state().video.as_ref().expect("vidéo ouverte");
    assert!(v.source == p && v.path != p && v.info.has_audio);
    assert_eq!(h.state().doc.header.video, p.display().to_string());
    h.state_mut().goto(100);
    wait_video(&mut h);
    let mut h2 = harness(None);
    open_media(&mut h2, &p);
    assert!(h2.state().dialog.is_none() && h2.state().video.is_some(), "la copie est réutilisée");
    let ctx = h2.ctx.clone();
    h2.state_mut().run(Cmd::Play(1.0), &ctx);
    h2.step();
    assert!(h2.state().transport.playing());
}

#[test]
fn sound_only_tracks_and_rotation() {
    let Some(wav) = generate("voix.opus", &["-f", "lavfi", "-i", "sine=d=2"]) else { return };
    let mut h = harness(None);
    open_media(&mut h, &wav);
    assert!(h.state().video.is_none() && h.state().vi && h.state().audio_file.as_deref() == Some(wav.as_path()));

    let two = generate("pistes.mkv", &[&PICTURE[..], &["-f", "lavfi", "-i", "sine=f=300:d=6", "-f", "lavfi", "-i", "sine=f=900:d=6", "-map", "0", "-map", "1", "-map", "2",
        "-c:v", "ffv1", "-c:a", "flac", "-metadata:s:a:0", "language=jpn", "-metadata:s:a:1", "language=fre"]].concat()).unwrap();
    open_media(&mut h, &two);
    let tracks = h.state().video.as_ref().unwrap().info.audio_tracks.clone();
    assert!(tracks.len() == 2 && tracks[1].contains("fre"), "{tracks:?}");
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::AudioTrack(1), &ctx);
    assert!(h.state().audio_track == 1 && !h.state().vi);

    let flat = generate("plat.mp4", &[&PICTURE[..], &["-c:v", "mpeg4"]].concat()).unwrap();
    let turned = generate("tourne.mp4", &["-display_rotation", "90", "-i", flat.to_str().unwrap(), "-c", "copy"]).unwrap();
    open_media(&mut h, &turned);
    let v = h.state().video.as_ref().unwrap();
    assert_eq!((v.info.width, v.info.height, v.width, v.height), (240, 320, 240, 320));
}

/// Mesures sur un projet de long métrage : `cargo test --release -p rythmeo-app bench -- --ignored --nocapture`.
#[test]
#[ignore]
fn bench_feature_film() {
    use rythmeo_core::{Line, Sign};
    let mut doc = rythmeo_core::Document::new();
    let photo = "A".repeat(12_000);
    let roles: Vec<String> = (0..30).map(|i| doc.add_role(&format!("Rôle {i}")).unwrap()).collect();
    doc.roles.iter_mut().for_each(|r| r.image = Some(photo.clone()));
    for i in 0..3000i64 {
        let f = i * 45;
        let text = format!("Voici la réplique numéro {i}, assez longue pour être réaliste.");
        let n = text.chars().count();
        doc.lines.push(Line { role: Some(roles[(i % 30) as usize].clone()), track: (i % 4) as u8, text, signs: vec![
            Sign { frame: f, kind: SignKind::InOpen, anchor: Some(0) },
            Sign { frame: f + 20, kind: SignKind::Mpb, anchor: Some(n / 2) },
            Sign { frame: f + 60, kind: SignKind::OutOpen, anchor: Some(n) },
        ], ..Default::default() });
    }
    doc.loops = (0..150).map(|i| rythmeo_core::Loop { frame: i * 900, number: 0 }).collect();
    doc.shots = (0..1800).map(|i| i * 75 + 7).collect();
    doc.sort();
    let time = |name: &str, n: u32, f: &mut dyn FnMut()| {
        let t = Instant::now();
        for _ in 0..n {
            f();
        }
        eprintln!("{name:32} {:8.3} ms", t.elapsed().as_secs_f64() * 1000.0 / n as f64);
    };
    let mut h = harness(None);
    h.state_mut().doc = doc.clone();
    let xml = detx::store(&doc, "x");
    eprintln!("DetX : {} Ko", xml.len() / 1024);
    time("clone du document", 50, &mut || drop(std::hint::black_box(doc.clone())));
    time("écriture DetX", 10, &mut || drop(std::hint::black_box(detx::store(&doc, "x"))));
    time("lecture DetX", 10, &mut || drop(std::hint::black_box(detx::load(&xml, None).unwrap())));
    let mut pos = 60_000.0;
    time("une image affichée (défilement)", 200, &mut || {
        pos += 0.4;
        h.state_mut().transport.seek(pos);
        h.step();
    });
    time("une image affichée (immobile)", 200, &mut || h.step());
    let mut f = 70_000;
    time("une édition (voix off)", 100, &mut || {
        f += 45;
        h.state_mut().goto(f);
        h.state_mut().edit(|d| {
            let i = d.lines.iter().position(|l| l.start() >= f).unwrap();
            d.lines[i].off ^= true;
            Ok(())
        });
    });
    time("changement de plan ajouté", 100, &mut || {
        f += 45;
        h.state_mut().edit(|d| d.add_shot(f));
    });
    h.state_mut().goto(60_000);
    h.state_mut().track = 1;
    let i = h.state().doc.lines.iter().position(|l| l.start() > 60_000).unwrap();
    h.state_mut().enter_edit(i);
    time("un caractère tapé", 100, &mut || text(&mut h, "a"));
    let img = vec![90u8; 1920 * 1080 * 4];
    time("texture 1080p, conversion", 20, &mut || drop(std::hint::black_box(crate::views::opaque(&img))));
    let mut history = rythmeo_core::edit::History::default();
    history.push(doc.clone());
    time("mise en historique", 50, &mut || {
        doc.lines[7].off ^= true;
        history.push(doc.clone());
    });
}

/// Le son d'une vidéo donne une forme d'onde, calée et masquable.
#[test]
fn waveform_follows_the_sound() {
    let Some(p) = generate("onde.mkv", &[&PICTURE[..], &["-f", "lavfi", "-i", "aevalsrc='if(between(t,2,4),0.8*sin(440*2*PI*t),0)':d=6", "-c:v", "ffv1", "-c:a", "flac"]].concat()) else { return };
    let mut h = harness(None);
    open_media(&mut h, &p);
    let t = Instant::now();
    while !h.state().wave.as_ref().is_some_and(|w| w.done()) {
        assert!(t.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
        h.step();
    }
    // Hors des bords du son, que le filtrage étale d'un centième de seconde.
    let at = |h: &H, a: f64, b: f64| h.state().wave.as_ref().unwrap().slices(a, b, 1)[0];
    let s = [at(&h, 0.0, 1.9), at(&h, 2.1, 3.9), at(&h, 4.1, 6.0)];
    assert!(s[0] < 0.1 && s[1] > 0.8 && s[2] < 0.1, "{s:?}");
    h.state_mut().goto(75);
    wait_video(&mut h);
    text(&mut h, "2");
    shot(&mut h, "onde");
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::ToggleWave, &ctx);
    h.step();
    assert!(h.state().wave.is_none());
}

/// Un plantage laisse une sauvegarde du travail non enregistré.
#[test]
fn crash_leaves_a_backup() {
    let r = std::panic::catch_unwind(|| {
        let mut h = harness(None);
        h.state_mut().doc.header.title = "Plantage simulé".into();
        text(&mut h, "2");
        assert!(h.state().dirty);
        panic!("plantage voulu par le test");
    });
    assert!(r.is_err());
    let found = std::fs::read_dir(crate::settings::autosave_dir()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("Plantage simulé"));
    assert!(found);
}

/// K lit la phrase en boucle ; K ou la pause arrête.
#[test]
fn loop_playback_repeats_the_line() {
    let mut h = harness(None);
    for (f, k) in [(1000, "2"), (1005, "3")] {
        h.state_mut().goto(f);
        text(&mut h, k);
    }
    h.state_mut().goto(1003);
    text(&mut h, "k");
    assert_eq!(h.state().repeat, Some((988, 1017)));
    let (t, mut turns, mut last) = (Instant::now(), 0, 0);
    while t.elapsed() < Duration::from_millis(2800) {
        h.step();
        let f = h.state().transport.frame();
        assert!((988..=1020).contains(&f), "{f}");
        turns += (f < last) as u32;
        last = f;
        std::thread::sleep(Duration::from_millis(4));
    }
    assert!(turns >= 2, "{turns} reprises");
    key(&mut h, Key::Space, Modifiers::NONE);
    assert!(h.state().repeat.is_none() && !h.state().transport.playing());
}

/// Un SRT glissé dans la fenêtre devient des phrases, annulables en une fois.
#[test]
fn subtitles_import() {
    use crate::dialogs::Dialog;
    let mut h = harness(None);
    h.state_mut().doc.header.timestamp = 90000;
    let srt = dir().join("dialogue.srt");
    // Windows-1252, comme beaucoup de vieux fichiers.
    std::fs::write(&srt, b"1\r\n00:00:01,000 --> 00:00:02,000\r\nUn \xe9t\xe9\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\n[rires]\r\n").unwrap();
    h.state_mut().dropped(&srt);
    for _ in 0..6 {
        h.step();
    }
    shot(&mut h, "sous-titres");
    let Some(Dialog::Subtitles { cues, opt, tc, .. }) = &mut h.state_mut().dialog else { panic!("boîte attendue") };
    assert!(cues.len() == 2 && !opt.roles);
    opt.strip_sdh = true;
    *tc = "00:00:02:00".into();
    h.press_key(Key::Enter);
    h.step();
    h.step();
    let d = &h.state().doc;
    assert!(h.state().dialog.is_none() && d.lines.len() == 1);
    assert_eq!((d.lines[0].text.as_str(), d.lines[0].start()), ("Un été", 90075));
    key(&mut h, Key::Z, CTRL);
    assert!(h.state().doc.lines.is_empty());

    // Sous-titres contenus dans une vidéo.
    let ass = dir().join("dialogue.ass");
    std::fs::write(&ass, "[Script Info]
[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:01.00,0:00:02.00,Default,Akira,0,0,0,,Salut, toi
").unwrap();
    let args = [&PICTURE[..], &["-i", ass.to_str().unwrap(), "-c:v", "ffv1", "-c:s", "ass"]].concat();
    let Some(mkv) = generate("avec_st.mkv", &args) else { return };
    h.state_mut().import_subtitles(Some(&mkv));
    let Some(Dialog::Subtitles { cues, opt, .. }) = &h.state().dialog else { panic!("boîte attendue") };
    assert!(opt.roles && cues[0].role.as_deref() == Some("Akira") && cues[0].text == "Salut, toi", "{cues:?}");
}

/// Remplacer phrase par phrase, puis partout, et annuler en une fois.
#[test]
fn find_and_replace() {
    let mut h = harness(None);
    for (f, t) in [(1000, "Bonjour Marie"), (1100, "Rien ici"), (1200, "Marie, marie !")] {
        h.state_mut().goto(f);
        text(&mut h, "2");
        h.state_mut().doc.lines.last_mut().unwrap().text = t.into();
        let n = t.chars().count();
        h.state_mut().goto(f + 50);
        text(&mut h, "3");
        h.state_mut().doc.lines.last_mut().unwrap().signs[1].anchor = Some(n);
    }
    let before = h.state().doc.clone();
    key(&mut h, Key::H, CTRL);
    assert!(matches!(h.state().dialog, Some(crate::dialogs::Dialog::Find { replace: true })));
    h.state_mut().query.text = "marie".into();
    h.state_mut().replacement = "Zoé".into();
    h.state_mut().goto(1010);
    h.state_mut().replace_next();
    assert_eq!(h.state().doc.lines[0].text, "Bonjour Zoé");
    assert_eq!(h.state().transport.frame(), 1200, "passe à la phrase suivante qui correspond");
    h.state_mut().replace_all();
    assert_eq!(h.state().doc.lines[2].text, "Zoé, Zoé !");
    assert!(h.state().status().starts_with("2 remplacements dans 1 phrase."));
    h.state_mut().dialog = None;
    key(&mut h, Key::Z, CTRL);
    key(&mut h, Key::Z, CTRL);
    assert_eq!(h.state().doc, before);
    // Une recherche vide ne remplace jamais rien.
    h.state_mut().query.text.clear();
    h.state_mut().replace_all();
    assert_eq!(h.state().doc, before);
}

/// L'écran comédien s'ouvre, suit le document, transmet le clavier et se ferme.
#[test]
fn tablets_follow_the_application() {
    let Some(v) = video() else { return };
    let mut h = harness(None);
    open_media(&mut h, &v);
    wait_video(&mut h);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    h.state_mut().remote = Some(crate::remote::Server::with(listener, &rythmeo_core::Document::new()).unwrap());
    let url = h.state().remote.as_ref().unwrap().url(std::net::Ipv4Addr::LOCALHOST);
    let at = url.trim_start_matches("http://").split('/').next().unwrap().to_string();
    let base = url[7 + at.len()..].to_string();
    use std::io::{Read, Write};
    let mut events = std::net::TcpStream::connect(&at).unwrap();
    events.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    events.write_all(format!("GET {base}events HTTP/1.1\r\n\r\n").as_bytes()).unwrap();
    let mut buf = [0; 2048];
    assert!(events.read(&mut buf).unwrap() > 0);
    let start = h.state().doc.header.timestamp;
    h.state_mut().goto(start + 50);
    wait_video(&mut h);
    let t = Instant::now();
    let got = loop {
        h.step();
        let mut c = std::net::TcpStream::connect(&at).unwrap();
        c.write_all(format!("GET {base}image?after=0 HTTP/1.1\r\n\r\n").as_bytes()).unwrap();
        let n = c.read(&mut buf).unwrap();
        let head = String::from_utf8_lossy(&buf[..n]).to_string();
        if head.contains(&format!("X-Frame: {}", start + 50)) {
            break true;
        }
        assert!(t.elapsed() < Duration::from_secs(5), "{head}");
    };
    assert!(got);
    if std::env::var_os("RYTHMEO_SHOTS").is_some() {
        let ctx = h.ctx.clone();
        h.state_mut().run(Cmd::Tablets, &ctx);
        for _ in 0..6 {
            h.step();
        }
        shot(&mut h, "tablettes-partage");
    }
    h.state_mut().remote = None;
    h.step();
}

#[test]
fn update_is_offered_without_disturbing() {
    let mut h = harness(None);
    let release = crate::updates::Release { version: "99.0.0".into(), notes: "Nouveautés\n\n•  Essai".into(), setup: None };
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::Play(1.0), &ctx);
    h.state_mut().update_found = Some(release.clone());
    h.step();
    assert!(h.state().dialog.is_none(), "pas pendant la lecture");
    h.state_mut().run(Cmd::Stop, &ctx);
    h.step();
    h.step();
    assert!(matches!(h.state().dialog, Some(crate::dialogs::Dialog::Update { .. })));
    for _ in 0..4 {
        h.step();
    }
    shot(&mut h, "mise-a-jour");
    h.press_key(Key::Escape);
    h.step();
    h.step();
    assert!(h.state().dialog.is_none() && h.state().update_found.is_none(), "une seule proposition");
    assert!(h.state().update_check.is_none(), "les essais n'interrogent pas le réseau");
}

#[test]
fn nothing_is_searched_before_asking() {
    let mut h = harness(None);
    assert!(!h.state().settings.updates_asked && !h.state().ask_updates, "les essais ne posent pas la question");
    h.state_mut().ask_updates = true;
    h.step();
    h.step();
    assert!(matches!(h.state().dialog, Some(crate::dialogs::Dialog::AskUpdates)));
    for _ in 0..4 {
        h.step();
    }
    shot(&mut h, "question-maj");
    h.press_key(Key::Escape);
    h.step();
    h.step();
    assert!(h.state().dialog.is_none() && !h.state().settings.updates_asked && h.state().update_check.is_none());
}

/// Sert la page des tablettes sur cette machine, pour l'essayer dans un navigateur :
/// `RYTHMEO_PAGE=fichier cargo test -p rythmeo-app tablet_page -- --ignored` écrit l'adresse dans le fichier.
#[test]
#[ignore]
fn tablet_page() {
    let (Some(v), Some(out)) = (video(), std::env::var_os("RYTHMEO_PAGE")) else { return };
    let mut h = harness(None);
    open_media(&mut h, &v);
    wait_video(&mut h);
    let t0 = h.state().doc.header.timestamp;
    let roles = [h.state_mut().doc.add_role("Zoé").unwrap(), h.state_mut().doc.add_role("Le capitaine").unwrap()];
    for k in 0..6 {
        let (a, text) = (t0 + 20 + k * 45, ["Une première réplique", "Tu as entendu ?", "Rien du tout, je dormais !"][k as usize % 3]);
        h.state_mut().doc.lines.push(rythmeo_core::Line {
            role: Some(roles[k as usize % 2].clone()), track: (k % 3) as u8, off: k == 4, text: text.into(),
            signs: vec![
                rythmeo_core::Sign { frame: a, kind: SignKind::InOpen, anchor: None },
                rythmeo_core::Sign { frame: a + 50, kind: SignKind::OutOpen, anchor: Some(text.chars().count()) },
            ],
            ..Default::default()
        });
    }
    h.state_mut().doc.add_loop(t0 + 10).unwrap();
    h.state_mut().doc.shots.push(t0 + 60);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    h.state_mut().remote = Some(crate::remote::Server::with(listener, &rythmeo_core::Document::new()).unwrap());
    std::fs::write(out, h.state().remote.as_ref().unwrap().url(std::net::Ipv4Addr::LOCALHOST)).unwrap();
    let ctx = h.ctx.clone();
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(600) {
        // Douze secondes de lecture, trois de pause.
        match begun.elapsed().as_secs() % 15 {
            0 if !h.state().transport.playing() => {
                h.state_mut().goto(t0);
                h.state_mut().run(Cmd::Play(1.0), &ctx);
            }
            11 if h.state().transport.playing() => h.state_mut().run(Cmd::Stop, &ctx),
            _ => {}
        }
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn actor_screen() {
    let mut h = harness(None);
    let zoe = h.state_mut().doc.add_role("Zoé").unwrap();
    for (f, t) in [(1000, "Une première réplique"), (1060, "La suivante")] {
        h.state_mut().goto(f);
        text(&mut h, "2");
        let l = h.state_mut().doc.lines.last_mut().unwrap();
        l.text = t.into();
        h.state_mut().goto(f + 50);
        text(&mut h, "3");
        let l = h.state_mut().doc.lines.last_mut().unwrap();
        l.signs[1].anchor = Some(t.chars().count());
    }
    h.state_mut().doc.lines[0].role = Some(zoe.clone());
    h.state_mut().doc.add_loop(990).unwrap();
    h.state_mut().goto(1010);
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::ActorScreen(None), &ctx);
    h.state_mut().run(Cmd::ActorRole(Some(zoe)), &ctx);
    for _ in 0..6 {
        h.step();
    }
    assert!(h.state().actor.is_some());
    shot(&mut h, "comedien");
    h.state_mut().run(Cmd::ActorZoom(100.0), &ctx);
    assert_eq!(h.state().settings.actor_zoom, 6.0);
    h.press_key(Key::Space);
    h.step();
    h.step();
    assert!(h.state().transport.playing(), "le clavier de la fenêtre pilote la lecture");
    h.press_key(Key::Escape);
    h.step();
    h.step();
    assert!(h.state().actor.is_none());
    assert_eq!(h.state().doc.lines.len(), 2, "Échap n'a pas touché au document");
    // Un écran qui n'existe plus : simple fenêtre, sans plantage.
    h.state_mut().run(Cmd::ActorScreen(Some(99)), &ctx);
    h.step();
    assert!(h.state().actor.as_ref().is_some_and(|a| a.monitor.is_none()));
    h.state_mut().run(Cmd::ActorOff, &ctx);
}

/// Captures de la fiche du Microsoft Store, sur une scène inventée :
/// `RYTHMEO_SHOTS=dossier cargo test -p rythmeo-app store_shots -- --ignored`
#[test]
#[ignore]
fn store_shots() {
    dir();
    let film = dir().join("Le phare.mp4");
    // Le soleil, puis le ciel et la mer, pour chaque composante.
    let plane = |sun: u8, sky: &str, sea: &str| format!("if(lt(hypot(X-W*0.68,Y-H*0.5),70)*lt(Y,H*0.62),{sun},if(lt(Y,H*0.62),{sky},{sea}))");
    let sky = format!("geq=r='{}':g='{}':b='{}'", plane(255, "24+Y*0.28", "14"), plane(196, "30+Y*0.1", "40"), plane(120, "88-Y*0.04", "72"));
    let hill = "drawbox=x=250:y=180:w=52:h=300:color=0x0a0d16:t=fill,drawbox=x=238:y=160:w=76:h=26:color=0xffd98a:t=fill,                drawbox=x=232:y=148:w=88:h=14:color=0x0a0d16:t=fill,drawbox=x=0:y=470:w=560:h=250:color=0x0a0d16:t=fill";
    let vf = format!("{sky},{hill},loop=loop=749:size=1,setpts=N/25/TB,format=yuv420p").replace(' ', "");
    let ok = std::process::Command::new(rythmeo_media::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=black:s=1280x720:r=25:d=0.04,format=gbrp", "-f", "lavfi", "-i"])
        .arg("aevalsrc=0.5*sin(2*PI*170*t)*abs(sin(2.3*t))*abs(sin(11*t)):d=30")
        .args(["-vf", &vf, "-timecode", "01:00:00:00", "-c:v", "mpeg4", "-q:v", "2", "-c:a", "aac", "-shortest"])
        .arg(&film).status().unwrap();
    assert!(ok.success());
    let mut h = Harness::builder().with_size(Vec2::new(1920.0, 1080.0)).with_max_steps(4).build_eframe(|cc| App::new(cc, None));
    settle(&mut h);
    open_media(&mut h, &film);
    wait_video(&mut h);
    let t0 = h.state().doc.header.timestamp;
    let doc = &mut h.state_mut().doc;
    let roles: Vec<_> = [("Zoé", [224, 64, 96]), ("Le gardien", [40, 110, 200]), ("Malo", [30, 140, 70])].iter().map(|(n, c)| {
        let id = doc.add_role(n).unwrap();
        doc.roles.iter_mut().find(|r| r.id == id).unwrap().color = *c;
        id
    }).collect();
    let lines: [(i64, i64, usize, u8, &str); 9] = [
        (10, 60, 0, 0, "Tu as vu la lumière, là-bas ?"), (66, 108, 1, 1, "C'est le vieux phare."), (84, 128, 2, 2, "Il est éteint depuis dix ans !"),
        (134, 186, 0, 0, "Alors, qui l'a rallumé ?"), (192, 240, 1, 1, "Personne n'y monte plus."), (246, 300, 2, 2, "Moi, j'y suis monté hier soir."),
        (306, 350, 0, 0, "Tout seul ?"), (356, 420, 2, 2, "Avec une lampe et du courage."), (426, 480, 1, 1, "Surtout une lampe."),
    ];
    for (a, b, role, track, text) in lines {
        let n = text.chars().count();
        let sign = |frame, kind, anchor| rythmeo_core::Sign { frame: t0 + frame, kind, anchor };
        doc.lines.push(rythmeo_core::Line {
            role: Some(roles[role].clone()), track, text: text.into(),
            signs: vec![
                sign(a, SignKind::InOpen, None), sign(a + (b - a) * 2 / 5, SignKind::Mpb, Some(n * 2 / 5)),
                sign(a + (b - a) * 7 / 10, SignKind::Neutral, Some(n * 7 / 10)), sign(b, SignKind::OutClose, Some(n)),
            ],
            ..Default::default()
        });
    }
    doc.add_loop(t0 + 2).unwrap();
    doc.add_loop(t0 + 244).unwrap();
    doc.shots.extend([t0 + 63, t0 + 131, t0 + 189]);
    h.state_mut().goto(t0 + 70);
    wait_video(&mut h);
    let ctx = h.ctx.clone();
    let take = |h: &mut H, name: &str| {
        for _ in 0..8 {
            h.step();
        }
        shot(h, name);
    };
    take(&mut h, "1-detection");
    h.state_mut().run(Cmd::Stats, &ctx);
    take(&mut h, "2-statistiques");
    h.state_mut().dialog = None;
    h.state_mut().run(Cmd::Replace, &ctx);
    take(&mut h, "3-rechercher");
    h.state_mut().dialog = None;
    h.state_mut().run(Cmd::Roles, &ctx);
    take(&mut h, "4-roles");
}
