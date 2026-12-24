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
    // La recherche de FFmpeg redessine en finissant : sur un Mac lent, elle tombait au milieu d'un essai.
    let t = Instant::now();
    while h.state().ffmpeg.is_some() {
        assert!(t.elapsed() < Duration::from_secs(60), "FFmpeg jamais cherché");
        std::thread::sleep(Duration::from_millis(5));
        h.step();
    }
    settle(&mut h);
    h.state_mut().settings.ask_role = false;
    // Le dictionnaire dépend de l'ordinateur : seul l'essai du correcteur s'en sert.
    h.state_mut().settings.spell = false;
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
    settle(&mut h);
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
    // Avant FFmpeg 6, la rotation s'écrivait comme une étiquette.
    let flat = flat.to_str().unwrap();
    let turn: &[&str] = if rythmeo_media::fps_mode() == "-vsync" { &["-i", flat, "-c", "copy", "-metadata:s:v:0", "rotate=90"] } else { &["-display_rotation", "90", "-i", flat, "-c", "copy"] };
    let turned = generate("tourne.mp4", turn).unwrap();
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
    h.state_mut().dropped(std::slice::from_ref(&srt));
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
    settle(&mut h);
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

/// Deux rôles et deux phrases au début du document, pour enregistrer des voix.
fn dubbing(h: &mut H) -> i64 {
    let t0 = h.state().doc.header.timestamp;
    let roles = [h.state_mut().doc.add_role("Zoé").unwrap(), h.state_mut().doc.add_role("Malo").unwrap()];
    for (k, (from, to)) in [(50, 75), (100, 125)].into_iter().enumerate() {
        let text = ["Tu as entendu ?", "Rien du tout."][k];
        h.state_mut().doc.lines.push(rythmeo_core::Line {
            role: Some(roles[k].clone()), text: text.into(),
            signs: vec![
                rythmeo_core::Sign { frame: t0 + from, kind: SignKind::InOpen, anchor: None },
                rythmeo_core::Sign { frame: t0 + to, kind: SignKind::OutOpen, anchor: Some(text.chars().count()) },
            ],
            ..Default::default()
        });
    }
    h.state_mut().doc.add_loop(t0 + 40).unwrap();
    h.state_mut().settings.rec_countdown = false;
    h.state_mut().settings.rec_beep = false;
    h.state_mut().settings.rec_preroll = 0.5;
    h.state_mut().rec.mic = Some(rythmeo_media::mic::Mic::fake(48000));
    h.state_mut().rec.panel = true;
    t0
}

/// Alimente le micro pendant une prise ; un claquement marque l'instant où la bande atteint `click` secondes.
fn record(h: &mut H, click: f64, until: f64) {
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::Record, &ctx);
    let (t, mut sent, mut done) = (Instant::now(), Instant::now(), false);
    while h.state().rec.busy() {
        assert!(t.elapsed() < Duration::from_secs(15), "prise sans fin");
        std::thread::sleep(Duration::from_millis(5));
        let now = Instant::now();
        let n = ((now - sent).as_secs_f64() * 48000.0) as usize;
        let mut b = vec![0.0f32; n];
        let film = h.state().film_time(h.state().transport.pos);
        // `film` vient du dernier pas, commencé à `sent` : le claquement tombe `click - film`
        // secondes après `sent`, même quand un pas est lent (machine d'intégration chargée).
        let i = ((click - film).max(0.0) * 48000.0) as usize;
        if !done && i < n && h.state().rec.rolling() {
            done = true;
            b[i] = 0.9;
        }
        h.state().rec.mic.as_ref().unwrap().feed(sent, b);
        sent = now;
        h.step();
        if film > until && h.state().rec.rolling() {
            key(h, Key::Escape, Modifiers::NONE);
        }
    }
    while !h.state().rec.ready() {
        assert!(t.elapsed() < Duration::from_secs(25), "prise jamais écrite");
        std::thread::sleep(Duration::from_millis(5));
        h.step();
    }
}

#[test]
fn ddd_marks_follow_cuts_but_not_copies() {
    let p = dir().join("marques.detx");
    std::fs::write(&p, "<detx xmlns:ddd=\"urn:essai\" ddd:export=\"x_1\"><header><videofile timestamp=\"01:00:00:00\"/></header><roles/><body>        <line track=\"0\" ddd:id=\"a\"><lipsync timecode=\"01:00:01:00\" type=\"in_open\"/><text>un</text><lipsync timecode=\"01:00:02:00\" type=\"out_open\"/></line></body></detx>").unwrap();
    let mut h = harness(None);
    h.state_mut().open_path(&p);
    let t0 = h.state().doc.header.timestamp;
    let ids = |h: &H| -> Vec<Option<String>> { h.state().doc.lines.iter().map(|l| l.ddd.as_ref().and_then(|d| d.id.clone())).collect() };
    let a = Some("a".to_string());
    h.state_mut().track = 0;
    let ctx = h.ctx.clone();
    h.state_mut().goto(t0 + 30);
    h.state_mut().run(Cmd::Copy, &ctx);
    h.state_mut().goto(t0 + 200);
    h.state_mut().run(Cmd::Paste, &ctx);
    assert_eq!(ids(&h), [a.clone(), None], "une copie est une autre phrase");
    h.state_mut().goto(t0 + 30);
    h.state_mut().run(Cmd::Cut, &ctx);
    h.state_mut().goto(t0 + 400);
    h.state_mut().run(Cmd::Paste, &ctx);
    assert_eq!(ids(&h), [None, a.clone()], "coupée puis collée, elle est déplacée");
    h.state_mut().run(Cmd::Undo, &ctx);
    h.state_mut().run(Cmd::Undo, &ctx);
    assert_eq!(ids(&h), [a.clone(), None]);
    h.state_mut().goto(t0 + 600);
    h.state_mut().run(Cmd::Paste, &ctx);
    assert_eq!(ids(&h), [a.clone(), None, None], "la coupe annulée garde la marque à sa place");
    // Dans un autre document, l'identifiant ne suit que si les deux viennent du même envoi.
    for (export, kept) in [("x_2", None), ("x_1", a)] {
        let q = dir().join("marques2.detx");
        std::fs::write(&q, std::fs::read_to_string(&p).unwrap().replace("x_1", export).replace("ddd:id=\"a\"", "ddd:id=\"z\"")).unwrap();
        h.state_mut().dirty = false;
        h.state_mut().open_path(&p);
        h.state_mut().goto(t0 + 30);
        h.state_mut().run(Cmd::Cut, &ctx);
        h.state_mut().dirty = false;
        h.state_mut().open_path(&q);
        h.state_mut().goto(t0 + 400);
        h.state_mut().run(Cmd::Paste, &ctx);
        assert_eq!(ids(&h), [Some("z".to_string()), kept]);
        h.state_mut().dirty = false;
    }
    h.state_mut().open_path(&p);
    h.state_mut().goto(t0 + 400);
    h.state().write_backup().unwrap();
    let backup = std::fs::read_dir(crate::settings::autosave_dir()).unwrap().flatten().map(|e| e.path())
        .find(|p| p.file_name().unwrap().to_string_lossy().starts_with("marques")).unwrap();
    let t = std::fs::read_to_string(backup).unwrap();
    assert!(t.contains("ddd:export=\"x_1\"") && t.matches("ddd:id=").count() == 1, "{t}");
}

#[test]
fn voices_are_recorded_placed_and_kept() {
    use rythmeo_media::takes::{side_of, State, Status};
    let mut h = harness(None);
    if let Some(v) = video() {
        open_media(&mut h, &v);
        wait_video(&mut h);
    } else {
        h.state_mut().goto(90000);
        h.state_mut().doc.header.timestamp = 90000;
    }
    let t0 = dubbing(&mut h);
    let ctx = h.ctx.clone();
    h.state_mut().goto(t0 + 60);
    record(&mut h, 2.0, 99.0);
    let t = h.state().rec.takes[0].clone();
    assert!(t.kept && t.role_name == "Zoé" && t.number == 1, "{t:?}");
    assert!((t.from, t.to) == (2.0, 3.0) && (1.8..2.6).contains(&t.duration()), "{t:?}");
    let sound = h.state().rec.store.as_ref().unwrap().sound(&t);
    let at = t.start + sound.iter().position(|x| *x > 0.5).expect("claquement") as f64 / 48000.0;
    assert!((at - 2.0).abs() < 0.08, "la voix tombe à {at}");
    let after = h.state().doc.lines.len();
    // Deuxième prise, interrompue ; les commandes du document attendent.
    h.state_mut().goto(t0 + 60);
    h.state_mut().run(Cmd::Record, &ctx);
    h.state_mut().run(Cmd::DeleteLine, &ctx);
    assert_eq!(h.state().doc.lines.len(), after);
    h.state_mut().stop_record();
    h.state_mut().goto(t0 + 60);
    record(&mut h, 2.0, 2.4);
    let second = h.state().rec.takes.iter().find(|x| x.id != t.id && x.state == State::Ready).expect("seconde prise").clone();
    assert!(!second.kept && second.duration() < t.duration());
    shot(&mut h, "voix");
    // Écoute, choix, corbeille.
    h.state_mut().play_take(&second.id);
    assert!(h.state().transport.playing() && h.state().sound_plan(1.0).1.is_some());
    h.state_mut().stop();
    h.step();
    assert!(h.state().rec.solo.is_none());
    {
        let s = h.state_mut().rec.store.as_mut().unwrap();
        s.keep(&second.id, true).unwrap();
        s.set_status(&second.id, Status::Approved).unwrap();
        s.trash(&t.id, true).unwrap();
    }
    h.state_mut().rec.refresh();
    assert_eq!(h.state().rec.kept().len(), 1);
    assert!(h.state().line_voice(0) == Some(true) && h.state().line_voice(1).is_none());
    h.step();
    // Enregistré, puis rouvert : les prises suivent.
    let file = dir().join("voix.detx");
    std::fs::write(&file, detx::store(&h.state().doc, "test")).unwrap();
    h.state_mut().path = Some(file.clone());
    h.state_mut().takes_saved();
    h.state_mut().close_takes();
    assert!(side_of(&file).exists() && h.state().rec.takes.is_empty());
    h.state_mut().open_path(&file);
    let wait = Instant::now();
    while !h.state().rec.ready() {
        assert!(wait.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
        h.step();
    }
    let again = h.state().rec.kept();
    assert!(again.len() == 1 && again[0].id == second.id && again[0].status == Status::Approved);
    h.step();
    h.state_mut().close_takes();
}

#[test]
fn loops_are_recorded_for_one_role() {
    let mut h = harness(None);
    h.state_mut().doc.header.timestamp = 90000;
    h.state_mut().goto(90060);
    let t0 = dubbing(&mut h);
    h.state_mut().goto(t0 + 60);
    h.state_mut().rec.what = crate::rec::What::Loop;
    let t = h.state().target().unwrap();
    assert_eq!((t.name.as_str(), t.from, t.to, t.parts.len()), ("Zoé", 1.6, 5.0, 1));
    h.state_mut().goto(t0 + 10);
    assert!(h.state().target().is_err());
    h.state_mut().rec.what = crate::rec::What::Line;
    assert_eq!(h.state().target().unwrap().label, "Tu as entendu ?", "la phrase qui arrive");
    // Décompte : rien n'est enregistré si on l'arrête.
    h.state_mut().settings.rec_countdown = true;
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::Record, &ctx);
    h.step();
    assert!(h.state().rec.busy() && !h.state().rec.rolling());
    shot(&mut h, "decompte");
    key(&mut h, Key::Escape, Modifiers::NONE);
    assert!(!h.state().rec.busy() && h.state().rec.store.is_none());
    // Sans micro, un message et rien d'autre.
    h.state_mut().rec.mic = None;
    h.state_mut().run(Cmd::Record, &ctx);
    assert!(!h.state().rec.busy());
}

/// Attend une condition en faisant vivre l'interface.
fn until(h: &mut H, what: &str, mut f: impl FnMut(&mut H) -> bool) {
    let t = Instant::now();
    while !f(h) {
        assert!(t.elapsed() < Duration::from_secs(120), "jamais arrivé : {what} {} {:?} {:?}", h.state().send_stage(), h.state().work_errors(), h.state().status());
        std::thread::sleep(Duration::from_millis(5));
        h.step();
    }
    h.step();
}

/// Rythmeo connecté à un faux DDD, avec le film d'essai et deux phrases.
fn linked(film: &str) -> Option<(H, rythmeo_ddd::fake::Server, std::sync::Arc<std::sync::Mutex<rythmeo_ddd::fake::Ddd>>)> {
    linked_film(film, &[])
}

/// `more` : ce que FFmpeg ajoute au film.
#[cfg(debug_assertions)]
fn linked_film(film: &str, more: &[&str]) -> Option<(H, rythmeo_ddd::fake::Server, std::sync::Arc<std::sync::Mutex<rythmeo_ddd::fake::Ddd>>)> {
    let v = video()?;
    // Un film propre à chaque essai : les résultats se gardent par empreinte.
    let own = dir().join(film).with_extension("mkv");
    let done = std::process::Command::new(rythmeo_media::tool("ffmpeg")).args(["-v", "error", "-y", "-i"]).arg(v)
        .args(["-map", "0:V", "-map", "0:a", "-c", "copy", "-metadata"]).arg(format!("title={film}")).args(more).arg(&own).status().unwrap();
    assert!(done.success());
    let (server, ddd) = rythmeo_ddd::fake::Ddd::start();
    let mut h = harness(None);
    open_media(&mut h, &own);
    wait_video(&mut h);
    dubbing(&mut h);
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::DddAccount, &ctx);
    h.step();
    shot(&mut h, "ddd-connexion");
    h.state_mut().begin_login(server.origin().as_str());
    until(&mut h, "le code", |h| h.state().login_code().is_some());
    assert_eq!(h.state().login_code().as_deref(), Some("BDFH-KMPR"));
    shot(&mut h, "ddd-code");
    assert!(h.state().settings.ddd_account.is_empty());
    ddd.lock().unwrap().typed = true;
    let mut asked = false;
    until(&mut h, "la connexion", |h| {
        if !asked {
            shot(h, "ddd-compte-a-confirmer");
            asked = h.state_mut().confirm_login();
        }
        h.state().plan_shown().is_some()
    });
    assert_eq!(h.state().settings.ddd_account, "alba");
    assert_eq!(h.state().plan_shown(), Some(("Studio".into(), Some(250.0))));
    shot(&mut h, "ddd-compte");
    let saved = std::fs::read_to_string(dir().join("data/settings.json")).unwrap();
    assert!(saved.contains("alba") && !saved.contains("ddda_") && !saved.contains(rythmeo_ddd::fake::ACCESS), "aucun jeton dans les réglages");
    h.state_mut().dialog = None;
    Some((h, server, ddd))
}

#[test]
fn an_attachment_stays_here() {
    dir();
    let font = dir().join("police.txt");
    std::fs::write(&font, "POLICE-JOINTE").unwrap();
    let Some((mut h, _s, ddd)) = linked_film("Avec police", &["-attach", font.to_str().unwrap(), "-metadata:s:t", "mimetype=text/plain"]) else { return };
    let ctx = h.ctx.clone();
    let source = h.state().video.as_ref().unwrap().source.clone();
    assert!(rythmeo_media::extract::has_attachments(&source));
    h.state_mut().run(Cmd::DddSend, &ctx);
    until(&mut h, "les projets", |h| h.state().send_stage() == "choix 2");
    shot(&mut h, "ddd-envoi-piece-jointe");
    h.state_mut().send_next(5);
    until(&mut h, "la vidéo", |h| h.state().send_stage() == "prete");
    let sent: Vec<u8> = ddd.lock().unwrap().sends[0].parts.values().flatten().copied().collect();
    let got = dir().join("recu.mkv");
    std::fs::write(&got, &sent).unwrap();
    let has = |t: &str| sent.windows(t.len()).any(|w| w == t.as_bytes());
    assert!(!rythmeo_media::extract::has_attachments(&got) && !has("POLICE-JOINTE") && !has("Avec police"));
    assert!(rythmeo_media::probe::probe_video(&got).unwrap().has_audio && rythmeo_media::extract::has_attachments(&source), "le fichier source est intact");
    h.state_mut().dialog = None;
    unlink(&mut h);
}

/// Le site de test n'existe pas dans une version publiée : ces essais s'y passent sans rien faire.
#[cfg(not(debug_assertions))]
fn linked_film(_: &str, _: &[&str]) -> Option<(H, rythmeo_ddd::fake::Server, std::sync::Arc<std::sync::Mutex<rythmeo_ddd::fake::Ddd>>)> {
    None
}

/// Remet les réglages comme avant, pour les autres essais.
fn unlink(h: &mut H) {
    let s = &mut h.state_mut().settings;
    (s.ddd_account, s.ddd_voices, s.ddd_auto_analyse) = Default::default();
    #[cfg(debug_assertions)]
    s.set_ddd_site("");
    s.save();
}

