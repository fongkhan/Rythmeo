//! Commandes de l'application et raccourcis clavier.

use rythmeo_core::SignKind;
use eframe::egui::{Event, Key, Modifiers};

#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    New, Open, OpenBackup, OpenPath(std::path::PathBuf), Save, SaveAs, SaveCopy,
    ImportDetection, ImportRoles, ImportSubtitles, ExportScript, ExportSubtitles, OpenVideo, OpenAudio, Properties, Quit,
    Undo, Redo, Cut, Copy, Paste, SelectAll, Find, Replace,
    TrackStep(i8), Track(u8), Sign(SignKind), Loop, Shot, MoveSign(i64), Delete, DeleteSign, Attach(i64), Detach, DetachAll,
    ChangeKind(SignKind), ToggleEdit, Cancel, DeleteLine, MoveTrack(u8), Off, SetRole(Option<String>), Roles,
    DetectShots, Verify, Stats, Shift, Prefs,
    PlayPause, PlayLoop, ReplayLine, Play(f64), Stop, Step(i64), Seconds(i64), Sign1(i8), Line(i8), RoleLine(i8), LoopStep(i8),
    Timestamp, Goto, Mark, DeleteMark, GotoFrame(i64),
    ToggleText, ToggleGrid, ToggleWave, Fullscreen, Zoom(f32), Deinterlace, HighQuality, ControlScreen, Tablets, ActorScreen(Option<usize>), ActorOff, ActorAtStart, ActorImage, ActorRole(Option<String>), ActorZoom(f32),
    SwapAudio, Volume(f32), Mute, Shortcuts, About, FindNext, AudioTrack(usize), OptimizeVideo, ClearCache, Notes, Website, Updates, CheckUpdates,
    Reaction(char),
    VoicePanel, Record, HearTakes, ExportVoices, ExportMockup, ImportTakes,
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
        (Key::G, true, false, false) => Goto,
        (Key::M, true, false, false) => Mute,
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
    if cfg!(target_os = "macos") { mac_label(s) } else { s.to_string() }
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
        ("Enregistrer une copie", "Ctrl + Alt + S"), ("Propriétés", "Ctrl + P"), ("Ouvrir une image", "Ctrl + Maj + V"),
        ("Exporter script et croisillé", "Ctrl + E"), ("Exporter les sous-titres", "Ctrl + Maj + E"),
    ]),
    ("Navigation", &[
        ("Lecture / Pause", "↑ ou Espace"), ("Lecture arrière / Pause", "↓"), ("Lire en boucle la phrase ou la boucle", "K"), ("Réécouter la phrase avec élan", "Maj + K"), ("Enregistrer une voix / Arrêter", "Ctrl + Maj + R"), ("Image précédente / suivante", "Alt + ← / →"),
        ("Signe précédent / suivant", "← / →"), ("Phrase précédente / suivante", "F9 / F10"),
        ("… du rôle courant", "Ctrl + F9 / F10"), ("Boucle précédente / suivante", "F11 / F12"),
        ("Aller au timecode", "Ctrl + G"), ("Marquer la position", "Ctrl + D"),
        ("Arrière × ¾, × ¼ ; avant × ¼, × ¾ (maintenir)", "V  B  N  ,"),
        ("± 1 s / ± 10 s", "Page ↑↓ / Maj + Page ↑↓"),
    ]),
    ("Piste", &[("Piste précédente / suivante", "Ctrl + ↑ / ↓"), ("Piste 1 à 4", "F5 à F8"), ("Déplacer la phrase", "Ctrl + F5 à F8")]),
    ("Signes (pavé numérique)", &[
        ("Début de phrase ouverte / fermée", "2 / Ctrl + 2"), ("Fin de phrase ouverte / fermée", "3 / Ctrl + 3"),
        ("Labiale m, b, p", "4"), ("Demi-labiale f, v, r", "5"), ("Neutre / voyelle I", "6 / Ctrl + 6"),
        ("Voyelle A / voyelle O", "7 / 8"), ("Cul de poule", "9"), ("Boucle / plan", "0 / 1"),
        ("Déplacer le signe", "Ctrl + ← / →  ou glisser"), ("Déplacer la phrase entière", "Ctrl + glisser"), ("Sans aimant aux plans", "Alt en glissant"), ("Supprimer le signe ou la phrase", "Suppr"),
        ("Accrocher le caractère", "Ctrl + Alt + ← / →"), ("Décrocher tous les signes", "Ctrl + Maj + D"),
    ]),
    ("Phrase et texte", &[
        ("Ouvrir / éditer / fermer la phrase", "Entrée"), ("Réaction : maintenir pendant la lecture", "A E R T U I…"), ("Annuler la saisie", "Échap"), ("Supprimer la phrase", "Ctrl + Suppr"),
        ("Accrocher au signe précédent / suivant", "² / &"), ("Retour à la ligne", "Ctrl + Entrée"),
        ("Rôles (puis 1 à 9 pour choisir)", "Ctrl + R"), ("Voix off", "Ctrl + U"), ("Rechercher / suivant", "Ctrl + F / F3"), ("Remplacer", "Ctrl + H"), ("Vérifier", "F4"),
        ("Annuler / Rétablir", "Ctrl + Z / Ctrl + Y"),
    ]),
    ("Affichage et son", &[
        ("Texte", "Ctrl + Alt + F9"), ("Grille et signes", "Ctrl + Alt + F10"), ("Plein écran", "Alt + Entrée"),
        ("Zoom", "+ / -  ou  Ctrl + molette"), ("± 1 image / ± 1 s sur la bande", "Molette / Maj + molette"), ("Volume", "Ctrl + + / -"), ("Couper le son", "Ctrl + M"), ("Basculer VI / VO", "F2"),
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
