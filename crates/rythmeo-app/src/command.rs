//! Commandes de l'application et raccourcis clavier.

use rythmeo_core::SignKind;
use eframe::egui::{Event, Key, Modifiers};
use std::collections::BTreeMap;
use std::sync::RwLock;

#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    New, Open, OpenBackup, OpenPath(std::path::PathBuf), Save, SaveAs, SaveCopy,
    ImportDetection, ImportRoles, ImportSubtitles, ExportScript, ExportSubtitles, OpenVideo, OpenAudio, Properties, Quit,
    Undo, Redo, Cut, Copy, Paste, SelectAll, Find, Replace,
    TrackStep(i8), Track(u8), Sign(SignKind), Loop, Shot, MoveSign(i64), Delete, DeleteSign, Attach(i64), Detach, DetachAll,
    ChangeKind(SignKind), ToggleEdit, Cancel, DeleteLine, Split, Join, MoveTrack(u8), Off, SetRole(Option<String>), Roles,
    DetectShots, DetectLines, Verify, Stats, Shift, Prefs,
    PlayPause, PlayLoop, ReplayLine, ListenAround(i64), EditNext, LineNotes, Play(f64), Stop, Step(i64), Seconds(i64), Sign1(i8), Line(i8), RoleLine(i8), LoopStep(i8),
    Timestamp, Goto, Mark, DeleteMark, GotoFrame(i64),
    ToggleText, ToggleGrid, ToggleWave, ToggleOverview, ToggleSignBar, Fullscreen, Zoom(f32), Deinterlace, HighQuality, ControlScreen, Tablets, ActorScreen(Option<usize>), ActorOff, ActorAtStart, ActorImage, ActorNext, ActorRole(Option<String>), ActorZoom(f32),
    SwapAudio, Speak, SpeakVo, Palette, Reveal, Respell { line: usize, from: usize, to: usize, text: String }, Learn(String), Volume(f32), Mute, Shortcuts, About, FindNext, AudioTrack(usize), OptimizeVideo, ClearCache, Notes, Website, Updates, CheckUpdates,
    Reaction(char),
    VoicePanel, Record, RecordFree, ShiftPicked, HearTakes, ExportVoices, ExportMovie, ExportCrosstab, ImportTakes, NextMute, SessionPlan, SessionSheet, ExportTtal, Conform, Sync, Rehearse, Relisten,
    DddAccount, DddSend, DddWorks, Hear(crate::ddd::Heard),
}

const SHUTTLE: [f64; 7] = [0.125, 0.25, 0.5, 0.75, 1.0, 3.0, 10.0];

fn fkey(k: Key) -> usize {
    [Key::F13, Key::F14, Key::F15, Key::F16, Key::F17, Key::F18, Key::F19].iter().position(|x| *x == k).unwrap_or(0)
}