#[test]
#[cfg(debug_assertions)]
fn ddd_is_never_contacted_unasked() {
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    assert_eq!(h.state().settings.ddd_site(), rythmeo_ddd::SITE);
    for c in [Cmd::DddSend, Cmd::DddWorks] {
        h.state_mut().run(c, &ctx);
        for _ in 0..5 {
            h.step();
        }
        h.state_mut().dialog = None;
    }
    h.state_mut().run(Cmd::DddAccount, &ctx);
    h.step();
    h.state_mut().begin_login("http://ailleurs.example");
    h.step();
    assert!(h.state().login_code().is_none() && h.state().settings.ddd_site() == rythmeo_ddd::SITE, "https seulement");
    h.state_mut().dialog = None;
}

#[test]
fn a_dead_sound_output_is_reopened() {
    if rythmeo_media::audio::AudioOut::new().is_err() {
        return;
    }
    let Some(v) = video() else { return };
    let mut h = harness(None);
    h.state_mut().set_video(&v, true);
    settle(&mut h);
    // Rien n'est ouvert avant la première lecture (sur Mac, cela peut faire demander le micro).
    assert!(h.state().audio.is_none(), "sortie son ouverte au lancement");
    h.state_mut().check_sound();
    let alive = |h: &H| h.state().audio.as_ref().is_some_and(|a| !a.lost());
    // À l'arrêt : la lecture suivante la rouvre.
    h.state().audio.as_ref().unwrap().simulate_loss();
    assert!(!alive(&h));
    h.state_mut().play(1.0);
    assert!(alive(&h));
    // En pleine lecture : elle revient, et la lecture ne recule pas.
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    let before = h.state().transport.pos;
    h.state().audio.as_ref().unwrap().simulate_loss();
    h.step();
    assert!(alive(&h) && h.state().transport.playing());
    // Le son du film repart avec la nouvelle sortie : sur une machine lente, cela prend un moment.
    let t = Instant::now();
    while (h.state().audio.as_ref().unwrap().elapsed().is_none() || h.state().transport.pos <= before + 10.0) && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    assert!(h.state().transport.pos > before, "{} {before}", h.state().transport.pos);
    let a = h.state().audio.as_ref().unwrap();
    assert!(a.elapsed().is_some(), "le son s'entend de nouveau (perdue : {}, latence : {} s)", a.lost(), a.latency());
    h.state_mut().stop();
}

#[test]
fn a_film_longer_than_the_plan_allows_is_announced() {
    let Some((mut h, _server, ddd)) = linked("Film") else { return };
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::DddSend, &ctx);
    until(&mut h, "les projets", |h| h.state().send_stage() == "choix 2");
    assert_eq!(h.state().send_warning(), None, "sans limite, rien à dire");
    h.state_mut().dialog = None;
    h.state_mut().ddd_send_reset();
    ddd.lock().unwrap().video_minutes = Some(0.001);
    h.state_mut().run(Cmd::DddSend, &ctx);
    until(&mut h, "les projets", |h| h.state().send_stage() == "choix 2");
    let w = h.state().send_warning().unwrap();
    assert!(w.contains("L'offre Studio permet des vidéos de 0.001 min") && w.contains("DDD refusera"), "{w}");
    unlink(&mut h);
}

#[test]
fn a_failed_media_preparation_stops_and_can_be_relaunched() {
    let Some((mut h, _server, ddd)) = linked("Film") else { return };
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::DddSend, &ctx);
    until(&mut h, "les projets", |h| h.state().send_stage() == "choix 2");
    h.state_mut().send_next(5);
    until(&mut h, "la vidéo", |h| h.state().send_stage() == "prete");
    h.state_mut().send_next(5);
    until(&mut h, "l'aperçu", |h| h.state().send_stage() == "accord 0");
    ddd.lock().unwrap().media_fail = Some("separation_echouee");
    h.state_mut().send_next(5);
    until(&mut h, "l'échec", |h| h.state().send_stage().starts_with("echec"));
    let t = h.state().send_stage();
    assert!(t.contains("n'a pas abouti sur DDD : La séparation de la voix et du fond a échoué."), "{t}");
    assert!(h.state().doc.export_id().is_some(), "la détection, elle, est arrivée");
    shot(&mut h, "ddd-medias-echec");
    h.state_mut().send_again();
    until(&mut h, "la fin", |h| h.state().send_stage().contains("est prête sur DDD"));
    assert_eq!(ddd.lock().unwrap().videos[0].status, "ready");
    unlink(&mut h);
}

#[test]
fn a_film_and_its_detection_reach_ddd() {
    let Some((mut h, server, ddd)) = linked("Film très secret") else { return };
    let ctx = h.ctx.clone();
    // Une modification d'avant l'envoi, à annuler après.
    h.state_mut().edit(|d| {
        d.insert_text(0, 0, "Dis, ");
        Ok(())
    });
    h.state_mut().run(Cmd::DddSend, &ctx);
    until(&mut h, "les projets", |h| h.state().send_stage() == "choix 2");
    shot(&mut h, "ddd-envoi");
    h.state_mut().send_next(5);
    until(&mut h, "la vidéo", |h| h.state().send_stage() == "prete");
    {
        let d = ddd.lock().unwrap();
        let sent: Vec<u8> = d.sends[0].parts.values().flatten().copied().collect();
        assert_eq!(sent, std::fs::read(&h.state().video.as_ref().unwrap().source).unwrap(), "le fichier source, à l'octet");
        assert!(d.sends[0].name == "video.mkv" && d.videos.len() == 1 && d.sends[0].state == "consomme");
    }
    // Aperçu abandonné : le document redevient ce qu'il était.
    let before = h.state().doc.clone();
    h.state_mut().send_next(5);
    until(&mut h, "l'aperçu", |h| h.state().send_stage() == "accord 0");
    assert_ne!(h.state().doc, before);
    key_escape(&mut h);
    assert!(h.state().doc == before && h.state().send_stage() == "prete");
    h.state_mut().run(Cmd::DddSend, &ctx);
    h.state_mut().send_next(5);
    until(&mut h, "l'aperçu", |h| h.state().send_stage() == "accord 0");
    shot(&mut h, "ddd-accord");
    h.state_mut().send_next(5);
    until(&mut h, "la fin", |h| h.state().send_stage().contains("est prête sur DDD"));
    shot(&mut h, "ddd-fini");
    {
        let d = ddd.lock().unwrap();
        let t = &d.videos[0].detx;
        assert!(t.contains("xmlns:ddd=\"urn:ddd:detx:1\"") && t.contains("ddd:tmp=\"t2\"") && !t.contains("ddd:id") && !t.contains("ddd:export"), "{t}");
        assert!(!t.contains("secret") && !t.contains("<audiofile>") && d.videos[0].separated == Some(true));
    }
    assert!(server.seen().iter().all(|q| !String::from_utf8_lossy(&q.body).contains("très secret") || q.method == "PUT"));
    h.state_mut().dialog = None;
    let ids = |h: &H| -> Vec<String> { h.state().doc.lines.iter().map(|l| l.ddd.clone().unwrap().id.unwrap()).collect() };
    let mine = ids(&h);
    assert!(h.state().dirty && h.state().doc.export_id() == Some("x_0000000000000000000812") && mine[0] != mine[1]);
    h.state_mut().run(Cmd::Undo, &ctx);
    assert!(h.state().doc.lines[0].text == "Tu as entendu ?" && ids(&h) == mine, "annuler ne perd pas les identifiants");
    assert!(App::sent_links().contains(&(812, Some("x_0000000000000000000812".into()))));
    // Déjà envoyé : seulement une nouvelle vidéo, d'un nouvel envoi.
    h.state_mut().run(Cmd::DddSend, &ctx);
    until(&mut h, "les projets", |h| h.state().send_stage() == "choix 2");
    h.state_mut().send_next(5);
    until(&mut h, "le doublon", |h| h.state().send_stage() == "deja 812");
    shot(&mut h, "ddd-deja");
    h.state_mut().send_next(5);
    until(&mut h, "la seconde", |h| h.state().send_stage() == "prete");
    assert_eq!(ddd.lock().unwrap().videos.len(), 2);
    unlink(&mut h);
}

fn key_escape(h: &mut H) {
    h.press_key(Key::Escape);
    h.step();
    h.step();
}

#[test]
fn a_failed_detection_keeps_the_video() {
    let Some((mut h, _s, ddd)) = linked("Envoi manqué") else { return };
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::DddSend, &ctx);
    until(&mut h, "les projets", |h| h.state().send_stage() == "choix 2");
    h.state_mut().send_next(5);
    until(&mut h, "la vidéo", |h| h.state().send_stage() == "prete");
    // Quelqu'un a rempli la vidéo entre-temps.
    ddd.lock().unwrap().videos[0].detx = "x".into();
    let before = h.state().doc.clone();
    h.state_mut().send_next(5);
    until(&mut h, "le refus", |h| h.state().send_stage().starts_with("echec"));
    shot(&mut h, "ddd-refus");
    assert!(h.state().send_stage().contains("déjà des répliques") && h.state().doc == before && !h.state().doc.is_marked());
    // Rouvert : la vidéo créée n'est pas renvoyée.
    ddd.lock().unwrap().videos[0].detx.clear();
    let n = ddd.lock().unwrap().sends.len();
    h.state_mut().run(Cmd::DddSend, &ctx);
    until(&mut h, "les projets", |h| h.state().send_stage() == "choix 2");
    h.state_mut().send_next(5);
    until(&mut h, "la vidéo retrouvée", |h| h.state().send_stage() == "prete");
    assert!(ddd.lock().unwrap().sends.len() == n && ddd.lock().unwrap().videos.len() == 1);
    unlink(&mut h);
}

#[test]
fn ddd_works_become_sounds_and_proposals() {
    use crate::ddd::Heard;
    use rythmeo_ddd::works::Kind;
    let Some((mut h, server, ddd)) = linked("Traitements") else { return };
    let ctx = h.ctx.clone();
    // De vraies pistes à écouter.
    let flac = |hz: u32| {
        let p = dir().join(format!("{hz}.flac"));
        assert!(std::process::Command::new(rythmeo_media::tool("ffmpeg")).args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("sine=f={hz}:d=12")]).arg(&p).status().unwrap().success());
        std::fs::read(p).unwrap()
    };
    ddd.lock().unwrap().stems = Some((flac(500), flac(900)));
    h.state_mut().run(Cmd::DddWorks, &ctx);
    h.step();
    shot(&mut h, "ddd-traitements");
    ddd.lock().unwrap().crowded = true;
    h.state_mut().work(Kind::Separation);
    until(&mut h, "les places prises", |h| h.state().works_crowded() == Some(0));
    shot(&mut h, "ddd-places");
    let launches = |s: &rythmeo_ddd::fake::Server| s.seen().iter().filter(|q| q.method == "POST" && q.path.ends_with("/travaux")).count();
    for _ in 0..20 {
        h.step();
    }
    assert_eq!(launches(&server), 1, "rien n'est relancé tout seul");
    ddd.lock().unwrap().crowded = false;
    // Perdu sur DDD : il se relance, avec une clé neuve.
    ddd.lock().unwrap().fail = Some("worker_perdu");
    h.state_mut().work(Kind::Separation);
    until(&mut h, "la perte", |h| h.state().work_relaunch() == Some(Kind::Separation));
    ddd.lock().unwrap().fail = None;
    h.state_mut().relaunch_work();
    until(&mut h, "la séparation", |h| h.state().stems.is_some());
    let keys: Vec<String> = server.seen().iter().filter(|q| q.method == "POST" && q.path.ends_with("/travaux")).filter_map(|q| q.header("idempotency-key").map(str::to_string)).collect();
    assert!(keys.len() >= 3 && keys[keys.len() - 1] != keys[keys.len() - 2], "une clé neuve : {keys:?}");
    h.state_mut().run(Cmd::DddWorks, &ctx);
    until(&mut h, "les offres", |h| !h.state().ddd.busy());
    shot(&mut h, "ddd-pistes");
    h.state_mut().dialog = None;
    {
        let d = ddd.lock().unwrap();
        assert!(d.sends[0].name == "audio.flac" && d.sends[0].nature == "audio");
        let body: Vec<u8> = d.sends[0].parts.values().flatten().copied().collect();
        assert!(body.starts_with(b"fLaC") && !body.windows(11).any(|w| w == b"Traitements"));
    }
    let vo = h.state().film_sound(false).unwrap();
    for (heard, n) in [(Heard::Voice, 1), (Heard::Background, 1), (Heard::Both, 2), (Heard::Film, 1)] {
        h.state_mut().run(Cmd::Hear(heard), &ctx);
        let f = h.state().film_sound(false);
        assert_eq!(h.state().film_inputs(f.clone(), 1.0).len(), n);
        assert_eq!(f.unwrap() == vo, heard == Heard::Film);
    }
    h.state_mut().run(Cmd::Hear(Heard::Both), &ctx);
    h.state_mut().play(1.0);
    h.step();
    h.state_mut().stop();
    let sends = |s: &rythmeo_ddd::fake::Server| s.seen().iter().filter(|q| q.method == "POST" && q.path.ends_with("/envois")).count();
    // Un envoi pour la séparation perdue, un pour sa relance.
    assert_eq!(sends(&server), 2);
    for kind in [Kind::Transcription, Kind::SonsDeVoix] {
        h.state_mut().work(kind);
    }
    until(&mut h, "les textes", |h| !h.state().ddd.busy() && h.state().works_found().sounds.is_some() && h.state().works_found().transcripts.len() == 1);
    assert_eq!(sends(&server), 2, "la voix séparée n'est pas renvoyée");
    let t0 = h.state().doc.header.timestamp;
    let found = h.state().works_found();
    for file in [found.transcripts[0].1.clone(), found.sounds.clone().unwrap()] {
        let n = h.state().doc.lines.len();
        let d = h.state_mut().proposals_of(&file).unwrap();
        h.state_mut().dialog = Some(d);
        h.step();
        shot(&mut h, "ddd-propositions");
        assert_eq!(h.state().doc.lines.len(), n, "rien sans accord");
        let Some(crate::dialogs::Dialog::Proposals(list)) = h.state_mut().dialog.take() else { panic!() };
        h.state_mut().add_proposals(list);
        assert_eq!(h.state().doc.lines.len(), n + 2);
    }
    let l = h.state().doc.lines.iter().find(|l| l.text == "Tu entends ce bruit ?").unwrap();
    assert!((l.start() - t0 - 25).abs() <= 1 && (l.last_frame() - t0 - 63).abs() <= 1 && l.role.is_none(), "{l:?}");
    let r = h.state().doc.lines.iter().find(|l| l.text == "(rire)").unwrap();
    assert!((r.start() - t0 - 100).abs() <= 1 && r.reac && r.role.is_none());
    // Déconnexion : DDD et le cache sont effacés, la session fermée.
    let cache = h.state().stems.as_ref().unwrap().voice.clone();
    h.state_mut().quit_ddd();
    until(&mut h, "la déconnexion", |h| h.state().settings.ddd_account.is_empty());
    let d = ddd.lock().unwrap();
    assert!(d.closed && d.works.is_empty() && !cache.exists() && h.state().stems.is_none());
    drop(d);
    unlink(&mut h);
}

#[test]
fn an_ended_plan_is_explained_and_lets_go() {
    use rythmeo_ddd::works::Kind;
    let Some((mut h, _s, ddd)) = linked("Offre finie") else { return };
    let ctx = h.ctx.clone();
    // Un type que DDD n'offre pas n'est pas montré.
    ddd.lock().unwrap().hidden = vec!["sons_de_voix"];
    h.state_mut().run(Cmd::DddWorks, &ctx);
    until(&mut h, "les offres", |h| !h.state().ddd.busy());
    assert_eq!(h.state().works_shown(), 2);
    shot(&mut h, "ddd-types");
    h.state_mut().dialog = None;
    ddd.lock().unwrap().no_plan = true;
    h.state_mut().run(Cmd::DddWorks, &ctx);
    h.state_mut().work(Kind::Separation);
    until(&mut h, "le refus", |h| h.state().work_errors().iter().any(|e| e.contains("Séparer")));
    assert!(h.state().work_errors().iter().all(|e| e.contains("offre Studio, Pro")), "{:?}", h.state().work_errors());
    shot(&mut h, "ddd-sans-offre");
    h.state_mut().dialog = None;
    h.state_mut().quit_ddd();
    until(&mut h, "la déconnexion", |h| h.state().settings.ddd_account.is_empty());
    assert!(ddd.lock().unwrap().closed && ddd.lock().unwrap().sends.is_empty());
    unlink(&mut h);
}

#[test]
fn a_lost_detection_is_found_again() {
    let Some((mut h, server, ddd)) = linked("Réponse perdue") else { return };
    let ctx = h.ctx.clone();
    let file = dir().join("perdue.detx");
    let imports = |s: &rythmeo_ddd::fake::Server| -> Vec<(String, Vec<u8>)> {
        s.seen().iter().filter(|q| q.path.contains("import-detx?apercu=false")).map(|q| (q.header("idempotency-key").unwrap().to_string(), q.body.clone())).collect()
    };
    h.state_mut().run(Cmd::DddSend, &ctx);
    until(&mut h, "les projets", |h| h.state().send_stage() == "choix 2");
    h.state_mut().send_next(5);
    until(&mut h, "la vidéo", |h| h.state().send_stage() == "prete");
    h.state_mut().send_next(5);
    until(&mut h, "l'aperçu", |h| h.state().send_stage() == "accord 0");
    // DDD reçoit tout, mais aucune réponse n'arrive.
    ddd.lock().unwrap().lose = vec!["import-detx"; 6];
    h.state_mut().send_next(5);
    until(&mut h, "la coupure", |h| h.state().send_stage().starts_with("echec"));
    shot(&mut h, "ddd-reponse-perdue");
    assert!(h.state().send_stage().contains("se retrouveront") && h.state().dirty && h.state().doc.is_marked() && !ddd.lock().unwrap().videos[0].detx.is_empty());
    // Le document change, se ferme, et revient.
    h.state_mut().dialog = None;
    h.state_mut().edit(|d| {
        d.insert_text(0, 0, "Dis, ");
        Ok(())
    });
    std::fs::write(&file, detx::store(&h.state().doc, "test")).unwrap();
    let wait = |h: &mut H, p: &std::path::Path| {
        h.state_mut().open_path(p);
        h.step();
    };
    // Un autre document du même film n'a pas droit à ces identifiants.
    let other = dir().join("autre.detx");
    let mut d = h.state().doc.clone();
    d.lines.iter_mut().for_each(|l| l.ddd = None);
    d.ddd = None;
    d.lines.truncate(1);
    std::fs::write(&other, detx::store(&d, "test")).unwrap();
    for (p, ours) in [(&other, false), (&file, true)] {
        wait(&mut h, p);
        let own = dir().join("Réponse perdue.mkv");
        if h.state().video.as_ref().is_none_or(|v| v.source != own) {
            open_media(&mut h, &own);
            wait_video(&mut h);
        }
        h.state_mut().ddd_send_reset();
        h.state_mut().run(Cmd::DddSend, &ctx);
        until(&mut h, "les projets", |h| h.state().send_stage() == "choix 2");
        h.state_mut().send_next(5);
        until(&mut h, "la vidéo", |h| h.state().send_stage() == "prete");
        h.state_mut().send_next(5);
        if ours {
            until(&mut h, "les identifiants", |h| h.state().doc.export_id().is_some());
        } else {
            until(&mut h, "le refus", |h| h.state().send_stage().contains("Rouvrez le document"));
            h.state_mut().dialog = None;
        }
    }
    let all = imports(&server);
    assert!(all.len() == 7 && all.iter().all(|x| *x == all[0]), "les mêmes octets, sous la même clé");
    let ids: Vec<_> = h.state().doc.lines.iter().map(|l| l.ddd.as_ref().unwrap().id.clone().unwrap()).collect();
    assert!(ids.len() == 2 && ids[0] != ids[1] && h.state().doc.lines[0].text.starts_with("Dis, ") && ddd.lock().unwrap().videos.len() == 1);
    until(&mut h, "la fin", |h| h.state().send_stage().contains("est prête sur DDD"));
    h.state_mut().dialog = None;
    unlink(&mut h);
}

#[test]
fn a_line_cut_during_the_send_keeps_its_id() {
    let Some((mut h, _s, ddd)) = linked("Phrase coupée") else { return };
    let ctx = h.ctx.clone();
    let t0 = h.state().doc.header.timestamp;
    // Coupée pendant l'aperçu, puis l'envoi abandonné : elle ne garde pas sa marque.
    h.state_mut().run(Cmd::DddSend, &ctx);
    until(&mut h, "les projets", |h| h.state().send_stage() == "choix 2");
    h.state_mut().send_next(5);
    until(&mut h, "la vidéo", |h| h.state().send_stage() == "prete");
    h.state_mut().send_next(5);
    until(&mut h, "l'aperçu", |h| h.state().send_stage() == "accord 0");
    let line = h.state().doc.lines[0].clone();
    h.state_mut().clip = Some((line, h.state().doc_number, None));
    key_escape(&mut h);
    assert!(h.state().clip.as_ref().unwrap().0.ddd.is_none());
    // Réponse perdue : coupée entre-temps, elle retrouve son identifiant au collage.
    h.state_mut().run(Cmd::DddSend, &ctx);
    h.state_mut().send_next(5);
    until(&mut h, "l'aperçu", |h| h.state().send_stage() == "accord 0");
    ddd.lock().unwrap().lose = vec!["import-detx"; 6];
    h.state_mut().send_next(5);
    until(&mut h, "la coupure", |h| h.state().send_stage().starts_with("echec"));
    h.state_mut().dialog = None;
    let (start, track, text) = { let l = &h.state().doc.lines[0]; (l.start(), l.track, l.text.clone()) };
    h.state_mut().goto(start);
    h.state_mut().track = track;
    h.state_mut().run(Cmd::Cut, &ctx);
    assert_eq!(h.state().doc.lines.len(), 1);
    h.state_mut().run(Cmd::DddSend, &ctx);
    until(&mut h, "les projets", |h| h.state().send_stage() == "choix 2");
    h.state_mut().send_next(5);
    until(&mut h, "la vidéo", |h| h.state().send_stage() == "prete");
    h.state_mut().send_next(5);
    until(&mut h, "les identifiants", |h| h.state().doc.export_id().is_some());
    until(&mut h, "la fin", |h| h.state().send_stage().contains("est prête sur DDD"));
    h.state_mut().dialog = None;
    h.state_mut().goto(t0 + 200);
    h.state_mut().run(Cmd::Paste, &ctx);
    let ids: Vec<_> = h.state().doc.lines.iter().map(|l| l.ddd.as_ref().and_then(|d| d.id.clone())).collect();
    assert!(ids.len() == 2 && ids.iter().all(Option::is_some) && ids[0] != ids[1] && h.state().doc.lines.iter().any(|l| l.text == text), "{ids:?}");
    unlink(&mut h);
}

#[test]
fn a_lost_detection_is_given_up_after_a_day() {
    let Some((mut h, _s, ddd)) = linked("Réponse oubliée") else { return };
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::DddSend, &ctx);
    until(&mut h, "les projets", |h| h.state().send_stage() == "choix 2");
    h.state_mut().send_next(5);
    until(&mut h, "la vidéo", |h| h.state().send_stage() == "prete");
    h.state_mut().send_next(5);
    until(&mut h, "l'aperçu", |h| h.state().send_stage() == "accord 0");
    ddd.lock().unwrap().lose = vec!["import-detx"; 6];
    h.state_mut().send_next(5);
    until(&mut h, "la coupure", |h| h.state().send_stage().starts_with("echec"));
    ddd.lock().unwrap().forget_keys();
    h.state_mut().send_again();
    h.state_mut().send_next(5);
    until(&mut h, "le refus", |h| h.state().send_stage().contains("ne peuvent plus se retrouver"));
    assert!(!h.state().doc.is_marked() && App::sent_links().iter().any(|l| l.1.is_none()));
    h.state_mut().dialog = None;
    unlink(&mut h);
}

#[test]
fn takes_are_analysed_only_with_consent() {
    let Some((mut h, server, ddd)) = linked("Prises") else { return };
    let t0 = h.state().doc.header.timestamp;
    let ctx = h.ctx.clone();
    let asked = |s: &rythmeo_ddd::fake::Server| s.seen().iter().filter(|q| q.path.ends_with("analyses-de-prise")).count();
    let idle = |h: &mut H| (0..20).for_each(|_| h.step());
    // Au début de la séance, Rythmeo demande qui enregistre.
    h.state_mut().goto(t0 + 60);
    h.state_mut().run(Cmd::Record, &ctx);
    h.step();
    assert!(matches!(h.state().dialog, Some(crate::dialogs::Dialog::DddActor { record: true, .. })) && !h.state().rec.busy());
    shot(&mut h, "ddd-qui-enregistre");
    key_escape(&mut h);
    h.state_mut().session(Some("Zoé"));
    record(&mut h, 2.0, 99.0);
    let t = h.state().rec.takes[0].clone();
    assert_eq!(h.state().rec.actors[&t.id], "Zoé");
    h.state_mut().ask_analysis(&t.id);
    idle(&mut h);
    assert!(matches!(&h.state().dialog, Some(crate::dialogs::Dialog::DddConsent { name, known: true, .. }) if name == "Zoé") && asked(&server) == 0, "sans accord, rien ne part");
    shot(&mut h, "ddd-accord-voix");
    key_escape(&mut h);
    assert!(asked(&server) == 0 && h.state().settings.ddd_voices.is_empty());
    h.state_mut().consent(Some(t.id.clone()), "Zoé");
    until(&mut h, "l'analyse", |h| h.state().rec.analyses.contains_key(&t.id));
    shot(&mut h, "ddd-analyse");
    {
        let d = ddd.lock().unwrap();
        let (duration, words, len) = &d.takes[0];
        assert!((*duration - 1.0).abs() < 1e-6 && words == "Tu as entendu ?" && (44 + 48_000 * 3..=44 + 72_000 * 3).contains(len), "{duration} {words} {len}");
    }
    // Déjà analysée : elle ne repart pas.
    h.state_mut().ask_analysis(&t.id);
    idle(&mut h);
    assert_eq!(asked(&server), 1);
    // Sans moteur : la prise reste, avec « Réessayer ».
    h.state_mut().goto(t0 + 60);
    record(&mut h, 2.0, 2.4);
    let b = h.state().rec.takes.iter().find(|x| x.id != t.id).unwrap().id.clone();
    ddd.lock().unwrap().analysis = Some((503, "moteur_indisponible"));
    h.state_mut().ask_analysis(&b);
    until(&mut h, "le refus", |h| matches!(h.state().analysis_of(&b), crate::ddd::Row::Retry(_, None)));
    // Sans l'offre : les tarifs sont proposés.
    ddd.lock().unwrap().no_plan = true;
    h.state_mut().ask_analysis(&b);
    until(&mut h, "l'offre qui manque", |h| matches!(h.state().analysis_of(&b), crate::ddd::Row::Retry(_, Some(u)) if u.ends_with("/fr/tarifs")));
    shot(&mut h, "ddd-analyse-sans-offre");
    ddd.lock().unwrap().no_plan = false;
    // Sans minutes : les tarifs aussi, d'après l'en-tête et non le texte.
    ddd.lock().unwrap().analysis = Some((402, "quota_atteint"));
    h.state_mut().ask_analysis(&b);
    until(&mut h, "les minutes qui manquent", |h| matches!(h.state().analysis_of(&b), crate::ddd::Row::Retry(_, Some(_))));
    ddd.lock().unwrap().analysis = Some((422, "aucune_parole"));
    h.state_mut().ask_analysis(&b);
    until(&mut h, "le silence", |h| h.state().rec.analyses.contains_key(&b));
    assert!(matches!(h.state().analysis_of(&b), crate::ddd::Row::Text(t) if t == "Aucune parole entendue"));
    let nudges: Vec<_> = h.state().rec.takes.iter().map(|t| t.nudge).collect();
    assert_eq!(nudges, [0, 0], "rien n'est déplacé");
    // D'office : seulement la prise retenue, quand elle le devient.
    h.state_mut().settings.ddd_auto_analyse = true;
    let n = asked(&server);
    h.state_mut().goto(t0 + 60);
    record(&mut h, 2.0, 2.4);
    idle(&mut h);
    let c = h.state().rec.takes.iter().find(|x| x.id != t.id && x.id != b).unwrap().id.clone();
    assert!(asked(&server) == n && !h.state().rec.takes.iter().any(|x| x.id == c && x.kept));
    h.state_mut().with_store(|s| s.keep(&c, true));
    h.state_mut().auto_analysis(&c);
    until(&mut h, "l'analyse d'office", |h| h.state().rec.analyses.contains_key(&c));
    // Un autre comédien : l'accord de Zoé ne vaut pas pour lui.
    let n = asked(&server);
    h.state_mut().session(Some("Marc"));
    h.state_mut().goto(t0 + 60);
    record(&mut h, 2.0, 2.4);
    let m = h.state().rec.takes.iter().find(|x| h.state().rec.actors[&x.id] == "Marc").unwrap().id.clone();
    h.state_mut().with_store(|s| s.keep(&m, true));
    h.state_mut().auto_analysis(&m);
    idle(&mut h);
    assert!(asked(&server) == n && h.state().dialog.is_none(), "d'office, rien n'est demandé ni envoyé");
    h.state_mut().goto(t0 + 60);
    h.state_mut().session(Some("Zoé"));
    record(&mut h, 2.0, 2.4);
    let z = h.state().rec.takes.iter().find(|x| ![&t.id, &b, &c, &m].contains(&&x.id)).unwrap().id.clone();
    h.state_mut().session(Some("Marc"));
    h.state_mut().ask_analysis(&z);
    idle(&mut h);
    // L'accord suit la prise : celle de Zoé part pendant la séance de Marc.
    until(&mut h, "la prise de Zoé", |h| h.state().rec.analyses.contains_key(&z));
    assert!(asked(&server) == n + 1 && h.state().dialog.is_none());
    h.state_mut().ask_analysis(&m);
    h.step();
    assert!(matches!(&h.state().dialog, Some(crate::dialogs::Dialog::DddConsent { name, .. }) if name == "Marc"));
    key_escape(&mut h);
    // Une prise au comédien inconnu ne part pas d'office ; demandée, elle pose la question.
    h.state_mut().session(None);
    h.state_mut().goto(t0 + 60);
    record(&mut h, 2.0, 2.4);
    let u = h.state().rec.takes.iter().find(|x| !h.state().rec.actors.contains_key(&x.id)).unwrap().id.clone();
    h.state_mut().auto_analysis(&u);
    idle(&mut h);
    assert!(asked(&server) == n + 1 && h.state().dialog.is_none());
    h.state_mut().ask_analysis(&u);
    h.step();
    assert!(matches!(&h.state().dialog, Some(crate::dialogs::Dialog::DddConsent { known: false, .. })));
    key_escape(&mut h);
    // Même pendant la séance de Zoé, déjà d'accord : son nom n'est pas mis à sa place.
    h.state_mut().session(Some("Zoé"));
    h.state_mut().ask_analysis(&u);
    h.step();
    assert!(matches!(&h.state().dialog, Some(crate::dialogs::Dialog::DddConsent { known: false, name, .. }) if name.is_empty()));
    h.state_mut().consent(Some(u.clone()), "");
    idle(&mut h);
    assert!(asked(&server) == n + 1 && !h.state().rec.actors.contains_key(&u), "sans nom tapé, rien ne part");
    h.state_mut().dialog = None;
    // Accord retiré : rien ne part plus, même en automatique.
    h.state_mut().session(Some("zoé"));
    h.state_mut().withdraw_consent(" ZOÉ ");
    h.state_mut().goto(t0 + 60);
    record(&mut h, 2.0, 2.4);
    let last = h.state().rec.takes.iter().max_by_key(|x| x.created).unwrap().id.clone();
    h.state_mut().auto_analysis(&last);
    h.state_mut().goto(t0 + 60);
    record(&mut h, 2.0, 2.4);
    idle(&mut h);
    assert!(asked(&server) == n + 1 && h.state().settings.ddd_voices.is_empty() && h.state().dialog.is_none());
    h.state_mut().close_takes();
    assert!(h.state().rec.actor.is_none() && !h.state().rec.actor_asked, "une séance par document");
    unlink(&mut h);
}

#[test]
fn a_loop_is_analysed_line_by_line() {
    let Some((mut h, server, ddd)) = linked("Boucle") else { return };
    let t0 = h.state().doc.header.timestamp;
    h.state_mut().session(Some("Zoé"));
    // Une seconde phrase du rôle dans la boucle, plus loin.
    let mut l = h.state().doc.lines[0].clone();
    (l.track, l.text) = (1, "Dis ?".into());
    (l.signs[0].frame, l.signs[1].frame, l.signs[1].anchor) = (t0 + 80, t0 + 95, Some(5));
    h.state_mut().doc.lines.push(l);
    h.state_mut().rec.what = crate::rec::What::Loop;
    h.state_mut().goto(t0 + 60);
    record(&mut h, 2.0, 99.0);
    let t = h.state().rec.takes[0].clone();
    assert_eq!(t.parts.len(), 2);
    h.state_mut().settings.ddd_voices = vec!["Zoé".into()];
    ddd.lock().unwrap().analysis = Some((422, "aucune_parole"));
    h.state_mut().ask_analysis(&t.id);
    until(&mut h, "les deux lignes", |h| matches!(h.state().analysis_of(&t.id), crate::ddd::Row::Text(_)));
    let crate::ddd::Row::Text(text) = h.state().analysis_of(&t.id) else { panic!() };
    assert!(text.starts_with("Ligne 1 : Aucune parole entendue\nLigne 2 : Score 88"), "{text}");
    let n = server.seen().iter().filter(|q| q.path.ends_with("analyses-de-prise")).count();
    let d = ddd.lock().unwrap();
    // La première ligne s'arrête au début de la suivante, 0,2 s après sa fin.
    let first = server.seen().into_iter().find(|q| q.path.ends_with("analyses-de-prise")).and_then(|q| rythmeo_ddd::fake::part(&q, "prise")).unwrap().1.len();
    assert!(first.abs_diff(44 + 57_600 * 3) <= 6, "{first}");
    // La dernière va du début de la ligne à 0,5 s après sa fin.
    assert!(n == 2 && (44 + 52_700 * 3..=44 + 52_900 * 3).contains(&d.takes[0].2) && d.takes.len() == 1 && (d.takes[0].0 - 0.6).abs() < 1e-6 && d.takes[0].1 == "Dis ?", "{:?}", d.takes);
    drop(d);
    h.state_mut().close_takes();
    unlink(&mut h);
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
    h.state_mut().dialog = None;
    // Pour le site : la première boucle en vidéo carrée.
    if let Ok(d) = std::env::var("RYTHMEO_SHOTS") {
        use crate::movie::{BandAt, Options, Shape, Subtitles};
        let o = Options { mix: false, band: BandAt::Below, shape: Shape::Square, subtitles: Subtitles::None, ..Options::default() };
        h.state_mut().start_movie(PathBuf::from(d).join("6-export.mp4"), &o, Some((t0, t0 + 200)), &ctx);
        wait_export(&mut h);
    }
    h.state_mut().rec.mic = Some(rythmeo_media::mic::Mic::fake(48000));
    h.state_mut().rec.panel = true;
    h.state_mut().settings.rec_countdown = false;
    h.state_mut().track = 1;
    h.state_mut().goto(t0 + 80);
    record(&mut h, 2.8, 99.0);
    let id = h.state().rec.takes[0].id.clone();
    h.state_mut().rec.store.as_ref().unwrap().set_quality(&id, "", Some(-21.0), Some(-6.0)).unwrap();
    h.state_mut().rec.refresh();
    h.state_mut().run(Cmd::Record, &ctx);
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_millis(2600) {
        let wave = (0..480).map(|i| 0.2 * (i as f32 * 0.06).sin()).collect();
        h.state().rec.mic.as_ref().unwrap().feed(Instant::now(), wave);
        std::thread::sleep(Duration::from_millis(10));
        h.step();
    }
    shot(&mut h, "5-voix");
    h.state_mut().close_takes();
}