/// Raccourcis communs aux deux modes.
pub fn shortcut(key: Key, m: Modifiers, edit: bool) -> Option<Cmd> {
    use Cmd::*;
    let (c, s, a) = (m.command, m.shift, m.alt);
    Some(match (key, c, s, a) {
        (Key::N, true, false, false) => New,
        (Key::O, true, false, false) => Open,
        (Key::S, true, false, false) => Save,
        (Key::S, true, true, false) => SaveAs,
        (Key::S, true, false, true) => SaveCopy,
        (Key::E, true, false, false) => ExportScript,
        (Key::E, true, true, false) => ExportSubtitles,
        (Key::P, true, false, false) => Properties,
        (Key::Z, true, false, false) => Undo,
        (Key::Y, true, false, false) | (Key::Z, true, true, false) => Redo,
        (Key::A, true, false, false) => SelectAll,
        (Key::F, true, false, false) => Find,
        // ⌘H masque l'application sur macOS.
        (Key::H, true, false, false) | (Key::F, true, false, true) => Replace,
        (Key::D, true, true, false) => DetachAll,
        (Key::D, true, false, false) => Mark,
        (Key::U, true, false, false) => Off,
        (Key::R, true, false, false) => Roles,
        (Key::R, true, true, false) => Record,
        (Key::P, true, true, false) => Rehearse,
        (Key::L, true, true, false) => Relisten,
        (Key::N, true, true, false) => NextMute,
        (Key::G, true, false, false) => Goto,
        (Key::M, true, false, false) => Mute,
        (Key::J, true, false, false) => ListenAround(-1),
        (Key::L, true, false, false) => ListenAround(1),
        (Key::I, true, false, false) => LineNotes,
        (Key::K, true, false, false) => Palette,
        (Key::K, true, true, false) => Split,
        (Key::K, true, false, true) => Join,
        (Key::T, true, false, false) => Speak,
        (Key::Enter, false, true, false) => EditNext,
        (Key::Backspace, false, false, true) => Undo,
        (Key::F3, false, false, false) => FindNext,
        (Key::PageDown, false, _, false) => Seconds(if s { 10 } else { 1 }),
        (Key::PageUp, false, _, false) => Seconds(if s { -10 } else { -1 }),
        // Manette jog/shuttle de l'original, vue comme un clavier.
        (Key::F17, false, false, false) => Step(1),
        (Key::F18, false, false, false) => Step(-1),
        (Key::F13 | Key::F14 | Key::F15 | Key::F16 | Key::F17 | Key::F18 | Key::F19, false, true, false) => Play(SHUTTLE[fkey(key)]),
        (Key::F13 | Key::F14 | Key::F15 | Key::F16 | Key::F17 | Key::F18 | Key::F19, false, false, true) => Play(-SHUTTLE[6 - fkey(key)]),
        (Key::F1, false, false, false) => Shortcuts,
        (Key::F2, false, false, false) => SwapAudio,
        (Key::F4, false, false, false) => Verify,
        (Key::F5, false, _, false) => Track(0),
        (Key::F6, false, _, false) => Track(1),
        (Key::F7, false, _, false) => Track(2),
        (Key::F8, false, _, false) => Track(3),
        (Key::F5, true, _, false) => MoveTrack(0),
        (Key::F6, true, _, false) => MoveTrack(1),
        (Key::F7, true, _, false) => MoveTrack(2),
        (Key::F8, true, _, false) => MoveTrack(3),
        (Key::F9, true, _, true) => ToggleText,
        (Key::F10, true, _, true) => ToggleGrid,
        (Key::F9, true, _, false) => RoleLine(-1),
        (Key::F10, true, _, false) => RoleLine(1),
        (Key::F9, false, _, false) => Line(-1),
        (Key::F10, false, _, false) => Line(1),
        (Key::Tab, false, false, false) => Line(1),
        (Key::Tab, false, true, false) => Line(-1),
        (Key::F11, false, _, false) => LoopStep(-1),
        (Key::F12, false, _, false) => LoopStep(1),
        (Key::Enter, false, false, true) => Fullscreen,
        (Key::Enter, false, false, false) => ToggleEdit,
        (Key::Escape, ..) => Cancel,
        (Key::ArrowUp, false, false, false) => PlayPause,
        (Key::ArrowDown, false, false, false) => Play(-1.0),
        (Key::ArrowUp, true, false, false) => TrackStep(-1),
        (Key::ArrowDown, true, false, false) => TrackStep(1),
        (Key::ArrowLeft, false, false, true) => Step(-1),
        (Key::ArrowRight, false, false, true) => Step(1),
        (Key::ArrowLeft, true, false, false) => MoveSign(-1),
        (Key::ArrowRight, true, false, false) => MoveSign(1),
        (Key::ArrowLeft, true, false, true) => Attach(-1),
        (Key::ArrowRight, true, false, true) => Attach(1),
        (Key::Plus | Key::Equals, true, _, false) => Volume(0.1),
        (Key::Minus, true, _, false) => Volume(-0.1),
        (Key::Delete, true, _, false) => DeleteLine,
        // La touche d'effacement d'un clavier Apple.
        (Key::Backspace, true, _, false) if cfg!(target_os = "macos") => DeleteLine,
        (Key::Num2, true, false, false) => Sign(SignKind::InClose),
        (Key::Num3, true, false, false) => Sign(SignKind::OutClose),
        (Key::Num6, true, false, false) => Sign(SignKind::I),
        _ if edit => return None,
        (Key::ArrowLeft, false, false, false) => Sign1(-1),
        (Key::ArrowRight, false, false, false) => Sign1(1),
        (Key::Space, false, false, false) => PlayPause,
        (Key::Delete, false, false, false) => Delete,
        (Key::Backspace, false, false, false) if cfg!(target_os = "macos") => Delete,
        _ => return None,
    })
}