#[test]
fn page_keys_follow_the_frame_rate() {
    let mut h = harness(None);
    h.state_mut().doc.rate = rythmeo_core::Rate { fps: 30, drop: false };
    h.state_mut().goto(1000);
    key(&mut h, Key::PageDown, Modifiers::NONE);
    assert_eq!(h.state().transport.frame(), 1030);
    key(&mut h, Key::PageUp, Modifiers::SHIFT);
    assert_eq!(h.state().transport.frame(), 730);
}

#[test]
fn the_wheel_zoom_is_kept() {
    let mut h = harness(None);
    h.state_mut().settings.zoom = 8.0;
    h.state_mut().rythmo_action(crate::rythmo::Action::Zoom(1.25));
    assert_eq!(h.state().settings.zoom, 10.0);
    h.state_mut().rythmo_action(crate::rythmo::Action::Zoom(100.0));
    assert_eq!(h.state().settings.zoom, 40.0, "borné comme le zoom du clavier");
}

#[test]
fn a_digit_picks_the_role() {
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let t0 = dubbing(&mut h);
    // Le 2 est le deuxième rôle de la liste, telle qu'elle s'affiche.
    let second = Some(h.state().doc.roles[1].id.clone());
    h.state_mut().doc.lines[0].role = None;
    h.state_mut().track = 0;
    h.state_mut().goto(t0 + 60);
    h.state_mut().run(Cmd::Roles, &ctx);
    h.step();
    h.input_mut().events.push(Event::Text("2".into()));
    h.step();
    h.step();
    assert!(h.state().dialog.is_none(), "le chiffre valide");
    assert_eq!(h.state().doc.lines[0].role, second);
    assert_eq!(h.state().doc.lines.len(), 2, "le chiffre ne pose pas de signe");
}

#[test]
fn shift_k_replays_once_with_preroll() {
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let t0 = dubbing(&mut h);
    h.state_mut().settings.rec_preroll = 2.0;
    h.state_mut().track = 0;
    h.state_mut().goto(t0 + 60);
    h.state_mut().run(Cmd::ReplayLine, &ctx);
    // Phrase de t0+50 à t0+75 : deux secondes d'élan à 25 i/s, une demi-seconde après la fin.
    assert_eq!(h.state().transport.frame(), t0);
    assert!(h.state().transport.playing());
    h.state_mut().transport.seek((t0 + 88) as f64);
    h.step();
    assert!(!h.state().transport.playing(), "s'arrête après la fin");
    assert!(h.state().transport.frame() >= t0 + 87, "sans revenir en arrière");
    // Sans phrase sous la tête : rien ne joue.
    h.state_mut().goto(t0 + 300);
    h.state_mut().run(Cmd::ReplayLine, &ctx);
    assert!(!h.state().transport.playing());
}

#[test]
fn script_filter_keeps_matching_lines() {
    use crate::views::ScriptFilter;
    let mut h = harness(None);
    h.state_mut().goto(90000);
    h.state_mut().doc.header.timestamp = 90000;
    let t0 = dubbing(&mut h);
    let zoe = h.state().doc.lines[0].role.clone().unwrap();
    // Une troisième phrase, de Zoé, sans texte.
    h.state_mut().doc.lines.push(rythmeo_core::Line {
        role: Some(zoe.clone()),
        signs: vec![
            rythmeo_core::Sign { frame: t0 + 150, kind: SignKind::InOpen, anchor: None },
            rythmeo_core::Sign { frame: t0 + 175, kind: SignKind::OutOpen, anchor: None },
        ],
        ..Default::default()
    });
    h.state_mut().track = 0;
    h.state_mut().goto(t0 + 60);
    record(&mut h, 2.0, 99.0);
    assert_eq!(h.state().line_voice(0), Some(true));
    let shown = |h: &H, f: ScriptFilter| -> Vec<usize> { (0..h.state().doc.lines.len()).filter(|&i| h.state().script_shows_with(&f, i)).collect() };
    assert_eq!(shown(&h, ScriptFilter::All), [0, 1, 2]);
    assert_eq!(shown(&h, ScriptFilter::Role(zoe)), [0, 2]);
    assert_eq!(shown(&h, ScriptFilter::NoText), [2]);
    assert_eq!(shown(&h, ScriptFilter::NoVoice), [1, 2]);
    // Une prise enregistrée mais pas gardée ne compte pas.
    h.state_mut().rec.takes[0].kept = false;
    assert_eq!(shown(&h, ScriptFilter::NoVoice), [0, 1, 2]);
    h.state_mut().rec.takes[0].kept = true;
    assert_eq!(shown(&h, ScriptFilter::Role("inconnu".into())), [0, 1, 2], "rôle disparu : tout");
    h.state_mut().script_filter = ScriptFilter::Role(h.state().doc.lines[0].role.clone().unwrap());
    shot(&mut h, "script-filtre");
    h.state_mut().script_filter = ScriptFilter::NoText;
    assert!(h.state().script_shows(2) && !h.state().script_shows(0));
}

#[test]
fn session_progress_next_mute_and_plan() {
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    h.state_mut().goto(90000);
    h.state_mut().doc.header.timestamp = 90000;
    let t0 = dubbing(&mut h);
    let zoe = h.state().doc.lines[0].role.clone().unwrap();
    let malo = h.state().doc.lines[1].role.clone().unwrap();
    // Une troisième phrase de Zoé, plus loin.
    h.state_mut().doc.lines.push(rythmeo_core::Line {
        role: Some(zoe.clone()), text: "Écoute encore.".into(),
        signs: vec![
            rythmeo_core::Sign { frame: t0 + 150, kind: SignKind::InOpen, anchor: None },
            rythmeo_core::Sign { frame: t0 + 175, kind: SignKind::OutOpen, anchor: None },
        ],
        ..Default::default()
    });
    h.state_mut().track = 0;
    h.state_mut().goto(t0 + 60);
    record(&mut h, 2.0, 99.0);
    assert_eq!(h.state().progress(), vec![(malo.clone(), 0, 1), (zoe.clone(), 1, 2)], "dans l'ordre des rôles");
    let lp = h.state().doc.loops[0].number;
    assert_eq!(h.state().mute_lines(&zoe), vec![(Some(lp), vec![2])]);
    // Depuis la phrase enregistrée : la suivante sans voix du même rôle.
    h.state_mut().goto(t0 + 60);
    h.state_mut().run(Cmd::NextMute, &ctx);
    assert_eq!(h.state().transport.frame(), t0 + 150);
    // Plus rien après : on repart du début, et on reste sur la seule qui manque.
    h.state_mut().run(Cmd::NextMute, &ctx);
    assert_eq!(h.state().transport.frame(), t0 + 150);
    assert_eq!(shortcut_of(Key::N, Modifiers::COMMAND | Modifiers::SHIFT), Some(Cmd::NextMute));
    let plan = h.state().session_plan();
    assert!(plan.contains("Écoute encore.") && plan.contains("Rien du tout.") && !plan.contains("Tu as entendu"), "{plan}");
    assert!(plan.contains("Zoé") && plan.contains("1 phrase à enregistrer sur 2"), "{plan}");
}

fn shortcut_of(k: Key, m: Modifiers) -> Option<Cmd> {
    crate::command::shortcut(k, m, false)
}

#[test]
fn a_shortcut_is_changed_in_the_help_window() {
    use crate::command::CUSTOM;
    use crate::dialogs::Dialog;
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let (c, ca) = (Modifiers::COMMAND, Modifiers::COMMAND | Modifiers::ALT);
    h.state_mut().run(Cmd::Shortcuts, &ctx);
    h.step();
    let i = CUSTOM.iter().position(|x| x.1 == "Ctrl+G").unwrap();
    if let Some(Dialog::Shortcuts { capture, .. }) = &mut h.state_mut().dialog {
        *capture = Some(i);
    }
    h.press_key_modifiers(ca, Key::G);
    h.step();
    assert_eq!(h.state().settings.keys.get("Ctrl+G").map(String::as_str), Some("Ctrl+Alt+G"));
    assert_eq!(crate::command::key_label("Ctrl + G"), crate::command::shown("Ctrl+Alt+G"), "l'aide suit");
    shot(&mut h, "raccourcis");
    h.state_mut().dialog = None;
    key(&mut h, Key::G, c);
    assert!(h.state().dialog.is_none(), "l'ancienne combinaison ne fait plus rien");
    key(&mut h, Key::G, ca);
    assert!(matches!(h.state().dialog, Some(Dialog::Goto(_))));
    // Les réglages sont partagés par les essais : on remet l'origine.
    h.state_mut().settings.keys.clear();
    h.state().settings.save();
    crate::command::use_keys(&Default::default());
}

#[test]
fn a_whole_line_is_dragged_and_snaps() {
    use crate::rythmo::Action::*;
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let t0 = dubbing(&mut h);
    h.state_mut().settings.zoom = 2.0; // 8 pixels = 4 images
    h.state_mut().doc.add_shot(t0 + 60).unwrap();
    h.state_mut().doc.add_shot(t0 + 79).unwrap();
    // Phrase 50..75 tirée de 7 images : son début tombe à 3 images du plan de t0+60, il s'y colle.
    h.state_mut().rythmo_action(GrabLine(0));
    h.state_mut().rythmo_action(DragLine(7, false));
    assert_eq!(h.state().doc.lines[0].start(), t0 + 60);
    h.state_mut().rythmo_action(Drop);
    assert_eq!(h.state().doc.lines[0].text, "Tu as entendu ?");
    h.state_mut().run(Cmd::Undo, &ctx);
    assert_eq!(h.state().doc.lines[0].start(), t0 + 50, "un seul Ctrl + Z");
    // Fin de phrase (75) tirée à 77 : à 2 images du plan de t0+79, elle s'y colle ; avec Alt, non.
    h.state_mut().rythmo_action(GrabSign(0, 1));
    h.state_mut().rythmo_action(DragSign(t0 + 77, true));
    assert_eq!(h.state().doc.lines[0].last_frame(), t0 + 77);
    h.state_mut().rythmo_action(DragSign(t0 + 77, false));
    assert_eq!(h.state().doc.lines[0].last_frame(), t0 + 79);
    h.state_mut().rythmo_action(Drop);
}

#[test]
fn ctrl_drag_moves_the_line_under_the_mouse() {
    use eframe::egui::{PointerButton, Pos2};
    let mut h = harness(None);
    let t0 = dubbing(&mut h);
    h.state_mut().rec.panel = false;
    h.state_mut().settings.zoom = 2.0;
    h.state_mut().track = 0;
    h.state_mut().goto(t0 + 60);
    h.step();
    // Bande en bas de la fenêtre : piste 1 sous y ≈ 610, barre de synchro au quart de la largeur.
    let sync = 1360.0 * 0.25;
    let at = |f: i64| Pos2::new(sync + (f - 60) as f32 * 2.0, 610.0);
    let pos = h.state().transport.pos;
    let send = |h: &mut H, e: Event, m: Modifiers| {
        h.input_mut().modifiers = m;
        h.input_mut().events.push(e);
        h.step();
    };
    let ctrl = Modifiers::COMMAND;
    send(&mut h, Event::PointerMoved(at(65)), ctrl);
    send(&mut h, Event::PointerButton { pos: at(65), button: PointerButton::Primary, pressed: true, modifiers: ctrl }, ctrl);
    for k in 1..=10 {
        send(&mut h, Event::PointerMoved(at(65 + k)), ctrl);
    }
    send(&mut h, Event::PointerButton { pos: at(75), button: PointerButton::Primary, pressed: false, modifiers: ctrl }, ctrl);
    assert_eq!(h.state().doc.lines[0].start(), t0 + 60, "phrase avancée de 10 images");
    assert_eq!(h.state().transport.pos, pos, "la bande n'a pas défilé");
}

/// Glisse à la souris sur la piste 1, d'un décalage en pixels depuis la barre de synchro à un autre.
fn drag_band(h: &mut H, from: f32, to: f32, m: Modifiers) {
    use eframe::egui::{PointerButton, Pos2};
    let at = |x: f32| Pos2::new(1360.0 * 0.25 + x, 610.0);
    let events = [
        Event::PointerMoved(at(from)),
        Event::PointerButton { pos: at(from), button: PointerButton::Primary, pressed: true, modifiers: m },
        Event::PointerMoved(at(to)),
        Event::PointerButton { pos: at(to), button: PointerButton::Primary, pressed: false, modifiers: m },
    ];
    for e in events {
        h.input_mut().modifiers = m;
        h.input_mut().events.push(e);
        h.step();
    }
}

#[test]
fn a_line_being_typed_can_be_dragged() {
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let t0 = dubbing(&mut h);
    h.state_mut().rec.panel = false;
    h.state_mut().settings.zoom = 2.0;
    h.state_mut().track = 0;
    h.state_mut().goto(t0 + 60);
    h.state_mut().enter_edit(0);
    h.step();
    // La fin, à l'image 75, tirée de 10 images : le texte s'étire.
    drag_band(&mut h, 30.0, 50.0, Modifiers::ALT);
    assert_eq!((h.state().doc.lines[0].start(), h.state().doc.lines[0].last_frame()), (t0 + 50, t0 + 85));
    assert!(h.state().editing.is_none());
    h.state_mut().run(Cmd::Undo, &ctx);
    assert_eq!(h.state().doc.lines[0].last_frame(), t0 + 75);
}

#[test]
fn an_unfinished_line_dragged_by_its_sign_stops_before_the_next() {
    let mut h = harness(None);
    let t0 = dubbing(&mut h);
    h.state_mut().rec.panel = false;
    h.state_mut().settings.zoom = 2.0;
    h.state_mut().track = 0;
    let i = h.state_mut().doc.add_sign(0, t0 + 20, rythmeo_core::SignKind::InOpen).unwrap();
    h.state_mut().goto(t0 + 20);
    for (edit, from) in [(false, 1.0), (true, 1.0), (false, -4.0)] {
        h.state_mut().doc.move_line(i, t0 + 20).unwrap();
        if edit {
            h.state_mut().enter_edit(i);
        }
        h.step();
        // Pris sur son signe ou un peu à gauche, et lancé d'un coup au-delà de la phrase 50..75.
        drag_band(&mut h, from, 240.0, Modifiers::COMMAND | Modifiers::ALT);
        assert_eq!(h.state().doc.lines[i].start(), t0 + 49, "saisie {edit}, pris à {from}");
        assert!(h.state().doc.lines[i].is_open());
    }
}

/// Une phrase sans fin montre un signe de fin à tirer, au bout de son texte, même pendant la saisie.
#[test]
fn an_unfinished_line_is_stretched_by_its_end_handle() {
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let t0 = dubbing(&mut h);
    h.state_mut().rec.panel = false;
    h.state_mut().settings.zoom = 2.0;
    h.state_mut().track = 0;
    let i = h.state_mut().doc.add_sign(0, t0 + 200, SignKind::InOpen).unwrap();
    h.state_mut().goto(t0 + 200);
    h.step();
    // Sans texte, la poignée est à 24 pixels du début.
    drag_band(&mut h, 24.0, 100.0, Modifiers::ALT);
    assert_eq!(h.state().doc.lines[i].out(), Some(t0 + 250));
    h.state_mut().run(Cmd::Undo, &ctx);
    assert!(h.state().doc.lines[i].is_open());
    // Avec du texte en cours de saisie, elle est au bout du texte.
    h.state_mut().enter_edit(i);
    h.state_mut().keys.push(Event::Text("bonjour".into()));
    h.step();
    shot(&mut h, "fin-a-tirer");
    let x = (24..600).step_by(6).map(|x| x as f32).find(|&x| {
        h.state_mut().goto(t0 + 200);
        h.step();
        drag_band(&mut h, x, 700.0, Modifiers::ALT);
        !h.state().doc.lines[i].is_open()
    });
    assert!(x.is_some_and(|x| x > 40.0), "{x:?}");
    assert_eq!((h.state().doc.lines[i].start(), h.state().doc.lines[i].out()), (t0 + 200, Some(t0 + 550)));
    assert_eq!(h.state().doc.lines[i].text, "bonjour");
    h.state_mut().run(Cmd::Undo, &ctx);
    assert!(h.state().doc.lines[i].is_open());
    assert_eq!(h.state().doc.lines[i].text, "bonjour");
    // Une voisine toute proche : la poignée s'arrête avant elle.
    let (i, _) = h.state_mut().doc.move_sign(i, 0, t0 + 80).unwrap();
    h.state_mut().goto(t0 + 80);
    h.step();
    drag_band(&mut h, 30.0, 100.0, Modifiers::ALT);
    assert_eq!(h.state().doc.lines[i].out(), Some(t0 + 95));
}