/// Raccourcis que l'on peut changer (F1), avec leur combinaison d'origine.
pub const CUSTOM: &[(&str, &str)] = &[
    ("Nouveau", "Ctrl+N"), ("Ouvrir", "Ctrl+O"), ("Enregistrer", "Ctrl+S"), ("Enregistrer sous", "Ctrl+Maj+S"), ("Enregistrer une copie", "Ctrl+Alt+S"),
    ("Propriétés", "Ctrl+P"), ("Exporter script et croisillé", "Ctrl+E"), ("Exporter les sous-titres", "Ctrl+Maj+E"),
    ("Annuler", "Ctrl+Z"), ("Rétablir", "Ctrl+Y"), ("Rechercher", "Ctrl+F"), ("Rechercher le suivant", "F3"), ("Remplacer", "Ctrl+H"),
    ("Rôles", "Ctrl+R"), ("Voix off", "Ctrl+U"), ("Vérifier", "F4"), ("Décrocher tous les signes", "Ctrl+Maj+D"),
    ("Lecture / Pause", "Up"), ("Lecture arrière", "Down"), ("Image précédente", "Alt+Left"), ("Image suivante", "Alt+Right"),
    ("- 1 s", "PageUp"), ("+ 1 s", "PageDown"), ("Phrase précédente", "F9"), ("Phrase suivante", "F10"),
    ("Phrase précédente du rôle", "Ctrl+F9"), ("Phrase suivante du rôle", "Ctrl+F10"), ("Boucle précédente", "F11"), ("Boucle suivante", "F12"),
    ("Piste précédente", "Ctrl+Up"), ("Piste suivante", "Ctrl+Down"), ("Aller au timecode", "Ctrl+G"), ("Marquer la position", "Ctrl+D"),
    ("Enregistrer une voix / Arrêter", "Ctrl+Maj+R"), ("Phrase suivante sans voix", "Ctrl+Maj+N"),
    ("Texte", "Ctrl+Alt+F9"), ("Grille et signes", "Ctrl+Alt+F10"), ("Plein écran", "Alt+Enter"), ("Couper le son", "Ctrl+M"),
    ("Basculer VI / VO", "F2"), ("Raccourcis clavier", "F1"), ("Rechercher une commande", "Ctrl+K"), ("Lire la phrase à voix haute", "Ctrl+T"),
    ("Répéter", "Ctrl+Maj+P"), ("Réécouter la prise", "Ctrl+Maj+L"), ("Écouter juste avant", "Ctrl+J"), ("Écouter juste après", "Ctrl+L"), ("Note et texte VO", "Ctrl+I"), ("Scinder la phrase", "Ctrl+Maj+K"), ("Réunir avec la suivante", "Ctrl+Alt+K"), ("Valider et phrase suivante", "Maj+Enter"),
];

/// Combinaison écrite comme dans `CUSTOM` et les réglages.
pub fn combo(key: Key, m: Modifiers) -> String {
    format!("{}{}{}{}", if m.command { "Ctrl+" } else { "" }, if m.alt { "Alt+" } else { "" }, if m.shift { "Maj+" } else { "" }, key.name())
}

pub fn parse(s: &str) -> Option<(Key, Modifiers)> {
    let mut m = Modifiers::NONE;
    let mut parts: Vec<&str> = s.split('+').collect();
    let key = Key::from_name(parts.pop()?)?;
    for p in parts {
        match p {
            "Ctrl" => m |= Modifiers::COMMAND,
            "Alt" => m |= Modifiers::ALT,
            "Maj" => m |= Modifiers::SHIFT,
            _ => return None,
        }
    }
    Some((key, m))
}

/// Combinaison en vigueur pour un raccourci d'origine.
pub fn current<'a>(keys: &'a BTreeMap<String, String>, default: &'a str) -> &'a str {
    keys.get(default).map_or(default, String::as_str)
}

/// Touche reçue → touche d'origine à chercher dans `shortcut`, ou rien si sa combinaison a été déplacée.
pub fn remap(keys: &BTreeMap<String, String>, key: Key, m: Modifiers) -> Option<(Key, Modifiers)> {
    let c = combo(key, m);
    match keys.iter().find(|(_, v)| **v == c) {
        Some((d, _)) => parse(d),
        None if keys.contains_key(&c) => None,
        None => Some((key, m)),
    }
}

/// Donne une nouvelle combinaison au raccourci d'origine `default`.
pub fn set_key(keys: &mut BTreeMap<String, String>, default: &str, key: Key, m: Modifiers) -> Result<(), String> {
    let new = combo(key, m);
    let plain = matches!(key, Key::F1 | Key::F2 | Key::F3 | Key::F4 | Key::F5 | Key::F6 | Key::F7 | Key::F8 | Key::F9 | Key::F10 | Key::F11 | Key::F12
        | Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight | Key::PageUp | Key::PageDown | Key::Home | Key::End | Key::Insert);
    if !m.command && !m.alt && !plain {
        return Err(format!("{} sert à taper ou à la détection : ajoutez Ctrl ou Alt.", key_label(&new)));
    }
    if new == current(keys, default) {
        return Ok(());
    }
    if remap(keys, key, m).is_some_and(|(k, m)| shortcut(k, m, false).is_some() && combo(k, m) != default) {
        return Err(format!("{} sert déjà à un autre raccourci.", key_label(&new)));
    }
    if new == default {
        keys.remove(default);
    } else {
        keys.insert(default.to_string(), new);
    }
    Ok(())
}

static KEYS: RwLock<BTreeMap<String, String>> = RwLock::new(BTreeMap::new());

/// Les combinaisons changées, pour les libellés des menus et de l'aide.
pub fn use_keys(keys: &BTreeMap<String, String>) {
    *KEYS.write().unwrap() = keys.clone();
}

/// Caractères tapés en mode Détection : signes (pavé numérique), réactions, navette, zoom.
pub fn detection_char(c: char) -> Option<Cmd> {
    Some(match c {
        '0' => Cmd::Loop,
        '1' => Cmd::Shot,
        '2' => Cmd::Sign(SignKind::InOpen),
        '3' => Cmd::Sign(SignKind::OutOpen),
        '4' => Cmd::Sign(SignKind::Mpb),
        '5' => Cmd::Sign(SignKind::Fvr),
        '6' => Cmd::Sign(SignKind::Neutral),
        '7' => Cmd::Sign(SignKind::A),
        '8' => Cmd::Sign(SignKind::O),
        '9' => Cmd::Sign(SignKind::Weuque),
        '+' => Cmd::Zoom(1.25),
        '-' => Cmd::Zoom(0.8),
        'k' => Cmd::PlayLoop,
        'K' => Cmd::ReplayLine,
        'v' => Cmd::Play(-0.75),
        'b' => Cmd::Play(-0.25),
        'n' => Cmd::Play(0.25),
        ',' => Cmd::Play(0.75),
        c if rythmeo_core::reactions::find(c).is_some() => Cmd::Reaction(c),
        _ => return None,
    })
}