/// La barre du bas change VO et VI d'un clic, et ne propose la VI que s'il y en a une.
#[test]
fn the_bar_switches_vo_and_vi() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(None);
    h.get_by_label("VI").click();
    h.run_steps(3);
    assert!(!h.state().vi, "sans fichier VI, rien ne change");
    h.state_mut().audio_file = Some(dir().join("vi.wav"));
    h.run_steps(3);
    h.get_by_label("VI").click();
    h.run_steps(3);
    assert!(h.state().vi);
    h.get_by_label("VO").click();
    h.run_steps(3);
    assert!(!h.state().vi);
}

/// Le volume se règle dans la barre, et suit Ctrl + +/−.
#[test]
fn the_bar_shows_and_sets_the_volume() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    h.state_mut().settings.volume = 1.0;
    h.state_mut().run(Cmd::Volume(-0.3), &ctx);
    h.run();
    assert_eq!(h.get_by_label("Volume").numeric_value(), Some(70.0));
    // Un clic au début du curseur baisse le son.
    let r = h.get_by_label("Volume").raw_bounds().unwrap();
    let at = eframe::egui::Pos2::new(r.x0 as f32 + 2.0, ((r.y0 + r.y1) / 2.0) as f32);
    for pressed in [true, false] {
        h.input_mut().events.push(Event::PointerMoved(at));
        h.input_mut().events.push(Event::PointerButton { pos: at, button: eframe::egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        h.run();
    }
    assert!(h.state().settings.volume < 0.2, "{}", h.state().settings.volume);
}

/// Taille de l'interface : tout s'agrandit, sans toucher aux raccourcis du volume.
#[test]
fn the_interface_can_be_enlarged() {
    let mut h = harness(None);
    h.state_mut().settings.ui_scale = 1.5;
    h.run();
    assert_eq!(h.ctx.zoom_factor(), 1.5);
    if std::env::var_os("RYTHMEO_SHOTS").is_some() {
        let t0 = dubbing(&mut h);
        h.state_mut().rec.panel = false;
        h.state_mut().audio_file = Some(dir().join("vi.wav"));
        h.state_mut().goto(t0 + 60);
        for (scale, contrast, name) in [(1.0, false, "bande-normale"), (1.25, true, "bande-contraste")] {
            h.state_mut().settings.ui_scale = scale;
            h.state_mut().settings.contrast = contrast;
            h.run_steps(3);
            shot(&mut h, name);
        }
    }
    h.state_mut().settings.ui_scale = 1.0;
    h.run();
    assert_eq!(h.ctx.zoom_factor(), 1.0);
}

/// Rouvrir le dernier projet : seulement si on le demande, sans fichier donné, et s'il existe encore.
#[test]
fn the_last_project_reopens_when_asked() {
    use crate::app::start_file;
    let d = dir().join("dernier.detx");
    std::fs::write(&d, "x").unwrap();
    let mut s = crate::settings::Settings::default();
    s.recent = vec![d.clone()];
    assert_eq!(start_file(None, &s), None, "décochée au départ");
    s.reopen_last = true;
    assert_eq!(start_file(None, &s), Some(d.clone()));
    let other = PathBuf::from("autre.detx");
    assert_eq!(start_file(Some(other.clone()), &s), Some(other), "le fichier ouvert d'un double-clic d'abord");
    std::fs::remove_file(&d).unwrap();
    assert_eq!(start_file(None, &s), None, "fichier disparu");
}

/// Au lancement, des boutons et les fichiers récents ; plus rien dès qu'un travail est ouvert.
#[test]
fn the_welcome_screen_guides_the_first_steps() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(None);
    let p = dir().join("accueil.detx");
    std::fs::write(&p, detx::store(&rythmeo_core::Document::new(), "essai")).unwrap();
    h.state_mut().settings.recent = vec![p.clone(), dir().join("disparu.detx")];
    h.run_steps(3);
    assert!(h.query_by_label("Ouvrir une vidéo ou un son…").is_some());
    assert!(h.query_by_label("Ouvrir un projet…").is_some());
    shot(&mut h, "accueil");
    h.get_by_label_contains("accueil.detx").click();
    h.run_steps(4);
    assert_eq!(h.state().path.as_deref(), Some(p.as_path()));
    assert!(h.query_by_label("Ouvrir un projet…").is_none(), "le projet ouvert prend la place");
}

/// La vue d'ensemble montre tout le film ; un clic y va.
#[test]
fn the_overview_goes_anywhere() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(None);
    let t0 = dubbing(&mut h);
    h.state_mut().rec.panel = false;
    h.run_steps(3);
    let (from, to) = h.state().film_range();
    assert!(from == t0 && to >= t0 + 125);
    let r = h.get_by_label("Vue d'ensemble").raw_bounds().unwrap();
    let at = eframe::egui::Pos2::new((r.x0 + (r.x1 - r.x0) * 0.5) as f32, ((r.y0 + r.y1) / 2.0) as f32);
    for pressed in [true, false] {
        h.input_mut().events.push(Event::PointerMoved(at));
        h.input_mut().events.push(Event::PointerButton { pos: at, button: eframe::egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        h.run_steps(1);
    }
    let mid = (from + to) / 2;
    assert!((h.state().transport.frame() - mid).abs() <= 1, "{} au lieu de {mid}", h.state().transport.frame());
    h.state_mut().settings.overview = false;
    h.run_steps(2);
    assert!(h.query_by_label("Vue d'ensemble").is_none());
}

/// La barre de signes pose les mêmes signes que les touches.
#[test]
fn the_sign_bar_places_signs() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(None);
    h.state_mut().goto(50);
    h.run_steps(3);
    h.get_by_label(SignKind::InOpen.label()).click();
    h.run_steps(3);
    h.state_mut().goto(80);
    h.get_by_label(SignKind::OutClose.label()).click();
    h.run_steps(3);
    let l = &h.state().doc.lines[0];
    assert_eq!((l.start(), l.out(), l.signs[1].kind), (50, Some(80), SignKind::OutClose));
    shot(&mut h, "barre-signes");
}

/// Un message reste jusqu'au prochain geste, puis se retrouve dans la liste.
#[test]
fn messages_wait_for_the_user() {
    let mut h = harness(None);
    h.state_mut().say("Le disque est plein.");
    h.state_mut().age_status(Duration::from_secs(60));
    h.run_steps(2);
    assert_eq!(h.state().status(), "Le disque est plein.", "personne n'a encore bougé");
    key(&mut h, Key::ArrowRight, Modifiers::ALT);
    h.run_steps(2);
    assert_eq!(h.state().status(), "");
    assert_eq!(h.state().messages.back().map(String::as_str), Some("Le disque est plein."));
}

/// Tous les textes de l'interface se lisent : 4,5 au moins, dans les deux thèmes.
#[test]
fn texts_have_enough_contrast() {
    use crate::views;
    use eframe::egui::Color32;
    fn lum(c: Color32) -> f32 {
        let f = |v: u8| { let v = v as f32 / 255.0; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }
    let ratio = |a: Color32, b: Color32| { let (a, b) = (lum(a), lum(b)); (a.max(b) + 0.05) / (a.min(b) + 0.05) };
    for (dark, contrast) in [(true, false), (false, false), (true, true), (false, true)] {
        let v = views::visuals(dark, contrast);
        for c in [v.warn_fg_color, v.error_fg_color].into_iter().filter(|_| contrast) {
            assert!(ratio(c, v.panel_fill) >= 7.0, "alerte, contraste renforcé, sombre {dark}");
        }
        // Fond d'une phrase choisie, mêlé au panneau.
        let picked = v.panel_fill.lerp_to_gamma(v.selection.bg_fill, views::PICKED);
        for (what, a, b) in [
            ("texte", v.text_color(), v.panel_fill), ("explication", views::note_color(dark), v.window_fill),
            ("phrase choisie", v.text_color(), picked), ("bouton principal", Color32::WHITE, views::PRIMARY),
            ("temps de la bande", crate::rythmo::time_color(dark), crate::rythmo::band_colors(dark).1),
        ] {
            assert!(ratio(a, b) >= 4.5, "{what}, sombre {dark} : {:.2}", ratio(a, b));
        }
    }
}

/// Ctrl + J et Ctrl + L font entendre une demi-seconde, puis la tête revient où elle était.
#[test]
fn half_a_second_around_a_sign() {
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let t0 = dubbing(&mut h);
    h.state_mut().goto(t0 + 50);
    h.state_mut().run(Cmd::ListenAround(-1), &ctx);
    assert!(h.state().transport.playing());
    let from = h.state().transport.frame();
    assert!((t0 + 37..=t0 + 39).contains(&from), "{from}");
    h.state_mut().run(Cmd::ListenAround(1), &ctx);
    assert!(h.state().transport.playing() && h.state().transport.frame() >= t0 + 50, "l'autre côté, depuis le même signe");
    let t = Instant::now();
    while h.state().transport.playing() && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    assert_eq!(h.state().transport.frame(), t0 + 50);
}

/// Maj + Entrée valide le texte et ouvre la phrase suivante.
#[test]
fn validate_and_go_to_the_next_line() {
    let mut h = harness(None);
    let t0 = dubbing(&mut h);
    h.state_mut().goto(t0 + 50);
    h.state_mut().enter_edit(0);
    text(&mut h, "!");
    key(&mut h, Key::Enter, Modifiers::SHIFT);
    assert_eq!(h.state().doc.lines[0].text, "Tu as entendu ?!");
    assert_eq!(h.state().editing.as_ref().map(|e| e.line), Some(1));
    assert_eq!(h.state().transport.frame(), t0 + 100);
    key(&mut h, Key::Enter, Modifiers::SHIFT);
    assert!(h.state().editing.is_none(), "après la dernière, la saisie se ferme");
}

/// Note et texte VO : dans la boîte, dans le filtre, et d'un seul Ctrl + Z.
#[test]
fn a_line_has_a_note_and_its_original_text() {
    use crate::dialogs::Dialog;
    use crate::views::ScriptFilter;
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let t0 = dubbing(&mut h);
    h.state_mut().rec.panel = false;
    h.state_mut().goto(t0 + 60);
    h.state_mut().run(Cmd::LineNotes, &ctx);
    h.run_steps(2);
    let Some(Dialog::LineNotes { note, vo, .. }) = &mut h.state_mut().dialog else { panic!("boîte attendue") };
    *note = "Vérifier le tutoiement".into();
    *vo = "Did you hear that?".into();
    shot(&mut h, "note-vo");
    let d = h.state_mut().dialog.take().unwrap();
    h.state_mut().accept(d);
    assert_eq!((h.state().doc.lines[0].note.as_str(), h.state().doc.lines[0].vo.as_str()), ("Vérifier le tutoiement", "Did you hear that?"));
    assert!(h.state().script_shows_with(&ScriptFilter::Noted, 0) && !h.state().script_shows_with(&ScriptFilter::Noted, 1));
    h.state_mut().doc.lines[1].text = "Rien du tout, je te l'ai déjà dit mille fois.".into();
    h.run_steps(2);
    shot(&mut h, "debit-vo");
    h.state_mut().doc.lines[1].text = "Rien du tout.".into();
    h.state_mut().run(Cmd::Undo, &ctx);
    assert!(h.state().doc.lines[0].note.is_empty());
}

/// Des sous-titres de la version originale se rangent en face des phrases.
#[test]
fn subtitles_can_fill_the_original_text() {
    use crate::dialogs::Dialog;
    let mut h = harness(None);
    dubbing(&mut h);
    let p = dir().join("vo.srt");
    std::fs::write(&p, "1\n00:00:02,000 --> 00:00:03,000\nDid you hear that?\n\n2\n00:00:04,100 --> 00:00:05,000\nNothing at all.\n").unwrap();
    h.state_mut().import_subtitles(Some(&p));
    let Some(Dialog::Subtitles { vo, .. }) = &mut h.state_mut().dialog else { panic!("boîte attendue") };
    *vo = true;
    let d = h.state_mut().dialog.take().unwrap();
    h.state_mut().accept(d);
    assert_eq!(h.state().doc.lines.len(), 2, "aucune phrase ajoutée");
    assert_eq!(h.state().doc.lines[1].vo, "Nothing at all.");
}

/// Répéter : la bande défile avec l'élan, sans micro ni prise, puis revient.
#[test]
fn a_rehearsal_records_nothing() {
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let t0 = dubbing(&mut h);
    h.state_mut().rec.mic = None;
    h.state_mut().track = 0;
    h.state_mut().goto(t0 + 60);
    h.state_mut().run(Cmd::Rehearse, &ctx);
    assert!(h.state().rec.busy() && h.state().transport.playing());
    assert!(h.state().film_time(h.state().transport.pos) < 2.0, "l'élan d'abord");
    h.run_steps(1);
    shot(&mut h, "repetition");
    let t = Instant::now();
    while h.state().rec.busy() && t.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    assert!(!h.state().rec.busy() && !h.state().transport.playing());
    assert_eq!(h.state().transport.frame(), t0 + 50, "retour au début de la phrase");
    assert!(h.state().rec.takes.is_empty());
}

/// Changer le texte d'une phrase rend sa voix « à refaire » ; revenir au texte, ou le confirmer, la rend bonne.
#[test]
fn a_changed_text_asks_for_a_new_take() {
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    h.state_mut().goto(90000);
    h.state_mut().doc.header.timestamp = 90000;
    let t0 = dubbing(&mut h);
    h.state_mut().track = 0;
    h.state_mut().goto(t0 + 60);
    record(&mut h, 2.0, 99.0);
    assert_eq!(h.state().line_voice(0), Some(true));
    h.state_mut().edit(|d| { d.lines[0].text = "Tu as bien entendu ?".into(); Ok(()) });
    assert_eq!(h.state().line_voice(0), Some(false), "à refaire");
    assert_eq!(h.state().progress()[0].1, 0);
    h.run_steps(2);
    shot(&mut h, "a-refaire");
    h.state_mut().run(Cmd::Undo, &ctx);
    assert_eq!(h.state().line_voice(0), Some(true));
    h.state_mut().edit(|d| { d.lines[0].text = "Tu as entendu, toi ?".into(); Ok(()) });
    let id = h.state().rec.takes[0].id.clone();
    h.state_mut().confirm_text(&id);
    assert_eq!(h.state().line_voice(0), Some(true), "confirmée telle quelle");
    // Réécouter la prise retenue.
    h.state_mut().goto(t0 + 60);
    h.state_mut().run(Cmd::Relisten, &ctx);
    assert!(h.state().transport.playing() && h.state().rec.solo.is_some());
    h.state_mut().stop();
    h.state_mut().close_takes();
}

/// L'écran comédien annonce la réplique suivante, celle du rôle mis en avant s'il y en a un.
#[test]
fn the_actor_screen_announces_the_next_line() {
    let mut h = harness(None);
    let t0 = dubbing(&mut h);
    h.state_mut().goto(t0);
    assert_eq!(h.state().next_for_actor(), Some(0));
    h.state_mut().actor_role = h.state().doc.lines[1].role.clone();
    assert_eq!(h.state().next_for_actor(), Some(1));
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::ActorScreen(None), &ctx);
    h.run_steps(3);
    shot(&mut h, "replique-suivante");
    h.state_mut().settings.dark = false;
    shot(&mut h, "comedien-clair");
    h.state_mut().goto(t0 + 110);
    assert_eq!(h.state().next_for_actor(), None);
}

/// Plan de séance pour tableur, avec le temps estimé par rôle dans la page.
#[test]
fn the_session_plan_opens_in_a_spreadsheet() {
    let mut h = harness(None);
    dubbing(&mut h);
    h.state_mut().doc.lines[1].text = "=Rien ; du tout".into();
    h.state_mut().settings.plan_rate = 2;
    let t = h.state().session_sheet();
    let rows: Vec<&str> = t.lines().collect();
    assert_eq!(rows[0], "\u{feff}Rôle;Boucle;Timecode;Durée (s);Texte;Note");
    assert_eq!(rows[2], "Zoé;1;00:00:02:00;1,0;Tu as entendu ?;");
    assert_eq!(rows[1], "Malo;1;00:00:04:00;1,0;\"'=Rien ; du tout\";", "ni formule, ni colonne de trop");
    assert!(h.state().session_plan().contains("environ 30 min"), "une phrase, à deux par heure");
}

/// La sortie choisie dans les préférences est celle qui s'ouvre ; débranchée, celle de l'ordinateur la remplace.
#[test]
fn the_sound_output_can_be_chosen() {
    use rythmeo_media::audio::{outputs, AudioOut};
    let Some(last) = outputs().into_iter().rev().find(|n| AudioOut::open(Some(n)).is_ok_and(|a| !a.moved(Some(n)))) else { return };
    let mut h = harness(None);
    h.state_mut().settings.output_name = Some(last.clone());
    h.state_mut().check_sound();
    assert!(!h.state().audio.as_ref().unwrap().moved(Some(&last)));
    if AudioOut::new().is_ok() {
        assert!(AudioOut::open(Some("Sortie débranchée")).is_ok_and(|a| !a.moved(Some("Sortie débranchée"))));
    }
}

/// Rythmeo part, se cale et s'arrête avec la station, quelle que soit sa cadence.
#[test]
fn an_external_timecode_is_followed() {
    use rythmeo_media::{ltc::Tc, sync::Follower};
    let mut h = harness(None);
    h.state_mut().goto(90000);
    h.state_mut().doc.header.timestamp = 90000;
    let tc = |f: i64| Tc { h: 1, m: 0, s: (f / 24) as u8, f: (f % 24) as u8, fps: 24, drop: false };
    assert_eq!(h.state().frame_of_tc(tc(12)), Some(90012.5), "la moitié d'une seconde, à 24 comme à 25");
    h.state_mut().chase = Some(crate::sync::Chase::new(Follower::fake()));
    // Un timecode isolé place la tête, sans lire.
    let start = Instant::now();
    h.state().chase.as_ref().unwrap().link.feed(tc(240), start);
    h.step();
    assert!(!h.state().transport.playing() && h.state().transport.frame() == 90250);
    // La station lit pendant deux secondes, à partir de la cinquième.
    let begin = Instant::now();
    let mut sent = -1;
    while begin.elapsed() < Duration::from_millis(2600) {
        let f = (begin.elapsed().as_secs_f64() * 24.0) as i64;
        if f > sent && f < 48 {
            sent = f;
            h.state().chase.as_ref().unwrap().link.feed(tc(120 + f), begin + Duration::from_secs_f64(f as f64 / 24.0));
        }
        // La position est prise pendant l'image : sa durée, longue sur une machine lente, n'est pas un écart.
        let from = 90125.0 + begin.elapsed().as_secs_f64() * 25.0;
        h.step();
        if f == 40 {
            let to = 90125.0 + begin.elapsed().as_secs_f64() * 25.0;
            let pos = h.state().transport.pos;
            assert!(h.state().transport.playing() && pos > from - 2.5 && pos < to + 2.5, "{pos} au lieu de {from} à {to}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!h.state().transport.playing(), "la station s'est arrêtée");
}

/// Un retard isolé au départ se rattrape sans prendre d'avance.
#[test]
fn a_late_start_does_not_run_ahead_of_the_station() {
    use rythmeo_media::{ltc::Tc, sync::Follower};
    let mut h = harness(None);
    h.state_mut().doc.header.timestamp = 90000;
    h.state_mut().chase = Some(crate::sync::Chase::new(Follower::fake()));
    let begin = Instant::now();
    let (mut sent, mut late) = (-1, false);
    let mut ahead = f64::MIN;
    while begin.elapsed() < Duration::from_millis(1200) {
        let f = (begin.elapsed().as_secs_f64() * 25.0) as i64;
        if f > sent {
            sent = f;
            h.state().chase.as_ref().unwrap().link.feed(Tc { h: 1, m: 0, s: (f / 25) as u8, f: (f % 25) as u8, fps: 25, drop: false }, begin + Duration::from_secs_f64(f as f64 / 25.0));
        }
        h.step();
        if h.state().transport.playing() && !std::mem::replace(&mut late, true) {
            let pos = h.state().transport.pos;
            h.state_mut().transport.seek(pos - 5.0);
        }
        // Avance mesurée contre la fin de l'image, pour qu'une machine lente ne compte pas.
        ahead = ahead.max(h.state().transport.pos - 90000.0 - begin.elapsed().as_secs_f64() * 25.0);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(late && ahead < 1.5, "{ahead} images d'avance");
    assert!((h.state().transport.pos - 90000.0 - begin.elapsed().as_secs_f64() * 25.0).abs() < 5.0, "rattrapé");
}

/// Une nouvelle version du film : les phrases vont avec leur scène, et tout s'annule d'un coup.
#[test]
fn a_new_cut_is_followed() {
    use crate::dialogs::Dialog;
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let t0 = dubbing(&mut h);
    let before = h.state().doc.clone();
    // Cinquante images entrent au début ; la seconde phrase est dans une scène coupée.
    let d = Dialog::Conform { path: dir().join("absente.mp4"), scenes: vec![(t0, t0 + 90, t0 + 50)], gone: 1, check: 0 };
    h.state_mut().dialog = Some(Dialog::Conform { path: dir().join("absente.mp4"), scenes: vec![(t0, t0 + 90, t0 + 50), (t0 + 140, t0 + 900, t0 + 120)], gone: 1, check: 2 });
    h.run_steps(2);
    shot(&mut h, "montage");
    h.state_mut().dialog = None;
    h.state_mut().accept(d);
    assert_eq!(h.state().doc.lines.len(), 1);
    assert_eq!(h.state().doc.lines[0].start(), t0 + 100);
    h.state_mut().opening_media = None;
    h.state_mut().run(Cmd::Undo, &ctx);
    assert_eq!(h.state().doc.lines, before.lines);
}

/// Un lecteur d'écran lit la bande, la liste et les messages.
#[test]
fn the_band_speaks_to_a_screen_reader() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(None);
    let t0 = dubbing(&mut h);
    h.state_mut().doc.lines[0].vo = "Did you hear that?".into();
    h.state_mut().goto(t0 + 60);
    h.run_steps(2);
    assert!(h.query_by_label("Bande, piste 1, 00:00:02:10. Zoé : Tu as entendu ?. VO : Did you hear that?").is_some());
    assert!(h.query_by_label("Malo, 00:00:04:00, Rien du tout.").is_some());
    h.state_mut().goto(t0 + 80);
    h.run_steps(2);
    assert!(h.query_by_label("Bande, piste 1, 00:00:03:05. Aucune phrase ici.").is_some());
    h.state_mut().say("Le disque est plein.");
    h.run_steps(2);
    assert!(h.query_by_label("Le disque est plein.").is_some());
}

#[test]
fn undo_during_a_line_drag_ends_the_drag_first() {
    use crate::rythmo::Action::*;
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let t0 = dubbing(&mut h);
    // La dernière phrase, tirée avec Ctrl tenu : Ctrl + Z est à une touche.
    h.state_mut().rythmo_action(GrabLine(1));
    h.state_mut().rythmo_action(DragLine(20, true));
    assert_eq!(h.state().doc.lines[1].start(), t0 + 120);
    h.state_mut().run(Cmd::Undo, &ctx);
    assert_eq!(h.state().doc.lines[1].start(), t0 + 100, "le glisser est défait");
    // La souris bouge encore : rien ne plante, rien ne bouge.
    h.state_mut().rythmo_action(DragLine(40, true));
    h.state_mut().rythmo_action(Drop);
    assert_eq!(h.state().doc.lines[1].start(), t0 + 100);
    h.state_mut().run(Cmd::Redo, &ctx);
    assert_eq!(h.state().doc.lines[1].start(), t0 + 120, "l'historique reste dans l'ordre");
}

#[test]
fn recent_files_are_not_checked_on_every_frame() {
    let mut h = harness(None);
    let p = dir().join("recent-essai.detx");
    std::fs::write(&p, "x").unwrap();
    h.state_mut().settings.recent = vec![p.clone(), PathBuf::from(r"\\serveur-absent\partage\film.detx")];
    // Un chemin réseau n'est pas interrogé : un partage hors ligne bloquerait le menu.
    assert_eq!(h.state().recent_present(), [true, true]);
    std::fs::remove_file(&p).unwrap();
    assert_eq!(h.state().recent_present(), [true, true], "gardé quelques secondes, pas relu à chaque image");
}

#[test]
fn caps_lock_does_not_change_k() {
    let mut h = harness(None);
    let t0 = dubbing(&mut h);
    let press = |h: &mut H, t: &str, m: Modifiers| {
        h.state_mut().goto(t0 + 60);
        h.state_mut().keys.push(Event::Key { key: Key::K, physical_key: None, pressed: true, repeat: false, modifiers: m });
        h.state_mut().keys.push(Event::Text(t.into()));
        h.step();
        let looping = h.state().repeat.is_some();
        assert!(h.state().transport.playing());
        h.state_mut().stop();
        looping
    };
    h.state_mut().track = 0;
    assert!(press(&mut h, "K", Modifiers::NONE), "Verr. Maj : K boucle");
    assert!(!press(&mut h, "k", Modifiers::SHIFT), "Verr. Maj et Maj : une fois");
    assert!(!press(&mut h, "K", Modifiers::SHIFT));
    assert!(press(&mut h, "k", Modifiers::NONE));
}

#[test]
fn a_line_already_on_a_shot_stays_there() {
    use crate::rythmo::Action::*;
    let mut h = harness(None);
    let t0 = dubbing(&mut h);
    h.state_mut().settings.zoom = 2.0; // 8 pixels = 4 images
    // Phrase 50..75 : début sur un plan, fin à 3 images d'un autre.
    h.state_mut().doc.add_shot(t0 + 50).unwrap();
    h.state_mut().doc.add_shot(t0 + 78).unwrap();
    h.state_mut().rythmo_action(GrabLine(0));
    h.state_mut().rythmo_action(DragLine(0, false));
    h.state_mut().rythmo_action(Drop);
    assert_eq!(h.state().doc.lines[0].start(), t0 + 50);
}

#[test]
fn another_project_shows_the_whole_script() {
    use crate::views::ScriptFilter;
    let mut h = harness(None);
    h.state_mut().script_filter = ScriptFilter::NoText;
    h.state_mut().dirty = false;
    h.state_mut().new_document();
    assert!(h.state().script_filter == ScriptFilter::All);
}

/// La prise suit sa phrase, et Annuler la ramène ; rien n'est écrit avant d'enregistrer le document.
#[test]
fn takes_follow_their_line() {
    use crate::rythmo::Action::*;
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    h.state_mut().goto(90000);
    h.state_mut().doc.header.timestamp = 90000;
    let t0 = dubbing(&mut h);
    h.state_mut().track = 0;
    h.state_mut().goto(t0 + 60);
    record(&mut h, 2.0, 99.0);
    let start = h.state().rec.takes[0].start;
    let at = |h: &H| (h.state().rec.takes[0].from, h.state().line_voice(0));
    assert_eq!(at(&h), (2.0, Some(true)));
    h.state_mut().rythmo_action(GrabLine(0));
    h.state_mut().rythmo_action(DragLine(25, true));
    h.state_mut().rythmo_action(Drop);
    assert_eq!(at(&h), (3.0, Some(true)));
    assert!((h.state().rec.takes[0].start - start - 1.0).abs() < 1e-9, "le son aussi");
    h.state_mut().run(Cmd::Undo, &ctx);
    assert_eq!(at(&h), (2.0, Some(true)));
    h.state_mut().run(Cmd::Redo, &ctx);
    assert_eq!(at(&h), (3.0, Some(true)));
    // Décaler toute la rythmo.
    h.state_mut().run(Cmd::Shift, &ctx);
    if let Some(crate::dialogs::Dialog::Shift { before, .. }) = &mut h.state_mut().dialog {
        assert_eq!(before.lines[0].start(), t0 + 75);
    }
    h.state_mut().doc.shift_all(50).unwrap();
    let d = h.state_mut().dialog.take().unwrap();
    h.state_mut().accept(d);
    assert_eq!(at(&h), (5.0, Some(true)));
    // Tirer un signe, ou changer le timestamp, ne déplace pas la voix.
    h.state_mut().rythmo_action(GrabSign(0, 1));
    h.state_mut().rythmo_action(DragSign(t0 + 160, true));
    h.state_mut().rythmo_action(Drop);
    assert_eq!(at(&h).0, 5.0);
    h.state_mut().edit(|d| {
        d.header.timestamp -= 25;
        Ok(())
    });
    h.state_mut().run(Cmd::Undo, &ctx);
    assert_eq!(at(&h).0, 5.0);
    h.state_mut().close_takes();
}

/// Une boucle dont une seule phrase bouge reste où elle est.
#[test]
fn a_loop_take_moves_only_as_a_whole() {
    use crate::rythmo::Action::*;
    let mut h = harness(None);
    h.state_mut().goto(90000);
    h.state_mut().doc.header.timestamp = 90000;
    let t0 = dubbing(&mut h);
    h.state_mut().doc.lines[1].role = h.state().doc.lines[0].role.clone();
    h.state_mut().rec.what = crate::rec::What::Loop;
    h.state_mut().track = 0;
    h.state_mut().goto(t0 + 60);
    record(&mut h, 2.0, 99.0);
    assert_eq!(h.state().rec.takes[0].parts.len(), 2);
    let from = h.state().rec.takes[0].from;
    h.state_mut().rythmo_action(GrabLine(1));
    h.state_mut().rythmo_action(DragLine(10, true));
    h.state_mut().rythmo_action(Drop);
    assert_eq!(h.state().rec.takes[0].from, from);
    assert!(h.state().status().contains("boucle"), "{}", h.state().status());
    h.state_mut().edit(|d| d.shift_all(25));
    assert_eq!(h.state().rec.takes[0].from, from + 1.0);
    h.state_mut().close_takes();
}

/// Les passages sonores deviennent des phrases vides, à cocher, annulables en une fois.
#[test]
fn lines_are_proposed_from_the_sound() {
    use crate::dialogs::Dialog;
    let sound = "aevalsrc='if(between(t,1,2)+between(t,4,5.5)+between(t,8,9),0.5*sin(440*2*PI*t),0)':d=11";
    let Some(p) = generate("phrases.mkv", &[&PICTURE[..], &["-f", "lavfi", "-i", sound, "-c:v", "ffv1", "-c:a", "flac"]].concat()) else { return };
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::DetectLines, &ctx);
    h.step();
    assert!(h.state().dialog.is_none(), "sans son, un message");
    open_media(&mut h, &p);
    // Forme d'onde masquée : le son est analysé quand même.
    h.state_mut().settings.waveform = false;
    let t0 = h.state().doc.header.timestamp;
    for (f, k) in [(t0 + 100, "2"), (t0 + 138, "3")] {
        h.state_mut().goto(f);
        text(&mut h, k);
    }
    h.state_mut().run(Cmd::DetectLines, &ctx);
    until(&mut h, "les phrases proposées", |h| h.state().dialog.is_some());
    shot(&mut h, "phrases-du-son");
    assert_eq!(h.state().doc.lines.len(), 1, "rien sans accord");
    let d = h.state_mut().dialog.take().unwrap();
    let Dialog::Proposals(list) = &d else { panic!() };
    assert!(list.len() == 2 && list.iter().all(|l| l.0 && l.1.text.is_empty()), "{list:?}");
    h.state_mut().accept(d);
    let l: Vec<_> = h.state().doc.lines.iter().map(|l| (l.start() - t0, l.last_frame() - t0, l.role.is_none())).collect();
    assert!(l.len() == 3 && (l[0].0 - 25).abs() <= 3 && (l[0].1 - 50).abs() <= 4 && (l[2].0 - 200).abs() <= 3 && l[0].2, "{l:?}");
    h.state_mut().run(Cmd::Undo, &ctx);
    assert_eq!(h.state().doc.lines.len(), 1);
    h.step();
    assert!(h.state().wave.is_none(), "l'onde reste masquée");
    h.state_mut().settings.waveform = true;
}

/// Une sortie son qui s'ouvre mais ne joue jamais n'empêche pas de travailler : l'image avance, et on le dit.
#[test]
fn a_dead_output_does_not_freeze_the_picture() {
    let Some(v) = video() else { return };
    let mut h = harness(None);
    open_media(&mut h, &v);
    wait_video(&mut h);
    h.state_mut().settings.output_name = Some(rythmeo_media::audio::DEAF.into());
    h.state_mut().check_sound();
    if h.state().audio.is_none() {
        return eprintln!("pas de carte son");
    }
    let run = |h: &mut H, ms: u64| {
        let (t, from) = (Instant::now(), h.state().transport.pos);
        while t.elapsed() < Duration::from_millis(ms) {
            h.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        h.state().transport.pos - from
    };
    h.state_mut().play(1.0);
    let n = run(&mut h, 2500);
    assert!((25.0..=63.0).contains(&n), "après 2,5 s : {n} images");
    assert!(h.state().status().contains("ne répond pas"), "{}", h.state().status());
    // La lecture suivante n'attend plus du tout.
    h.state_mut().stop();
    h.state_mut().play(1.0);
    let n = run(&mut h, 600);
    assert!(n >= 12.0, "après 0,6 s : {n} images");
}

/// Ctrl + K : taper un bout de nom, Entrée, et la commande est lancée ; les commandes grisées n'y sont pas.
#[test]
fn any_command_is_found_by_its_name() {
    let mut h = harness(None);
    key(&mut h, Key::K, Modifiers::COMMAND);
    h.run_steps(3);
    let Some(crate::dialogs::Dialog::Palette { all, .. }) = &h.state().dialog else { panic!("pas de recherche") };
    assert!(all.len() > 90, "{} commandes", all.len());
    assert!(all.iter().any(|e| e.path == "Fichier › Exporter" && e.cmd == Cmd::ExportScript));
    assert!(!all.iter().any(|e| e.cmd == Cmd::Undo), "rien à annuler : absente");
    let shown = h.state().show_grid;
    if let Some(crate::dialogs::Dialog::Palette { query, .. }) = &mut h.state_mut().dialog {
        *query = "GRILLE".into();
    }
    h.run_steps(2);
    shot(&mut h, "commandes");
    h.input_mut().events.push(Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    assert!(h.state().dialog.is_none());
    assert_ne!(h.state().show_grid, shown);
}

/// Le correcteur de l'ordinateur signale un mot, le corrige, et laisse passer le nom d'un rôle.
#[test]
fn unknown_words_are_shown_and_corrected() {
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let t0 = dubbing(&mut h);
    h.state_mut().settings.spell = true;
    h.state_mut().goto(t0 + 50);
    let line = h.state().current_line().expect("une phrase");
    let n = h.state().doc.lines[line].text.chars().count();
    h.state_mut().doc.replace_text(line, 0..n, "Il a mangé des bananess hier");
    let t = Instant::now();
    while h.state().misses(line).is_empty() && !h.state().speller.borrow().missing && t.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(10));
    }
    if h.state().speller.borrow().missing {
        return eprintln!("pas de dictionnaire français");
    }
    let m = h.state().misses(line)[0];
    assert_eq!((m.from, m.to), (15, 23));
    shot(&mut h, "orthographe");
    h.state_mut().run(Cmd::Verify, &ctx);
    let Some(crate::dialogs::Dialog::Verify(list)) = &h.state().dialog else { panic!("rien à vérifier") };
    assert!(list.iter().any(|p| p.line == Some(line) && p.message() == "Mot inconnu : « bananess »."));
    h.state_mut().run(Cmd::Respell { line, from: m.from, to: m.to, text: "bananes".into() }, &ctx);
    assert_eq!(h.state().doc.lines[line].text, "Il a mangé des bananes hier");
    h.state_mut().run(Cmd::Undo, &ctx);
    h.state_mut().doc.add_role("Bananess").unwrap();
    assert!(h.state().misses(line).is_empty(), "un nom de rôle n'est pas une faute");
}

/// Ctrl + T lit la phrase, et lancer le film la fait taire.
#[test]
fn the_line_is_read_aloud() {
    let mut h = harness(None);
    let t0 = dubbing(&mut h);
    h.state_mut().goto(t0 + 50);
    key(&mut h, Key::T, Modifiers::COMMAND);
    let line = h.state().current_line().expect("une phrase");
    assert_eq!(h.state().voice.last, h.state().doc.lines[line].clean_text());
    h.state_mut().play(1.0);
    assert!(h.state().voice.last.is_empty(), "la voix ne couvre pas le film");
}

/// Clics de la souris sur la bande, à `x` pixels du repère, dans la première piste.
fn click_band(h: &mut H, x: f32, times: usize, m: Modifiers) {
    use eframe::egui::{PointerButton, Pos2};
    let pos = Pos2::new(1360.0 * 0.25 + x, 610.0);
    // Un clic isolé ne doit pas passer pour la suite du précédent.
    for _ in 0..30 {
        h.step();
    }
    h.input_mut().modifiers = m;
    h.input_mut().events.push(Event::PointerMoved(pos));
    h.step();
    // Une image d'essai dure un quart de seconde : les deux clics d'un double-clic y tiennent.
    h.input_mut().events.extend([true, false].into_iter().cycle().take(2 * times)
        .map(|pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: m }));
    h.step();
    h.input_mut().modifiers = Modifiers::NONE;
}

#[test]
fn the_mouse_places_the_caret_and_selects() {
    let mut h = harness(None);
    let t0 = dubbing(&mut h);
    h.state_mut().rec.panel = false;
    h.state_mut().settings.zoom = 10.0;
    h.state_mut().track = 0;
    h.state_mut().goto(t0 + 50);
    h.state_mut().enter_edit(0);
    h.step();
    let carets = |h: &H| h.state().editing.as_ref().map(|e| (e.sel, e.caret));
    // « Tu as entendu ? » occupe 250 pixels.
    click_band(&mut h, 120.0, 1, Modifiers::NONE);
    let (sel, middle) = carets(&h).unwrap();
    assert!(sel == middle && (5..=10).contains(&middle), "{middle}");
    click_band(&mut h, 160.0, 1, Modifiers::SHIFT);
    let (sel, end) = carets(&h).unwrap();
    assert!(sel == middle && end > middle, "Maj + clic étend : {sel}, {end}");
    click_band(&mut h, 120.0, 2, Modifiers::NONE);
    assert_eq!(h.state().selected_text().as_deref(), Some("entendu"));
    drag_band(&mut h, 60.0, 180.0, Modifiers::NONE);
    let (a, b) = carets(&h).unwrap();
    assert!(a + 4 < b, "glisser sélectionne : {a}, {b}");
    shot(&mut h, "selection-souris");
    // Double-clic sur une phrase fermée : elle s'ouvre, curseur sous la souris.
    h.state_mut().leave_edit();
    click_band(&mut h, 120.0, 2, Modifiers::NONE);
    assert_eq!(carets(&h), Some((middle, middle)));
}

#[test]
fn typing_is_undone_word_by_word() {
    let mut h = harness(None);
    dubbing(&mut h);
    h.state_mut().enter_edit(0);
    key(&mut h, Key::A, CTRL);
    text(&mut h, "Un petit mot");
    let now = |h: &H| h.state().doc.lines[0].text.clone();
    let word = if cfg!(target_os = "macos") { Modifiers::ALT } else { CTRL };
    key(&mut h, Key::Backspace, word);
    assert_eq!(now(&h), "Un petit ");
    key(&mut h, Key::Home, Modifiers::NONE);
    key(&mut h, Key::Delete, word);
    assert_eq!(now(&h), "petit ");
    let mut seen = Vec::new();
    for _ in 0..5 {
        key(&mut h, Key::Z, CTRL);
        assert!(h.state().editing.is_some(), "la saisie reste ouverte");
        seen.push(now(&h));
    }
    assert_eq!(seen, ["Un petit ", "Un petit mot", "Un petit ", "Un ", "U"]);
    key(&mut h, Key::Y, CTRL);
    assert_eq!(now(&h), "Un ");
    for _ in 0..2 {
        key(&mut h, Key::Z, CTRL);
    }
    assert_eq!(now(&h), "Tu as entendu ?");
    key(&mut h, Key::Enter, Modifiers::NONE);
    assert_eq!(h.state().doc.lines.len(), 2);
}

#[test]
fn a_deleted_line_comes_back_with_undo() {
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let t0 = dubbing(&mut h);
    h.state_mut().track = 0;
    h.state_mut().goto(t0 + 60);
    h.state_mut().run(Cmd::DeleteLine, &ctx);
    assert_eq!(h.state().doc.lines.len(), 1);
    assert!(h.state().status().contains("Phrase supprimée"));
    h.state_mut().run(Cmd::Undo, &ctx);
    assert_eq!(h.state().doc.lines.len(), 2);
}

#[test]
fn a_line_being_typed_is_saved_too() {
    let mut h = harness(None);
    dubbing(&mut h);
    h.state_mut().dirty = false;
    h.state_mut().enter_edit(0);
    assert!(!h.state().unsaved());
    text(&mut h, "zyx");
    assert!(h.state().unsaved(), "la saisie en cours compte");
    h.state_mut().doc.header.title = "saisie en cours".into();
    h.state_mut().last_autosave = Instant::now() - Duration::from_secs(7200);
    h.step();
    let saved = std::fs::read_dir(crate::settings::autosave_dir()).unwrap().flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("saisie en cours"))
        .any(|e| std::fs::read_to_string(e.path()).unwrap().contains("zyx"));
    assert!(saved);
    assert!(h.state().editing.is_some(), "sans fermer la saisie");
}