/// Vrai pour les événements clavier que l'application traite elle-même.
pub fn is_keyboard(e: &Event) -> bool {
    matches!(e, Event::Key { .. } | Event::Text(_) | Event::Copy | Event::Cut | Event::Paste(_))
}

/// Raccourci tel qu'il se lit sur le clavier de la machine.
pub fn key_label(s: &str) -> String {
    label_with(&KEYS.read().unwrap(), s)
}

fn label_with(keys: &BTreeMap<String, String>, s: &str) -> String {
    let word = |k: &str| keys.get(&k.replace(' ', "")).map_or(k.to_string(), String::clone);
    let part = |p: &str| p.split(" ou ").map(word).collect::<Vec<_>>().join(" ou ");
    shown(&s.split(" / ").map(part).collect::<Vec<_>>().join(" / "))
}

/// Combinaison telle quelle, avec les noms du clavier de la machine.
pub fn shown(s: &str) -> String {
    let s = s.replace("Left", "←").replace("Right", "→").replace("Up", "↑").replace("Down", "↓").replace("Enter", "Entrée");
    if cfg!(target_os = "macos") { mac_label(&s) } else { s }
}

fn mac_label(s: &str) -> String {
    match s {
        "Ctrl+H" => "Cmd+Option+F".into(),
        "Ctrl + H" => "Cmd + Option + F".into(),
        "Alt+F4" => "Cmd+Q".into(),
        _ => s.replace("Ctrl", "Cmd").replace("Alt", "Option").replace("Suppr", "Effacer").replace('²', "@"),
    }
}