/// Une voix libre se pose n'importe où, même sans une seule phrase, et ne compte pour aucune.
#[test]
fn a_free_voice_needs_no_line() {
    use egui_kittest::kittest::Queryable;
    use rythmeo_media::takes::{side_of, State};
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    h.state_mut().settings.rec_countdown = false;
    h.state_mut().settings.rec_beep = false;
    h.state_mut().settings.rec_preroll = 0.5;
    h.state_mut().settings.rec_repeat = true;
    h.state_mut().rec.mic = Some(rythmeo_media::mic::Mic::fake(48000));
    h.state_mut().rec.panel = true;
    h.state_mut().rec.what = crate::rec::What::Free;
    h.state_mut().goto(50);
    record(&mut h, 2.4, 3.0);
    let t = h.state().rec.takes[0].clone();
    assert!(t.kept && t.is_free() && t.state == State::Ready && t.role_name == "Voix libre", "{t:?}");
    assert!(t.from == 2.0 && (2.9..3.6).contains(&t.to), "elle s'arrête quand on l'arrête : {t:?}");
    assert_eq!(h.state().transport.frame(), 50, "retour où elle commence");
    assert!(!h.state().blank() && h.state().dirty, "un document sans nom ne la perd pas");
    let sound = h.state().rec.store.as_ref().unwrap().sound(&t);
    let at = t.start + sound.iter().position(|x| *x > 0.5).expect("claquement") as f64 / 48000.0;
    assert!((at - 2.4).abs() < 0.08, "la voix tombe à {at}");
    // Avec des phrases, et au nom d'un rôle : la phrase, elle, reste à enregistrer.
    dubbing(&mut h);
    let zoe = h.state().doc.roles.iter().find(|r| r.name == "Zoé").unwrap().id.clone();
    h.state_mut().rec.set_role(Some(zoe));
    h.state_mut().goto(50);
    record(&mut h, 2.2, 3.2);
    let two = h.state().rec.takes.iter().find(|x| x.id != t.id).unwrap().clone();
    assert!(two.kept && two.number == 2 && two.role_name == "Zoé (libre)", "{two:?}");
    assert_eq!(h.state().line_voice(0), None);
    assert!(h.state().progress().iter().all(|p| p.1 == 0));
    assert!(!h.state().outdated(&two));
    h.step();
    shot(&mut h, "voix-libre");
    assert_eq!(h.get_all_by_label_contains("Zoé, 00:00:02:00").count(), 2, "dans le script et parmi les voix libres");
    // Les phrases bougent, pas elle ; elle s'exporte sur sa propre piste.
    h.state_mut().edit(|d| d.move_line(0, 60));
    assert_eq!(h.state().rec.takes.iter().find(|x| x.id == two.id).unwrap().from, 2.0);
    let tracks: Vec<String> = h.state().voices_by_role(h.state().rec.kept()).into_iter().map(|r| r.0).collect();
    assert_eq!(tracks, ["Voix libre", "Zoé (libre)"]);
    h.state_mut().run(Cmd::Relisten, &ctx);
    assert_eq!(h.state().rec.solo.as_ref().map(|s| s.0.clone()), Some(two.id.clone()));
    h.state_mut().stop();
    h.step();
    h.state_mut().run(Cmd::Rehearse, &ctx);
    assert!(!h.state().rec.busy(), "rien à répéter");
    // Enregistré, fermé, rouvert.
    let p = dir().join("voix-libre.detx");
    h.state_mut().path = Some(p.clone());
    h.state_mut().run(Cmd::Save, &ctx);
    h.state_mut().run(Cmd::New, &ctx);
    assert!(h.state().rec.takes.is_empty() && side_of(&p).exists());
    h.state_mut().open_path(&p);
    until(&mut h, "prises rouvertes", |h| h.state().rec.takes.len() == 2);
    // Les réglages sont communs aux essais : « Enchaîner » ferait durer les suivants.
    h.state_mut().settings.rec_repeat = false;
    h.state_mut().settings.save();
}

#[test]
fn the_script_is_filtered_by_text() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(None);
    dubbing(&mut h);
    h.state_mut().doc.lines[1].vo = "Nothing at all".into();
    let shown = |h: &H| (0..2).filter(|i| h.state().script_shows(*i)).collect::<Vec<_>>();
    assert_eq!(shown(&h), [0, 1]);
    // Sans accent ni majuscule, dans le texte comme dans la VO.
    for (t, lines) in [("ENTENDU", vec![0]), ("nothing", vec![1]), ("absent", vec![])] {
        h.state_mut().script_text = t.into();
        h.step();
        assert_eq!(shown(&h), lines, "{t}");
    }
    h.get_by_label_contains("Aucune phrase ne correspond");
    shot(&mut h, "filtre-texte");
    h.state_mut().new_document();
    assert!(h.state().script_text.is_empty() || h.state().dirty);
}

#[test]
fn the_big_timecode_opens_goto() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(None);
    dubbing(&mut h);
    h.state_mut().goto(1500);
    h.step();
    h.get_by_label("00:01:00:00").click();
    h.step();
    h.step();
    assert!(matches!(&h.state().dialog, Some(crate::dialogs::Dialog::Goto(t)) if t == "00:01:00:00"));
    shot(&mut h, "aller-au-timecode");
}

#[test]
fn an_export_offers_to_open_the_file() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(None);
    dubbing(&mut h);
    h.state_mut().exported(PathBuf::from("C:/x/film - SCRIPT.rtf"));
    h.step();
    assert_eq!(h.state().status(), "Exporté : film - SCRIPT.rtf");
    h.get_by_label("Ouvrir");
    shot(&mut h, "exporte");
    h.state_mut().say("autre chose");
    h.step();
    assert!(h.query_by_label("Ouvrir").is_none(), "le lien part avec son message");
}

#[test]
fn a_project_and_its_video_are_dropped_together() {
    let Some(v) = video() else { return };
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    dubbing(&mut h);
    let p = dir().join("depot.detx");
    h.state_mut().path = Some(p.clone());
    h.state_mut().run(Cmd::Save, &ctx);
    h.state_mut().run(Cmd::New, &ctx);
    assert!(h.state().doc.lines.is_empty());
    h.state_mut().dropped(&[v.clone(), p.clone()]);
    settle(&mut h);
    assert_eq!((h.state().doc.lines.len(), h.state().path.clone()), (2, Some(p)));
    assert_eq!(h.state().video.as_ref().map(|x| x.source.clone()), Some(v.clone()));
    assert_eq!(h.state().media_dir().as_deref(), v.parent());
}

/// La molette n'écrit pas les réglages à chaque cran, mais une fois au repos.
#[test]
fn wheel_settings_are_written_once_at_rest() {
    let mut h = harness(None);
    h.state_mut().zoom_by(1.25);
    h.step();
    assert!(h.state().settings_due.is_some(), "pas encore");
    std::thread::sleep(Duration::from_millis(1050));
    h.step();
    assert!(h.state().settings_due.is_none(), "écrits");
}

/// Clic sur une phrase de la liste.
fn click_script(h: &mut H, name: &str, m: Modifiers) {
    use egui_kittest::kittest::Queryable;
    let b = h.get_by_label_contains(name).bounding_box().expect("visible");
    let pos = eframe::egui::Pos2::new(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
    use eframe::egui::PointerButton;
    h.input_mut().modifiers = m;
    h.input_mut().events.extend([Event::PointerMoved(pos)]);
    h.step();
    for pressed in [true, false] {
        h.input_mut().modifiers = m;
        h.input_mut().events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: m });
    }
    h.step();
    h.input_mut().modifiers = Modifiers::NONE;
    h.step();
}

#[test]
fn several_lines_are_changed_together() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    let t0 = dubbing(&mut h);
    h.state_mut().rec.panel = false;
    let malo = h.state().doc.lines[1].role.clone();
    h.step();
    // Ctrl + clic ajoute sans bouger la tête ; Maj + clic prend l'intervalle.
    let head = h.state().transport.frame();
    click_script(&mut h, "Tu as entendu ?", Modifiers::COMMAND);
    assert_eq!(h.state().picked_lines(), [0]);
    click_script(&mut h, "Rien du tout.", Modifiers::SHIFT);
    assert_eq!((h.state().picked_lines(), h.state().transport.frame()), (vec![0, 1], head));
    h.get_by_label("2 phrases choisies");
    shot(&mut h, "plusieurs-phrases");
    h.state_mut().run(Cmd::SetRole(malo.clone()), &ctx);
    assert!(h.state().doc.lines.iter().all(|l| l.role == malo));
    h.state_mut().run(Cmd::MoveTrack(2), &ctx);
    assert_eq!(h.state().doc.lines.iter().map(|l| l.track).collect::<Vec<_>>(), [2, 2]);
    assert_eq!(h.state().picked_lines(), [0, 1], "toujours choisies après un changement de piste");
    // Décalage en direct, puis abandonné, puis gardé.
    let loops = h.state().doc.loops.clone();
    for keep in [false, true] {
        h.state_mut().run(Cmd::ShiftPicked, &ctx);
        h.step();
        h.get_by_label(">").click();
        h.step();
        h.step();
        assert_eq!(h.state().doc.lines.iter().map(|l| l.start()).collect::<Vec<_>>(), [t0 + 51, t0 + 101]);
        assert_eq!(h.state().picked_lines(), [0, 1]);
        if keep {
            shot(&mut h, "decaler-choisies");
        }
        h.get_by_label(if keep { "OK" } else { "Annuler" }).click();
        h.step();
        h.step();
        assert!(h.state().dialog.is_none());
        assert_eq!((h.state().doc.lines[0].start(), h.state().picked_lines()), (t0 + 50 + keep as i64, vec![0, 1]));
    }
    assert_eq!(h.state().doc.loops, loops, "le reste ne bouge pas");
    // Suppr les retire toutes ; une seule annulation les rend.
    key(&mut h, Key::Delete, Modifiers::NONE);
    assert!(h.state().doc.lines.is_empty());
    h.state_mut().run(Cmd::Undo, &ctx);
    assert_eq!((h.state().doc.lines.len(), h.state().picked_lines().len()), (2, 0));
}