pub const HELP: &[(&str, &[(&str, &str)])] = &[
    ("Fichier", &[
        ("Nouveau / Ouvrir", "Ctrl + N / Ctrl + O"), ("Enregistrer", "Ctrl + S"), ("Enregistrer sous", "Ctrl + Maj + S"),
        ("Enregistrer une copie", "Ctrl + Alt + S"), ("Propriétés", "Ctrl + P"), ("Ouvrir une vidéo ou un son", "Ctrl + Maj + V"),
        ("Exporter script et croisillé", "Ctrl + E"), ("Exporter les sous-titres", "Ctrl + Maj + E"),
    ]),
    ("Navigation", &[
        ("Lecture / Pause", "Up ou Espace"), ("Lecture arrière / Pause", "Down"), ("Lire en boucle la phrase ou la boucle", "K"), ("Réécouter la phrase avec élan", "Maj + K"), ("Écouter ½ s avant / après", "Ctrl + J / Ctrl + L"), ("Enregistrer une voix / Arrêter", "Ctrl + Maj + R"), ("Répéter / Réécouter la prise", "Ctrl + Maj + P / Ctrl + Maj + L"), ("Phrase suivante sans voix", "Ctrl + Maj + N"), ("Image précédente / suivante", "Alt + Left / Alt + Right"),
        ("Signe précédent / suivant", "← / →"), ("Phrase précédente / suivante", "F9 / F10"),
        ("… du rôle courant", "Ctrl + F9 / Ctrl + F10"), ("Boucle précédente / suivante", "F11 / F12"),
        ("Aller au timecode", "Ctrl + G"), ("Marquer la position", "Ctrl + D"),
        ("Arrière × ¾, × ¼ ; avant × ¼, × ¾ (maintenir)", "V  B  N  ,"),
        ("- 1 s / + 1 s", "PageUp / PageDown"), ("- 10 s / + 10 s", "Maj + PageUp / Maj + PageDown"),
    ]),
    ("Piste", &[("Piste précédente / suivante", "Ctrl + Up / Ctrl + Down"), ("Piste 1 à 4", "F5 à F8"), ("Déplacer la phrase", "Ctrl + F5 à F8")]),
    ("Signes (pavé numérique)", &[
        ("Début de phrase ouverte / fermée", "2 / Ctrl + 2"), ("Fin de phrase ouverte / fermée", "3 / Ctrl + 3"),
        ("Labiale m, b, p", "4"), ("Demi-labiale f, v, r", "5"), ("Neutre / voyelle I", "6 / Ctrl + 6"),
        ("Voyelle A / voyelle O", "7 / 8"), ("Cul de poule", "9"), ("Boucle / plan", "0 / 1"),
        ("Déplacer le signe", "Ctrl + ← / →  ou glisser"), ("Déplacer la phrase entière", "Ctrl + glisser"), ("Sans aimant aux plans", "Alt en glissant"), ("Supprimer le signe ou la phrase", "Suppr"),
        ("Accrocher le caractère", "Ctrl + Alt + ← / →"), ("Décrocher tous les signes", "Ctrl + Maj + D"),
    ]),
    ("Phrase et texte", &[
        ("Ouvrir / éditer / fermer la phrase", "Entrée"), ("Valider et passer à la suivante", "Maj + Enter"), ("Note et texte VO", "Ctrl + I"), ("Scinder la phrase / Réunir avec la suivante", "Ctrl + Maj + K / Ctrl + Alt + K"), ("Réaction : maintenir pendant la lecture", "A E R T U I…"), ("Annuler la saisie", "Échap"), ("Effacer un mot", "Ctrl + Retour arrière"), ("Choisir plusieurs phrases, dans la liste", "Ctrl + clic / Maj + clic"), ("Supprimer la phrase", "Ctrl + Suppr"),
        ("Accrocher au signe précédent / suivant", "² / &"), ("Retour à la ligne", "Ctrl + Entrée"),
        ("Rôles (puis 1 à 9 pour choisir)", "Ctrl + R"), ("Voix off", "Ctrl + U"), ("Rechercher / suivant", "Ctrl + F / F3"), ("Remplacer", "Ctrl + H"), ("Vérifier", "F4"),
        ("Annuler / Rétablir", "Ctrl + Z / Ctrl + Y"),
    ]),
    ("Affichage et son", &[
        ("Texte", "Ctrl + Alt + F9"), ("Grille et signes", "Ctrl + Alt + F10"), ("Plein écran", "Alt + Enter"),
        ("Zoom", "+ / -  ou  Ctrl + molette"), ("± 1 image / ± 1 s sur la bande", "Molette / Maj + molette"), ("Volume", "Ctrl + + / -"), ("Couper le son", "Ctrl + M"), ("Basculer VI / VO", "F2"), ("Lire la phrase à voix haute", "Ctrl + T"), ("Rechercher une commande", "Ctrl + K"), ("Raccourcis clavier", "F1"),
    ]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_never_collide() {
        for r in rythmeo_core::reactions::REACTIONS {
            assert_eq!(detection_char(r.key), Some(Cmd::Reaction(r.key)), "{}", r.key);
        }
    }

    #[test]
    fn custom_keys_move_a_shortcut() {
        let (c, cs, ca) = (Modifiers::COMMAND, Modifiers::COMMAND | Modifiers::SHIFT, Modifiers::COMMAND | Modifiers::ALT);
        for (label, d) in CUSTOM {
            let (k, m) = parse(d).unwrap_or_else(|| panic!("{d}"));
            assert_eq!(combo(k, m), *d);
            assert!(shortcut(k, m, false).is_some(), "{label} : {d}");
        }
        let mut keys = BTreeMap::new();
        set_key(&mut keys, "Ctrl+Maj+R", Key::R, ca).unwrap();
        assert_eq!(remap(&keys, Key::R, ca), Some((Key::R, cs)));
        assert_eq!(remap(&keys, Key::R, cs), None, "l'ancienne combinaison est libérée");
        assert_eq!(remap(&keys, Key::S, c), Some((Key::S, c)));
        assert!(set_key(&mut keys, "Ctrl+Maj+R", Key::S, c).is_err(), "déjà prise par Enregistrer");
        assert!(set_key(&mut keys, "Ctrl+Maj+R", Key::R, Modifiers::NONE).is_err(), "une lettre seule sert à taper");
        // La combinaison libérée peut servir à une autre commande.
        set_key(&mut keys, "Ctrl+G", Key::R, cs).unwrap();
        assert_eq!(remap(&keys, Key::R, cs), Some((Key::G, c)));
        // Revenir à l'origine efface la ligne.
        set_key(&mut keys, "Ctrl+G", Key::G, c).unwrap();
        set_key(&mut keys, "Ctrl+Maj+R", Key::R, cs).unwrap();
        assert!(keys.is_empty());
        assert_eq!(current(&keys, "F4"), "F4");
    }

    #[test]
    fn labels_for_apple_keyboards() {
        assert_eq!(mac_label("Ctrl+Alt+S"), "Cmd+Option+S");
        assert_eq!(mac_label("Ctrl + Suppr"), "Cmd + Effacer");
        let replace = HELP.iter().flat_map(|h| h.1).find(|r| r.0 == "Remplacer").unwrap().1;
        assert_eq!(mac_label(replace), "Cmd + Option + F");
        assert_eq!(shortcut(Key::F, Modifiers::COMMAND | Modifiers::ALT, false), Some(Cmd::Replace));
    }

    #[test]
    fn edit_mode_keeps_text_keys() {
        for k in [Key::ArrowLeft, Key::Space, Key::Delete, Key::Home] {
            assert_eq!(shortcut(k, Modifiers::NONE, true), None);
        }
        assert_eq!(shortcut(Key::Enter, Modifiers::NONE, true), Some(Cmd::ToggleEdit));
    }

    #[test]
    fn shift_k_replays_the_line() {
        assert_eq!(detection_char('K'), Some(Cmd::ReplayLine));
        assert_eq!(detection_char('k'), Some(Cmd::PlayLoop));
    }

    #[test]
    fn two_key_rows_follow_changed_keys() {
        let keys = BTreeMap::from([("F10".to_string(), "Ctrl+Alt+P".to_string()), ("PageUp".to_string(), "Ctrl+Alt+J".to_string())]);
        let combos: Vec<String> = HELP.iter().flat_map(|h| h.1).flat_map(|r| r.1.split(" / ").flat_map(|p| p.split(" ou "))).map(|p| p.replace(' ', "")).collect();
        for (label, d) in CUSTOM.iter() {
            assert!(combos.iter().any(|c| c == d), "{label} ({d}) ne suit pas dans l'aide");
        }
        assert_eq!(label_with(&keys, "F9 / F10"), shown("F9 / Ctrl+Alt+P"));
        assert_eq!(label_with(&keys, "PageUp / PageDown"), shown("Ctrl+Alt+J / Page↓"));
        assert_eq!(label_with(&keys, "Ctrl + + / -"), shown("Ctrl + + / -"));
    }

    #[test]
    fn page_keys_are_seconds() {
        assert_eq!(shortcut(Key::PageDown, Modifiers::NONE, false), Some(Cmd::Seconds(1)));
        assert_eq!(shortcut(Key::PageDown, Modifiers::SHIFT, false), Some(Cmd::Seconds(10)));
        assert_eq!(shortcut(Key::PageUp, Modifiers::NONE, false), Some(Cmd::Seconds(-1)));
        assert_eq!(shortcut(Key::PageUp, Modifiers::SHIFT, false), Some(Cmd::Seconds(-10)));
    }

    #[test]
    fn jog_shuttle_keys_match_the_original() {
        assert_eq!(shortcut(Key::F17, Modifiers::NONE, false), Some(Cmd::Step(1)));
        assert_eq!(shortcut(Key::F13, Modifiers::SHIFT, false), Some(Cmd::Play(0.125)));
        assert_eq!(shortcut(Key::F19, Modifiers::SHIFT, false), Some(Cmd::Play(10.0)));
        assert_eq!(shortcut(Key::F13, Modifiers::ALT, false), Some(Cmd::Play(-10.0)));
        assert_eq!(shortcut(Key::F19, Modifiers::ALT, false), Some(Cmd::Play(-0.125)));
    }
}