#[test]
fn hidden_lines_are_never_changed_together() {
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    dubbing(&mut h);
    h.step();
    key(&mut h, Key::A, Modifiers::COMMAND);
    assert_eq!(h.state().picked_lines(), [0, 1]);
    h.state_mut().script_text = "entendu".into();
    h.state_mut().run(Cmd::DeleteLine, &ctx);
    assert_eq!(h.state().doc.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Rien du tout."]);
    // Échap, puis un clic simple : plus rien n'est choisi.
    h.state_mut().script_text.clear();
    key(&mut h, Key::A, Modifiers::COMMAND);
    key(&mut h, Key::Escape, Modifiers::NONE);
    assert!(h.state().picked_lines().is_empty() && h.state().doc.lines.len() == 1);
    key(&mut h, Key::A, Modifiers::COMMAND);
    click_script(&mut h, "Rien du tout.", Modifiers::NONE);
    assert!(h.state().picked_lines().is_empty());
}

/// Un signe tiré contre le bord emmène la bande avec lui.
#[test]
fn the_band_scrolls_while_a_sign_is_dragged_to_the_edge() {
    use eframe::egui::{PointerButton, Pos2};
    let mut h = harness(None);
    let t0 = dubbing(&mut h);
    h.state_mut().rec.panel = false;
    h.state_mut().doc.lines.truncate(1);
    h.state_mut().settings.zoom = 4.0;
    h.state_mut().track = 0;
    h.state_mut().goto(t0 + 50);
    h.step();
    let at = |x: f32| Pos2::new(x, 610.0);
    let end = 1360.0 * 0.25 + 25.0 * 4.0;
    let send = |h: &mut H, e: Event| {
        h.input_mut().events.push(e);
        h.step();
    };
    send(&mut h, Event::PointerMoved(at(end)));
    send(&mut h, Event::PointerButton { pos: at(end), button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    send(&mut h, Event::PointerMoved(at(1350.0)));
    let (pos, last) = (h.state().transport.pos, h.state().doc.lines[0].last_frame());
    for _ in 0..10 {
        h.step();
    }
    assert!(h.state().transport.pos > pos + 5.0, "la bande avance sans bouger la souris");
    assert!(h.state().doc.lines[0].last_frame() > last + 5, "et le signe la suit");
    send(&mut h, Event::PointerButton { pos: at(1350.0), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    let pos = h.state().transport.pos;
    h.step();
    assert_eq!((h.state().transport.pos, h.state().doc.lines[0].start()), (pos, t0 + 50));
}

#[test]
fn preferences_are_sorted_in_tabs() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(None);
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::Prefs, &ctx);
    h.step();
    h.step();
    h.get_by_label("Sombre");
    shot(&mut h, "prefs-affichage");
    for (tab, inside, shot_name) in [
        ("Bande rythmo", "Fond de couleur", "prefs-bande"),
        ("Écriture", "Demander le rôle à chaque nouvelle phrase", "prefs-ecriture"),
        ("Image et son", "Afficher l'écran de contrôle au lancement", "prefs-son"),
        ("Fichiers", "Activer la sauvegarde automatique", "prefs-fichiers"),
    ] {
        h.get_by_label(tab).click();
        for _ in 0..3 {
            h.step();
        }
        h.get_by_label(inside);
        shot(&mut h, shot_name);
    }
    // Un réglage changé dans un onglet survit au passage dans un autre.
    let was = h.state().settings.ask_role;
    for l in ["Écriture", "Demander le rôle à chaque nouvelle phrase", "Fichiers", "OK"] {
        h.get_by_label(l).click();
        h.step();
        h.step();
    }
    assert!(h.state().dialog.is_none());
    assert_eq!(h.state().settings.ask_role, !was);
}

/// Deux fenêtres sur la même image partagent sa texture ; sur deux images, chacune garde la sienne.
#[test]
fn windows_share_the_video_picture() {
    let Some(v) = video() else { return };
    let mut h = harness(None);
    open_media(&mut h, &v);
    h.state_mut().control_screen = true;
    let ids = |h: &H| [0, 1].map(|k| h.state().textures[k].as_ref().map(|t| (t.0, t.1.id())).unwrap());
    let t0 = h.state().doc.header.timestamp;
    for f in [0, 5, 6] {
        h.state_mut().goto(t0 + f);
        wait_video(&mut h);
        h.step();
        let [a, b] = ids(&h);
        assert_eq!(a, b, "image {f}");
    }
    h.state_mut().settings.main_delay_ms = 400;
    let ctx = h.ctx.clone();
    h.state_mut().run(Cmd::PlayPause, &ctx);
    let (t, mut apart) = (Instant::now(), 0);
    while t.elapsed() < Duration::from_millis(1500) {
        h.step();
        let [a, b] = ids(&h);
        assert_eq!(a.0 == b.0, a.1 == b.1, "même image, même texture ; sinon deux");
        apart += (a.0 != b.0) as u32;
        std::thread::sleep(Duration::from_millis(5));
    }
    h.state_mut().stop();
    assert!(apart > 0, "le retard sépare les deux écrans");
}

/// Un travail lent rend la main ; son résultat attend la boîte ouverte, et un nouveau projet l'oublie.
#[test]
fn slow_reads_wait_for_their_turn() {
    let mut h = harness(None);
    h.state_mut().later(|| 7, |app, n| app.say(format!("reçu {n}")));
    assert!(h.state().opening());
    h.state_mut().dialog = Some(crate::dialogs::Dialog::About);
    std::thread::sleep(Duration::from_millis(50));
    h.step();
    assert!(h.state().opening() && h.state().status() != "reçu 7", "une boîte est ouverte");
    h.state_mut().dialog = None;
    settle(&mut h);
    assert_eq!(h.state().status(), "reçu 7");
    // Un travail qui échoue brutalement ne laisse pas l'attente sans fin.
    h.state_mut().later(|| panic!("essai"), |_, _: ()| {});
    settle(&mut h);
}

fn wait_export(h: &mut H) {
    let t = Instant::now();
    while h.state().rec.job.is_some() {
        assert!(t.elapsed() < Duration::from_secs(60), "export sans fin");
        std::thread::sleep(Duration::from_millis(10));
        h.step();
    }
}

#[test]
fn the_movie_is_exported() {
    use crate::dialogs::Dialog;
    use crate::movie::{BandAt, Options, Part, Shape, Subtitles, Under};
    use egui_kittest::kittest::Queryable;
    let Some(v) = video() else { return };
    let mut h = harness(None);
    open_media(&mut h, &v);
    let ctx = h.ctx.clone();
    let t0 = dubbing(&mut h);
    h.state_mut().goto(t0 + 50);
    record(&mut h, 2.4, 3.0);
    h.state_mut().rec.panel = false;
    h.state_mut().run(Cmd::ExportMovie, &ctx);
    for _ in 0..4 {
        h.step();
    }
    shot(&mut h, "export");
    assert!(h.state().dialog.is_some(), "{}", h.state().status());
    h.get_by_label_contains("copiée telle quelle");
    shot(&mut h, "export");
    {
        let Some(Dialog::Movie(f)) = &mut h.state_mut().dialog else { panic!("boîte") };
        f.opt.band = BandAt::Below;
        f.part = Part::Passage;
        f.to = "n'importe quoi".into();
    }
    for _ in 0..3 {
        h.step();
    }
    h.get_by_label_contains("n'est pas un timecode");
    // L'aperçu suit les réglages : film en haut d'une image verticale, bande dessous.
    if rythmeo_media::movie::can_draw() {
        for (name, shape) in [("bande", Shape::Film), ("vertical", Shape::Tall)] {
            let Some(Dialog::Movie(f)) = &mut h.state_mut().dialog else { panic!("boîte") };
            (f.opt.shape, f.preview.seen) = (shape, None);
            let t = Instant::now();
            loop {
                h.step();
                let Some(Dialog::Movie(f)) = &h.state().dialog else { panic!("boîte") };
                if let Some(Ok(p)) = f.preview.seen.as_ref().filter(|_| f.preview.settled(&f.opt)) {
                    let s = p.size_vec2();
                    assert_eq!(s.y > s.x, shape == Shape::Tall, "{s:?}");
                    break;
                }
                assert!(t.elapsed() < Duration::from_secs(30), "aperçu : {:?}", f.preview.seen.as_ref().map(|r| r.as_ref().err()));
                std::thread::sleep(Duration::from_millis(20));
            }
            shot(&mut h, &format!("export-{name}"));
        }
    }
    h.state_mut().dialog = None;

    let d = dir();
    let info = |p: &Path| rythmeo_media::probe::probe_video(p).unwrap();
    // Le cas simple : deux pistes, sous-titres dans le fichier, image intacte.
    h.state_mut().start_movie(d.join("simple.mp4"), &Options::default(), None, &ctx);
    h.step();
    wait_export(&mut h);
    let (own, simple) = (h.state().video.as_ref().unwrap().info.clone(), info(&d.join("simple.mp4")));
    assert_eq!((simple.width, simple.height, simple.audio_tracks.len()), (own.width, own.height, 2), "{}", h.state().status());
    // Tout dans l'image, sur un passage, avec un fichier SRT à côté.
    if rythmeo_media::movie::can_draw() {
        for (name, band) in [("sous", BandAt::Below), ("sur", BandAt::Over)] {
            let o = Options { voices: true, bed: Under::Nothing, subtitles: Subtitles::File, names: true, band, timecode: true, quality: 2, ..Options::default() };
            h.state_mut().start_movie(d.join(format!("{name}.mp4")), &o, Some((t0 + 25, t0 + 125)), &ctx);
            wait_export(&mut h);
            let i = info(&d.join(format!("{name}.mp4")));
            assert!((99..=101).contains(&i.frames) && i.audio_tracks.len() == 3, "{i:?} {}", h.state().status());
            assert_eq!(i.height > own.height, band == BandAt::Below);
            assert_eq!(i.timecode.as_deref(), Some("01:00:01:00"));
            if let Ok(s) = std::env::var("RYTHMEO_SHOTS") {
                std::process::Command::new(rythmeo_media::tool("ffmpeg")).args(["-v", "error", "-y", "-ss", "1.4", "-i"]).arg(d.join(format!("{name}.mp4"))).args(["-frames:v", "1"]).arg(Path::new(&s).join(format!("film-{name}.png"))).status().unwrap();
            }
        }
        // Trois secondes de décompte, puis le passage ; image verticale.
        let o = Options { shape: Shape::Tall, countdown: 3, band: BandAt::Below, subtitles: Subtitles::File, ..Options::default() };
        h.state_mut().start_movie(d.join("vertical.mp4"), &o, Some((t0 + 25, t0 + 125)), &ctx);
        wait_export(&mut h);
        let i = info(&d.join("vertical.mp4"));
        assert!((174..=176).contains(&i.frames), "{i:?} {}", h.state().status());
        assert!((i.height as f64 / i.width as f64 - 16.0 / 9.0).abs() < 0.02, "{i:?}");
        assert_eq!(i.timecode.as_deref(), Some("00:59:58:00"));
        assert!(std::fs::read_to_string(d.join("vertical.srt")).unwrap().contains("00:00:04,000 --> 00:00:05,000"));
        if let Ok(s) = std::env::var("RYTHMEO_SHOTS") {
            for (at, n) in [("1.5", "decompte"), ("4.4", "vertical")] {
                std::process::Command::new(rythmeo_media::tool("ffmpeg")).args(["-v", "error", "-y", "-ss", at, "-i"]).arg(d.join("vertical.mp4")).args(["-frames:v", "1"]).arg(Path::new(&s).join(format!("film-{n}.png"))).status().unwrap();
            }
        }
        let srt = std::fs::read_to_string(d.join("sous.srt")).unwrap();
        assert!(srt.contains("00:00:01,000 --> 00:00:02,000\r\nZoé : Tu as entendu ?"), "{srt}");
    }
}

#[test]
fn a_line_is_split_and_joined_from_the_keyboard() {
    let mut h = harness(None);
    let t0 = dubbing(&mut h);
    let ctx = h.ctx.clone();
    let before = h.state().doc.clone();
    let both = Modifiers::COMMAND | Modifiers::SHIFT;
    // Hors de toute phrase : refusé, sans rien changer.
    h.state_mut().goto(t0 + 10);
    h.state_mut().run(Cmd::Split, &ctx);
    assert_eq!(h.state().doc, before);
    // Une autre piste est choisie : la seule phrase sous la tête est prise quand même.
    h.state_mut().track = 2;
    h.state_mut().goto(t0 + 60);
    key(&mut h, Key::K, both);
    assert_eq!(h.state().track, 0);
    let texts = |h: &H| h.state().doc.lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>();
    assert_eq!(texts(&h), ["Tu as", "entendu ?", "Rien du tout."], "{}", h.state().status());
    h.state_mut().goto(t0 + 52);
    key(&mut h, Key::K, Modifiers::COMMAND | Modifiers::ALT);
    assert_eq!(texts(&h), ["Tu as entendu ?", "Rien du tout."], "{}", h.state().status());
    h.state_mut().run(Cmd::Undo, &ctx);
    h.state_mut().run(Cmd::Undo, &ctx);
    assert_eq!(h.state().doc, before);
    // Pendant la saisie, le texte se coupe au curseur.
    h.state_mut().goto(t0 + 60);
    h.state_mut().run(Cmd::ToggleEdit, &ctx);
    h.state_mut().place_caret(2, false);
    key(&mut h, Key::K, both);
    assert_eq!(texts(&h)[..2], ["Tu", "as entendu ?"]);
    assert!(h.state().editing.is_none());
}

#[test]
fn escape_closes_a_menu() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(None);
    h.get_by_label("Phrase").click();
    h.run_steps(3);
    assert!(h.query_by_label_contains("Scinder à la tête de lecture").is_some());
    h.press_key(Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label_contains("Scinder à la tête de lecture").is_none());
}

#[test]
fn each_role_gets_its_script() {
    let mut h = harness(None);
    dubbing(&mut h);
    h.state_mut().doc.roles[0].name = "zoé".into(); // Malo
    h.state_mut().doc.add_role("Muet").unwrap();
    let Some(crate::dialogs::Dialog::Export { opt, .. }) = Some(crate::dialogs::Dialog::export()) else { unreachable!() };
    let f = h.state().role_scripts(&opt);
    assert_eq!(f.len(), 2, "un rôle sans phrase n'a pas de script");
    assert!(f[0].0.ends_with(" - SCRIPT - zoé.rtf") && f[1].0.ends_with(" - SCRIPT - Zoé (2).rtf"), "{} {}", f[0].0, f[1].0);
    assert!(f[1].1.contains("Tu as entendu") && !f[1].1.contains("Rien du tout"));
}

#[test]
fn the_band_takes_the_chosen_style() {
    use crate::rythmo::{Style, STYLES};
    let mut h = harness(None);
    dubbing(&mut h);
    h.state_mut().settings.follow_system = false;
    h.state_mut().goto(60);
    for (name, back, bar, width) in STYLES {
        h.state_mut().settings.band = Style { back, bar, width, sync: 0.5 };
        for _ in 0..3 {
            h.step();
        }
        shot(&mut h, &format!("bande-{}", name.replace(' ', "-")));
        assert!(!h.state().band_style().murky(), "{name}");
    }
    assert!(h.state().band_style().dark(false), "fond noir : textes clairs, même en apparence claire");
    // Le contraste renforcé garde son fond ; un réglage abîmé ne perd pas la barre.
    h.state_mut().settings.contrast = true;
    assert_eq!(h.state().band_style().back, None);
    h.state_mut().settings.band.sync = 7.0;
    assert_eq!(h.state().band_style().sync, 0.75);
}

#[test]
fn a_mouth_sign_goes_inside_a_line() {
    let mut h = harness(None);
    let t0 = dubbing(&mut h);
    h.state_mut().goto(60);
    let ctx = h.ctx.clone();
    let before = h.state().doc.lines[0].signs.len();
    h.state_mut().run(Cmd::Sign(crate::views::SIGNS[4].0), &ctx);
    assert!(h.state().doc.lines[0].signs.len() == before + 1 && h.state().doc.lines[0].signs.iter().any(|s| s.frame == t0 + 60), "{}", h.state().status());
    // Un signe qui commence une phrase est refusé, et dit pourquoi.
    h.state_mut().run(Cmd::Sign(SignKind::InOpen), &ctx);
    assert_eq!(h.state().doc.lines.len(), 2);
    assert!(h.state().status().contains("touches 4 à 9"), "{}", h.state().status());
}
