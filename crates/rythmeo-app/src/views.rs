//! Fenêtre principale : menus, script, vidéo, cartouche, rythmo, écran de contrôle.

use crate::app::App;
use crate::command::{self, Cmd};
use crate::ddd::Heard;
use crate::monitors;
use crate::rythmo;
use rythmeo_core::{reactions::REACTIONS, SignKind, TRACKS};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Ui, Vec2};

/// Ligne de menu, telle que la recherche de commande la montre.
#[derive(Clone)]
pub struct Entry {
    pub path: String,
    pub label: String,
    pub key: String,
    pub cmd: Cmd,
}

thread_local! {
    /// Menus parcourus sans être affichés : chemin en cours et lignes trouvées.
    static LISTING: std::cell::RefCell<Option<(Vec<String>, Vec<Entry>)>> = const { std::cell::RefCell::new(None) };
}

/// Sous-menu ; parcouru tout de suite quand on dresse la liste des commandes.
fn sub(ui: &mut Ui, label: &str, f: impl FnOnce(&mut Ui)) {
    let listing = LISTING.with_borrow_mut(|l| l.as_mut().map(|l| l.0.push(label.into())).is_some());
    if listing {
        f(ui);
        LISTING.with_borrow_mut(|l| l.as_mut().map(|l| l.0.pop()));
    } else {
        ui.menu_button(label, |ui| {
            f(ui);
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                ui.close_menu();
            }
        });
    }
}

fn item(ui: &mut Ui, out: &mut Vec<Cmd>, label: &str, key: &str, c: Cmd) {
    let listed = LISTING.with_borrow_mut(|l| {
        let Some((path, all)) = l else { return false };
        if ui.is_enabled() {
            all.push(Entry { path: path.join(" › "), label: label.trim_start_matches(['✔', ' ']).into(), key: command::key_label(key), cmd: c.clone() });
        }
        true
    });
    if listed {
        return;
    }
    if ui.add(egui::Button::new(label).shortcut_text(command::key_label(key))).clicked() {
        out.push(c);
        ui.close_menu();
    }
}

/// Signes et leurs touches, pour le menu et la barre.
pub const SIGNS: [(SignKind, &str); 11] = [
    (SignKind::InOpen, "2"), (SignKind::OutOpen, "3"), (SignKind::InClose, "Ctrl+2"), (SignKind::OutClose, "Ctrl+3"), (SignKind::Mpb, "4"), (SignKind::Fvr, "5"),
    (SignKind::Neutral, "6"), (SignKind::A, "7"), (SignKind::I, "Ctrl+6"), (SignKind::O, "8"), (SignKind::Weuque, "9"),
];

/// Bouton principal d'une boîte de dialogue, texte blanc.
pub const PRIMARY: Color32 = Color32::from_rgb(0, 92, 150);
/// Part de la couleur de sélection sous la phrase choisie du script.
pub const PICKED: f32 = 0.45;

pub fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).color(Color32::WHITE)).fill(PRIMARY)
}

/// Couleurs d'egui, avec des textes plus lisibles.
pub fn visuals(dark: bool, contrast: bool) -> egui::Visuals {
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.widgets.noninteractive.fg_stroke.color = Color32::from_gray(if dark { 195 } else { 60 });
    if contrast {
        let (ink, paper) = if dark { (Color32::WHITE, Color32::BLACK) } else { (Color32::BLACK, Color32::WHITE) };
        (v.panel_fill, v.window_fill, v.extreme_bg_color) = (paper, paper, paper);
        v.window_stroke = egui::Stroke::new(2.0_f32, ink);
        // Chaque bouton et chaque champ a un bord ; celui qu'on vise en a un plus épais.
        let w = &mut v.widgets;
        for (s, width) in [(&mut w.noninteractive, 1.0_f32), (&mut w.inactive, 1.0), (&mut w.hovered, 2.5), (&mut w.active, 2.5), (&mut w.open, 2.0)] {
            s.fg_stroke.color = ink;
            s.bg_stroke = egui::Stroke::new(width, ink);
        }
        v.warn_fg_color = if dark { Color32::from_rgb(255, 200, 60) } else { Color32::from_rgb(130, 60, 0) };
        v.error_fg_color = if dark { Color32::from_rgb(255, 130, 130) } else { Color32::from_rgb(170, 0, 0) };
    }
    v
}

/// Texte sans accents ni majuscules, pour chercher.
pub fn plain(s: &str) -> String {
    s.trim().to_lowercase().chars().map(|c| match c {
        'à' | 'â' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' => 'i',
        'ô' | 'ö' => 'o',
        'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        c => c,
    }).collect()
}

/// Explications : en retrait, mais lisibles, car elles disent ce qui part de l'ordinateur.
pub fn note_color(dark: bool) -> Color32 {
    Color32::from_gray(if dark { 150 } else { 100 })
}

pub fn note(ui: &mut Ui, text: impl Into<RichText>) -> egui::Response {
    let c = note_color(ui.visuals().dark_mode);
    ui.label(text.into().color(c))
}

fn check(ui: &mut Ui, out: &mut Vec<Cmd>, on: bool, label: &str, key: &str, c: Cmd) {
    let l = format!("{} {label}", if on { "✔" } else { "    " });
    item(ui, out, &l, key, c);
}

impl App {
    /// Toutes les commandes que les menus offrent en ce moment.
    pub fn commands(&self, ui: &mut Ui) -> Vec<Entry> {
        let mut hidden = ui.new_child(egui::UiBuilder::new().id_salt("commandes").max_rect(Rect::from_min_size(ui.min_rect().min, Vec2::ZERO)));
        // Rien ne se voit ni ne se clique ; « invisible » griserait aussi toutes les commandes.
        hidden.set_clip_rect(Rect::NOTHING);
        LISTING.set(Some(Default::default()));
        self.menus(&mut hidden, &mut Vec::new());
        LISTING.take().map(|l| l.1).unwrap_or_default()
    }

    fn menus(&self, ui: &mut Ui, o: &mut Vec<Cmd>) {
        egui::menu::bar(ui, |ui| {
            sub(ui, "Fichier", |ui| {
                ui.set_min_width(290.0);
                item(ui, o, "Nouveau", "Ctrl+N", Cmd::New);
                item(ui, o, "Ouvrir…", "Ctrl+O", Cmd::Open);
                item(ui, o, "Ouvrir une sauvegarde…", "", Cmd::OpenBackup);
                item(ui, o, "Enregistrer", "Ctrl+S", Cmd::Save);
                item(ui, o, "Enregistrer sous…", "Ctrl+Maj+S", Cmd::SaveAs);
                item(ui, o, "Enregistrer une copie sous…", "Ctrl+Alt+S", Cmd::SaveCopy);
                sub(ui, "Importer", |ui| {
                    item(ui, o, "Détection…", "", Cmd::ImportDetection);
                    item(ui, o, "Sous-titres ou TTAL…", "", Cmd::ImportSubtitles);
                    item(ui, o, "Liste de rôles…", "", Cmd::ImportRoles);
                });
                sub(ui, "Exporter", |ui| {
                    item(ui, o, "Vidéo…", "", Cmd::ExportMovie);
                    item(ui, o, "Script et croisillé…", "Ctrl+E", Cmd::ExportScript);
                    item(ui, o, "Croisillé pour tableur…", "", Cmd::ExportCrosstab);
                    item(ui, o, "Sous-titres…", "Ctrl+Maj+E", Cmd::ExportSubtitles);
                    item(ui, o, "TTAL (Netflix)…", "", Cmd::ExportTtal);
                });
                ui.separator();
                item(ui, o, "Ouvrir une vidéo ou un son…", "Ctrl+Maj+V", Cmd::OpenVideo);
                item(ui, o, "Associer une VI…", "", Cmd::OpenAudio);
                item(ui, o, "Propriétés", "Ctrl+P", Cmd::Properties);
                ui.add_enabled_ui(self.last_file.is_some() || self.path.is_some(), |ui| item(ui, o, &format!("Montrer dans {}", crate::native::FILES), "", Cmd::Reveal));
                item(ui, o, "Timecode de départ…", "", Cmd::Timestamp);
                ui.separator();
                sub(ui, "Fichiers récents", |ui| self.recent_menu(ui, o));
                ui.separator();
                item(ui, o, "Quitter", "Alt+F4", Cmd::Quit);
            });
            sub(ui, "Édition", |ui| {
                ui.set_min_width(290.0);
                ui.add_enabled_ui(self.history.can_undo() || self.editing.is_some(), |ui| item(ui, o, "Annuler", "Ctrl+Z", Cmd::Undo));
                ui.add_enabled_ui(self.history.can_redo() || self.can_redo_typing(), |ui| item(ui, o, "Rétablir", "Ctrl+Y", Cmd::Redo));
                ui.separator();
                item(ui, o, "Couper", "Ctrl+X", Cmd::Cut);
                item(ui, o, "Copier", "Ctrl+C", Cmd::Copy);
                item(ui, o, "Coller", "Ctrl+V", Cmd::Paste);
                item(ui, o, "Sélectionner tout", "Ctrl+A", Cmd::SelectAll);
                item(ui, o, "Rechercher…", "Ctrl+F", Cmd::Find);
                item(ui, o, "Rechercher le suivant", "F3", Cmd::FindNext);
                item(ui, o, "Remplacer…", "Ctrl+H", Cmd::Replace);
                ui.separator();
                item(ui, o, "Rôles…", "Ctrl+R", Cmd::Roles);
                item(ui, o, "Préférences…", "", Cmd::Prefs);
            });
            sub(ui, "Phrase", |ui| {
                ui.set_min_width(290.0);
                item(ui, o, "Ouvrir / éditer / fermer la phrase", "Entrée", Cmd::ToggleEdit);
                item(ui, o, "Valider et passer à la suivante", "Maj+Entrée", Cmd::EditNext);
                item(ui, o, "Note et texte VO…", "Ctrl+I", Cmd::LineNotes);
                item(ui, o, "Lire la phrase à voix haute", "Ctrl+T", Cmd::Speak);
                item(ui, o, "Lire le texte VO à voix haute", "", Cmd::SpeakVo);
                item(ui, o, "Scinder à la tête de lecture", "Ctrl+Maj+K", Cmd::Split);
                item(ui, o, "Réunir avec la suivante", "Ctrl+Alt+K", Cmd::Join);
                item(ui, o, "Annuler la phrase", "Échap", Cmd::Cancel);
                item(ui, o, "Supprimer la phrase", "Ctrl+Suppr", Cmd::DeleteLine);
                sub(ui, "Déplacer la phrase", |ui| {
                    for t in 0..TRACKS {
                        item(ui, o, &format!("Piste {}", t + 1), &format!("Ctrl+F{}", t + 5), Cmd::MoveTrack(t));
                    }
                });
                item(ui, o, "Voix off", "Ctrl+U", Cmd::Off);
                ui.separator();
                sub(ui, "Piste", |ui| {
                    item(ui, o, "Piste suivante", "Ctrl+Bas", Cmd::TrackStep(1));
                    item(ui, o, "Piste précédente", "Ctrl+Haut", Cmd::TrackStep(-1));
                    for t in 0..TRACKS {
                        item(ui, o, &format!("Piste {}", t + 1), &format!("F{}", t + 5), Cmd::Track(t));
                    }
                });
                sub(ui, "Ajouter un signe", |ui| {
                    for (k, key) in SIGNS {
                        item(ui, o, k.label(), key, Cmd::Sign(k));
                    }
                    ui.separator();
                    item(ui, o, "Boucle", "0", Cmd::Loop);
                    item(ui, o, "Changement de plan", "1", Cmd::Shot);
                });
                sub(ui, "Réactions", |ui| {
                    for r in REACTIONS {
                        let key = if r.key.is_uppercase() { format!("Maj+{}", r.key) } else { r.key.to_uppercase().to_string() };
                        item(ui, o, r.text, &key, Cmd::Reaction(r.key));
                    }
                });
                item(ui, o, "Déplacer le signe à gauche", "Ctrl+Gauche", Cmd::MoveSign(-1));
                item(ui, o, "Déplacer le signe à droite", "Ctrl+Droite", Cmd::MoveSign(1));
                item(ui, o, "Supprimer le signe", "Suppr", Cmd::DeleteSign);
                item(ui, o, "Décrocher tous les signes", "Ctrl+Maj+D", Cmd::DetachAll);
            });
            sub(ui, "Outils", |ui| {
                ui.set_min_width(290.0);
                item(ui, o, "Détection des changements de plan…", "", Cmd::DetectShots);
                item(ui, o, "Proposer des phrases depuis le son…", "", Cmd::DetectLines);
                item(ui, o, "Vérifier", "F4", Cmd::Verify);
                item(ui, o, "Statistiques par rôle…", "", Cmd::Stats);
                item(ui, o, "Décaler la rythmo…", "", Cmd::Shift);
                item(ui, o, "Suivre un nouveau montage…", "", Cmd::Conform);
            });
            sub(ui, "Contrôle", |ui| {
                ui.set_min_width(290.0);
                item(ui, o, "Lecture / Pause", "Espace", Cmd::PlayPause);
                item(ui, o, "Lecture en boucle", "K", Cmd::PlayLoop);
                item(ui, o, "Réécouter la phrase avec élan", "Maj+K", Cmd::ReplayLine);
                item(ui, o, "Écouter ½ seconde avant", "Ctrl+J", Cmd::ListenAround(-1));
                item(ui, o, "Écouter ½ seconde après", "Ctrl+L", Cmd::ListenAround(1));
                item(ui, o, "Lecture inverse", "Bas", Cmd::Play(-1.0));
                item(ui, o, "Stop", "", Cmd::Stop);
                check(ui, o, self.chase.is_some(), "Suivre un timecode externe…", "", Cmd::Sync);
                sub(ui, "Images et secondes", |ui| {
                    item(ui, o, "Image suivante", "Alt+Droite", Cmd::Step(1));
                    item(ui, o, "Image précédente", "Alt+Gauche", Cmd::Step(-1));
                    item(ui, o, "Une seconde plus tard", "Page bas", Cmd::Seconds(1));
                    item(ui, o, "Une seconde plus tôt", "Page haut", Cmd::Seconds(-1));
                    item(ui, o, "Dix secondes plus tard", "Maj+Page bas", Cmd::Seconds(10));
                    item(ui, o, "Dix secondes plus tôt", "Maj+Page haut", Cmd::Seconds(-10));
                });
                sub(ui, "Vitesse", |ui| {
                    for r in [-10.0, -3.0, -1.0, -0.75, -0.5, -0.25, -0.125, 0.125, 0.25, 0.5, 0.75, 1.0, 3.0, 10.0f64] {
                        item(ui, o, &format!("{} × {}", if r < 0.0 { "Arrière" } else { "Avant" }, r.abs()), "", Cmd::Play(r));
                    }
                });
                sub(ui, "Signes, phrases et boucles", |ui| {
                    item(ui, o, "Signe précédent", "Gauche", Cmd::Sign1(-1));
                    item(ui, o, "Signe suivant", "Droite", Cmd::Sign1(1));
                    item(ui, o, "Phrase précédente", "Maj+Tab / F9", Cmd::Line(-1));
                    item(ui, o, "Phrase suivante", "Tab / F10", Cmd::Line(1));
                    item(ui, o, "Phrase précédente de ce rôle", "Ctrl+F9", Cmd::RoleLine(-1));
                    item(ui, o, "Phrase suivante de ce rôle", "Ctrl+F10", Cmd::RoleLine(1));
                    item(ui, o, "Boucle précédente", "F11", Cmd::LoopStep(-1));
                    item(ui, o, "Boucle suivante", "F12", Cmd::LoopStep(1));
                });
            });
            sub(ui, "Position", |ui| {
                ui.set_min_width(260.0);
                item(ui, o, "Aller au timecode…", "Ctrl+G", Cmd::Goto);
                ui.separator();
                item(ui, o, "Marquer cette position…", "Ctrl+D", Cmd::Mark);
                item(ui, o, "Supprimer une position…", "", Cmd::DeleteMark);
                if !self.doc.bookmarks.is_empty() {
                    ui.separator();
                    egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                        for b in &self.doc.bookmarks {
                            item(ui, o, &format!("[{}] {}", self.doc.rate.format(b.frame), b.label), "", Cmd::GotoFrame(b.frame));
                        }
                    });
                }
            });
            sub(ui, "Affichage", |ui| {
                ui.set_min_width(260.0);
                check(ui, o, self.show_text, "Texte", "Ctrl+Alt+F9", Cmd::ToggleText);
                check(ui, o, self.show_grid, "Grille et signes", "Ctrl+Alt+F10", Cmd::ToggleGrid);
                check(ui, o, self.settings.waveform, "Forme d'onde", "", Cmd::ToggleWave);
                check(ui, o, self.settings.overview, "Vue d'ensemble", "", Cmd::ToggleOverview);
                check(ui, o, self.settings.sign_bar, "Barre de signes", "", Cmd::ToggleSignBar);
                check(ui, o, self.fullscreen, "Plein écran", "Alt+Entrée", Cmd::Fullscreen);
                ui.separator();
                item(ui, o, "Zoom avant", "+", Cmd::Zoom(1.25));
                item(ui, o, "Zoom arrière", "-", Cmd::Zoom(0.8));
                ui.separator();
                check(ui, o, self.deinterlace, "Désentrelacer", "", Cmd::Deinterlace);
                check(ui, o, self.settings.high_quality, "Haute qualité", "", Cmd::HighQuality);
                ui.add_enabled_ui(self.video.as_ref().is_some_and(|v| v.source == v.path), |ui| {
                    item(ui, o, "Fluidifier cette vidéo…", "", Cmd::OptimizeVideo);
                });
                item(ui, o, "Vider le cache vidéo…", "", Cmd::ClearCache);
                ui.separator();
                check(ui, o, self.control_screen, "Écran de contrôle", "", Cmd::ControlScreen);
                sub(ui, "Écran comédien", |ui| self.actor_menu(ui, o));
                check(ui, o, self.remote.is_some(), "Tablettes…", "", Cmd::Tablets);
            });
            sub(ui, "Audio", |ui| {
                ui.set_min_width(240.0);
                item(ui, o, if self.vi { "Passer en VO" } else { "Passer en VI" }, "F2", Cmd::SwapAudio);
                ui.separator();
                item(ui, o, "Monter le volume", "Ctrl+Plus", Cmd::Volume(0.1));
                item(ui, o, "Baisser le volume", "Ctrl+Moins", Cmd::Volume(-0.1));
                check(ui, o, self.muted, "Couper le son", "Ctrl+M", Cmd::Mute);
                if self.stems.is_some() {
                    ui.separator();
                    for h in Heard::ALL {
                        check(ui, o, !self.vi && self.heard == h, h.label(), "", Cmd::Hear(h));
                    }
                }
                if let Some(v) = self.video.as_ref().filter(|v| v.info.audio_tracks.len() > 1) {
                    ui.separator();
                    for (i, t) in v.info.audio_tracks.iter().enumerate() {
                        check(ui, o, !self.vi && self.audio_track == i, t, "", Cmd::AudioTrack(i));
                    }
                }
            });
            sub(ui, "Voix", |ui| {
                ui.set_min_width(290.0);
                check(ui, o, self.rec.panel, "Enregistrement des voix", "", Cmd::VoicePanel);
                item(ui, o, if self.rec.busy() { "Arrêter l'enregistrement" } else { "Enregistrer une prise" }, "Ctrl+Maj+R", Cmd::Record);
                ui.add_enabled_ui(!self.rec.busy(), |ui| item(ui, o, "Enregistrer une voix libre", "", Cmd::RecordFree));
                item(ui, o, "Répéter sans enregistrer", "Ctrl+Maj+P", Cmd::Rehearse);
                item(ui, o, "Réécouter la prise", "Ctrl+Maj+L", Cmd::Relisten);
                item(ui, o, "Phrase suivante sans voix", "Ctrl+Maj+N", Cmd::NextMute);
                check(ui, o, self.settings.hear_takes, "Entendre les voix pendant la lecture", "", Cmd::HearTakes);
                ui.separator();
                item(ui, o, "Exporter les voix…", "", Cmd::ExportVoices);
                item(ui, o, "Plan de séance…", "", Cmd::SessionPlan);
                item(ui, o, "Plan de séance pour tableur…", "", Cmd::SessionSheet);
                item(ui, o, "Importer des prises…", "", Cmd::ImportTakes);
            });
            sub(ui, "DDD", |ui| {
                ui.set_min_width(240.0);
                let on = !self.settings.ddd_account.is_empty();
                item(ui, o, if on { "Compte DDD…" } else { "Se connecter à DDD…" }, "", Cmd::DddAccount);
                ui.separator();
                ui.add_enabled_ui(on, |ui| {
                    item(ui, o, "Envoyer vers DDD…", "", Cmd::DddSend);
                    item(ui, o, "Traitements DDD…", "", Cmd::DddWorks);
                });
                if !on {
                    crate::views::note(ui, "Facultatif. Demande une offre Studio, Pro ou Bêta Studio de DDD.");
                }
            });
            sub(ui, "Aide", |ui| {
                item(ui, o, "Rechercher une commande…", "Ctrl+K", Cmd::Palette);
                item(ui, o, "Raccourcis clavier", "F1", Cmd::Shortcuts);
                item(ui, o, "Page web", "", Cmd::Website);
                item(ui, o, "Voir les nouvelles versions", "", Cmd::Updates);
                item(ui, o, "Rechercher une mise à jour…", "", Cmd::CheckUpdates);
                item(ui, o, "Notes de version", "", Cmd::Notes);
                item(ui, o, "À propos de Rythmeo", "", Cmd::About);
            });
        });
    }

    fn actor_menu(&self, ui: &mut Ui, o: &mut Vec<Cmd>) {
        ui.set_min_width(240.0);
        for (i, m) in crate::monitors::list().iter().enumerate() {
            let on = self.actor.as_ref().is_some_and(|a| a.monitor == Some(*m));
            let name = format!("Écran {} ({} × {}){}", i + 1, m.width, m.height, if m.primary { ", principal" } else { "" });
            check(ui, o, on, &name, "", Cmd::ActorScreen(Some(i)));
        }
        check(ui, o, self.actor.as_ref().is_some_and(|a| a.monitor.is_none()), "Dans une fenêtre", "", Cmd::ActorScreen(None));
        ui.add_enabled_ui(self.actor.is_some(), |ui| item(ui, o, "Fermer", "Échap", Cmd::ActorOff));
        let start = self.settings.actor_at_start.is_some();
        ui.add_enabled_ui(start || self.actor.as_ref().is_some_and(|a| a.monitor.is_some()), |ui| {
            check(ui, o, start, "Ouvrir au lancement sur cet écran", "", Cmd::ActorAtStart);
        });
        ui.separator();
        check(ui, o, self.settings.actor_image, "Afficher l'image", "", Cmd::ActorImage);
        check(ui, o, self.settings.actor_next, "Annoncer la réplique suivante", "", Cmd::ActorNext);
        item(ui, o, "Agrandir la bande", "", Cmd::ActorZoom(1.2));
        item(ui, o, "Réduire la bande", "", Cmd::ActorZoom(1.0 / 1.2));
        sub(ui, "Mettre un rôle en avant", |ui| {
            check(ui, o, self.actor_role.is_none(), "Tous les rôles", "", Cmd::ActorRole(None));
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                for r in &self.doc.roles {
                    check(ui, o, self.actor_role.as_deref() == Some(&r.id), &r.name, "", Cmd::ActorRole(Some(r.id.clone())));
                }
            });
        });
    }

    pub fn main_window(&mut self, ctx: &egui::Context) {
        let mut cmds = Vec::new();
        if !self.fullscreen {
            egui::TopBottomPanel::top("menu").show(ctx, |ui| self.menus(ui, &mut cmds));
        }
        let pos = self.main_pos();
        egui::TopBottomPanel::bottom("rythmo").resizable(true).default_height(290.0).height_range(120.0..=600.0)
            .frame(egui::Frame::NONE).show(ctx, |ui| {
                let size = ui.available_size();
                self.rythmo(ui, size, pos, true, &mut cmds);
            });
        if !self.fullscreen {
            if self.settings.overview && !self.blank() {
                egui::TopBottomPanel::bottom("overview").exact_height(22.0).frame(egui::Frame::NONE).show(ctx, |ui| {
                    let left = ui.available_width() as f64 * self.band_style().sync as f64 / self.settings.zoom as f64;
                    let seen = (pos - left, pos - left + ui.available_width() as f64 / self.settings.zoom as f64);
                    if let Some(f) = rythmo::overview(ui, &self.doc, self.film_range(), pos, seen, self.dark()) {
                        self.leave_edit();
                        self.goto(f.round() as i64);
                    }
                });
            }
            if self.settings.sign_bar {
                egui::TopBottomPanel::bottom("signs").show(ctx, |ui| sign_bar(ui, &mut cmds));
            }
            egui::TopBottomPanel::bottom("bar").show(ctx, |ui| self.bar(ui, &mut cmds));
            egui::SidePanel::left("script").default_width(430.0).width_range(220.0..=800.0).show(ctx, |ui| self.script(ui, &mut cmds));
            if self.rec.panel {
                egui::SidePanel::right("voices").default_width(340.0).width_range(320.0..=600.0).show(ctx, |ui| self.voice_panel(ui, &mut cmds));
            }
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::BLACK)).show(ctx, |ui| {
            let r = ui.max_rect();
            if self.blank() && !self.fullscreen {
                self.textures[0] = None;
                return self.welcome(ui, &mut cmds);
            }
            self.video_view(ui, r, pos, 0);
            self.rec_overlay(ui, r);
            if self.video.is_none() && !self.opening() && !self.rec.busy() {
                let at = Rect::from_center_size(r.center() + Vec2::new(0.0, 22.0), Vec2::new(210.0, 30.0));
                if ui.put(at, egui::Button::new("Ouvrir une vidéo ou un son…")).clicked() {
                    cmds.push(Cmd::OpenVideo);
                }
            }
        });
        for c in cmds {
            self.run(c, ctx);
        }
    }

    /// Accueil : par où commencer.
    fn welcome(&self, ui: &mut Ui, cmds: &mut Vec<Cmd>) {
        ui.painter().rect_filled(ui.max_rect(), 0.0, ui.visuals().panel_fill);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| ui.vertical_centered(|ui| {
            ui.set_max_width(420.0);
            ui.add_space((ui.available_height() * 0.12).max(8.0));
            ui.label(RichText::new("Par où commencer ?").size(26.0));
            ui.add_space(14.0);
            let size = Vec2::new(300.0, 38.0);
            for (first, t, key, c) in [(true, "Ouvrir une vidéo ou un son…", "Ctrl+Maj+V", Cmd::OpenVideo), (false, "Ouvrir un projet…", "Ctrl+O", Cmd::Open)] {
                let b = if first { primary(t) } else { egui::Button::new(t) };
                if ui.add_sized(size, b).on_hover_text(command::key_label(key)).clicked() {
                    cmds.push(c);
                }
                ui.add_space(4.0);
            }
            note(ui, "Ou déposez un fichier dans la fenêtre.");
            if !self.settings.recent.is_empty() {
                ui.add_space(14.0);
                ui.strong("Fichiers récents");
                self.recent_menu(ui, cmds);
            }
            ui.add_space(14.0);
            if ui.link("Voir les raccourcis clavier").clicked() {
                cmds.push(Cmd::Shortcuts);
            }
        }));
    }

    pub fn control_window(&mut self, ctx: &egui::Context) {
        if !self.control_screen {
            self.textures[1] = None;
            return;
        }
        let vp = egui::ViewportBuilder::default().with_title("Écran de contrôle - Rythmeo");
        let vp = match self.settings.control_rect {
            Some([x, y, w, h]) if self.textures[1].is_none() => vp.with_position([x, y]).with_inner_size([w, h]),
            Some(_) => vp,
            None => vp.with_inner_size([960.0, 640.0]),
        };
        let mut close = false;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("control"), vp, |ctx, _| {
            egui::TopBottomPanel::bottom("c_rythmo").exact_height(200.0).frame(egui::Frame::NONE).show(ctx, |ui| {
                let size = ui.available_size();
                self.rythmo(ui, size, self.transport.pos, false, &mut Vec::new());
            });
            egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::BLACK)).show(ctx, |ui| {
                let r = ui.max_rect();
                self.video_view(ui, r, self.transport.pos, 1);
                self.rec_overlay(ui, r);
            });
            self.forward_keys(ctx);
            let (outer, inner) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().inner_rect));
            if let (Some(o), Some(i)) = (outer, inner) {
                self.settings.control_rect = Some([o.min.x, o.min.y, i.width(), i.height()]);
            }
            close = ctx.input(|i| i.viewport().close_requested());
        });
        if close {
            self.control_screen = false;
        }
    }

    /// Plein écran pour le comédien : la bande en grand, sans interface ni signes.
    pub fn actor_window(&mut self, ctx: &egui::Context) {
        let Some(actor) = &mut self.actor else {
            self.textures[2] = None;
            return;
        };
        actor.shown += 1;
        let (shown, monitor) = (actor.shown, actor.monitor);
        let mut vp = egui::ViewportBuilder::default().with_title("Rythmeo - Écran comédien");
        if shown == 1 {
            vp = match monitor {
                Some(m) => {
                    let k = if monitors::POINTS { 1.0 } else { ctx.pixels_per_point() };
                    vp.with_position([m.x as f32 / k + 40.0, m.y as f32 / k + 40.0]).with_inner_size([m.width as f32 / k * 0.6, m.height as f32 / k * 0.6])
                }
                None => vp.with_inner_size([1280.0, 720.0]),
            };
        }
        let mut close = false;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("actor"), vp, |ctx, class| {
            // Le plein écran s'applique à l'écran où se trouve la fenêtre : on attend qu'elle y soit.
            if shown == 4 && monitor.is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) {
                close = true;
            } else {
                self.forward_keys(ctx);
            }
            let frame = egui::Frame::NONE.fill(Color32::BLACK);
            if class == egui::ViewportClass::Embedded {
                egui::Window::new("Écran comédien").frame(frame).fixed_size([900.0, 500.0]).show(ctx, |ui| {
                    close |= self.actor_view(ui);
                });
            } else {
                egui::CentralPanel::default().frame(frame).show(ctx, |ui| close |= self.actor_view(ui));
            }
        });
        if close {
            self.actor = None;
        }
    }

    /// Réplique que le comédien dira ensuite : celle du rôle mis en avant, sinon la première qui vient.
    pub fn next_for_actor(&self) -> Option<usize> {
        self.doc.next_line(self.transport.frame(), self.actor_role.as_deref())
    }

    /// Contenu de l'écran comédien. Vrai si un double-clic demande d'en sortir.
    fn actor_view(&mut self, ui: &mut Ui) -> bool {
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click());
        let image = self.settings.actor_image && self.video.is_some();
        let band_h = rect.height() * if image { 0.36 } else { 0.6 };
        let band_top = if image { rect.bottom() - band_h } else { rect.center().y - band_h / 2.0 };
        if image {
            let r = Rect::from_min_max(rect.min, Pos2::new(rect.right(), band_top));
            self.video_view(ui, r, self.transport.pos, 2);
        }
        // Mêmes proportions que la bande principale (290 points de haut), quelle que soit la taille de l'écran.
        let band = Rect::from_min_size(Pos2::new(rect.left(), band_top), Vec2::new(rect.width(), band_h));
        let v = rythmo::View {
            still: true, misses: Default::default(),
            doc: &self.doc, pos: self.transport.pos, zoom: self.settings.zoom * self.settings.actor_zoom * band_h / 290.0, track: u8::MAX,
            show_text: true, show_grid: false, dark: self.band_style().dark(self.dark()), style: self.band_style(), caret: None, interactive: false, wave: None,
            focus: self.actor_role.as_deref().filter(|_| !self.contrast()),
            bold: self.contrast(),
        };
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(band), |ui| rythmo::show(ui, band.size(), &v));
        let frame = self.transport.frame();
        let mut info = self.doc.rate.format(frame);
        if let Some(l) = self.doc.loop_at(frame) {
            info = format!("Boucle {}    {info}", l.number);
        }
        let size = (rect.height() * 0.022).clamp(12.0, 34.0);
        let at = rect.right_top() + Vec2::new(-size, size * 0.6);
        // Lisible sur une image claire comme sur le noir.
        for (d, c) in [(1.5, Color32::BLACK), (0.0, Color32::from_gray(190))] {
            ui.painter().text(at + Vec2::splat(d), Align2::RIGHT_TOP, &info, FontId::monospace(size), c);
        }
        if let Some(l) = self.next_for_actor().filter(|_| self.settings.actor_next).map(|i| &self.doc.lines[i]) {
            let role = self.doc.role_of(l);
            let wait = self.doc.rate.seconds(l.start() - frame).ceil();
            let font = FontId::proportional((rect.height() * 0.04).clamp(15.0, 54.0));
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = rect.width() - 4.0 * size;
            for (t, c) in [
                (format!("Dans {wait:.0} s   "), Color32::from_gray(170)),
                (format!("{} : ", role.map_or("Sans rôle", |r| &r.name)), role.map_or(Color32::WHITE, |r| rythmo::role_color(r.color, true))),
                (l.clean_text(), Color32::WHITE),
            ] {
                job.append(&t, 0.0, egui::TextFormat { font_id: font.clone(), color: c, ..Default::default() });
            }
            // Au-dessus de la bande sur l'image, dessous sinon ; jamais coupée, quitte à prendre plusieurs lignes.
            let g = ui.painter().layout_job(job);
            let y = if image { band_top - g.size().y - size } else { band.bottom() + size };
            let at = Pos2::new(rect.left() + 2.0 * size, y);
            ui.painter().rect_filled(Rect::from_min_size(at, g.size()).expand(size * 0.5), 6.0, Color32::from_black_alpha(190));
            ui.painter().galley(at, g, Color32::WHITE);
        }
        self.rec_overlay(ui, rect);
        resp.double_clicked()
    }

    fn rythmo(&mut self, ui: &mut Ui, size: Vec2, pos: f64, interactive: bool, cmds: &mut Vec<Cmd>) {
        let caret = self.editing.as_ref().map(|e| rythmo::Caret { line: e.line, at: e.caret, sel: e.sel });
        let (left, right) = (pos - (size.x / self.settings.zoom) as f64, pos + (size.x / self.settings.zoom) as f64);
        let misses = self.doc.lines.iter().enumerate().filter(|(_, l)| interactive && l.last_frame() as f64 >= left && l.start() as f64 <= right)
            .map(|(i, _)| (i, self.misses(i))).filter(|m| !m.1.is_empty()).collect();
        let v = rythmo::View {
            still: self.still(), misses,
            doc: &self.doc, pos, zoom: self.settings.zoom, track: self.track, show_text: self.show_text,
            show_grid: self.show_grid, dark: self.band_style().dark(self.dark()), style: self.band_style(), caret, interactive,
            wave: self.wave.as_ref().zip(self.audio_source().map(|s| s.2)),
            focus: None,
            bold: self.contrast(),
        };
        let (acts, resp) = rythmo::show(ui, size, &v);
        // Lue à voix haute quand la phrase change, sauf pendant la lecture : elle couvrirait le film.
        let speech = self.band_speech();
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, &speech));
        let live = if self.transport.playing() { egui::accesskit::Live::Off } else { egui::accesskit::Live::Polite };
        ui.ctx().accesskit_node_builder(resp.id, |n| n.set_live(live));
        for a in acts {
            self.rythmo_action(a);
        }
        if interactive {
            resp.context_menu(|ui| self.line_menu(ui, cmds));
        }
    }

    /// Menu contextuel de la bande.
    fn line_menu(&self, ui: &mut Ui, o: &mut Vec<Cmd>) {
        let frame = self.transport.frame();
        let sign = self.doc.sign_at(self.track, frame);
        if let Some(line) = self.current_line() {
            let misses = self.misses(line);
            for m in &misses {
                let w = crate::app::word(&self.doc.lines[line].text, *m);
                ui.menu_button(format!("« {w} »"), |ui| {
                    match self.speller.borrow_mut().fixes(&w) {
                        None => {
                            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
                            note(ui, "Recherche…");
                        }
                        Some(f) if f.is_empty() => {
                            note(ui, "Aucune correction proposée");
                        }
                        Some(f) => for t in f.into_iter().take(8) {
                            item(ui, o, &t, "", Cmd::Respell { line, from: m.from, to: m.to, text: t.clone() });
                        },
                    }
                    ui.separator();
                    item(ui, o, "Ajouter au dictionnaire", "", Cmd::Learn(w.clone()));
                });
            }
            if !misses.is_empty() {
                ui.separator();
            }
            item(ui, o, "Éditer le texte", "Entrée", Cmd::ToggleEdit);
            item(ui, o, "Note et texte VO…", "Ctrl+I", Cmd::LineNotes);
            ui.menu_button("Changer de rôle", |ui| {
                self.role_items(ui, o);
                ui.separator();
                item(ui, o, "Liste des rôles…", "Ctrl+R", Cmd::Roles);
            });
            ui.menu_button("Changer de piste", |ui| {
                for t in 0..TRACKS {
                    item(ui, o, &format!("Piste {}", t + 1), "", Cmd::MoveTrack(t));
                }
            });
            item(ui, o, "Voix off", "Ctrl+U", Cmd::Off);
            item(ui, o, "Scinder à la tête de lecture", "Ctrl+Maj+K", Cmd::Split);
            item(ui, o, "Réunir avec la suivante", "Ctrl+Alt+K", Cmd::Join);
            item(ui, o, "Décrocher tous les signes", "", Cmd::DetachAll);
            item(ui, o, "Supprimer la phrase", "Ctrl+Suppr", Cmd::DeleteLine);
            ui.separator();
            item(ui, o, "Couper", "Ctrl+X", Cmd::Cut);
            item(ui, o, "Copier", "Ctrl+C", Cmd::Copy);
        }
        item(ui, o, "Coller", "Ctrl+V", Cmd::Paste);
        if let Some((i, j)) = sign {
            ui.separator();
            item(ui, o, "Supprimer le signe", "Suppr", Cmd::DeleteSign);
            item(ui, o, "Décrocher le signe", "", Cmd::Detach);
            let cur = self.doc.lines[i].signs[j].kind;
            ui.menu_button("Changer le type", |ui| {
                for k in SignKind::ALL.into_iter().filter(|k| k.is_in() == cur.is_in() && k.is_out() == cur.is_out()) {
                    check(ui, o, k == cur, k.label(), "", Cmd::ChangeKind(k));
                }
            });
        }
        ui.separator();
        item(ui, o, "Boucle", "0", Cmd::Loop);
        item(ui, o, "Changement de plan", "1", Cmd::Shot);
    }

    fn bar(&mut self, ui: &mut Ui, cmds: &mut Vec<Cmd>) {
        let frame = self.transport.frame();
        ui.horizontal(|ui| {
            let tc = RichText::new(self.doc.rate.format(frame)).monospace().size(26.0).strong();
            if ui.add(egui::Button::new(tc).frame(false)).on_hover_text(format!("Aller au timecode ({})", command::key_label("Ctrl+G"))).clicked() {
                cmds.push(Cmd::Goto);
            }
            ui.separator();
            if ui.button("⏮").on_hover_text("Boucle précédente").clicked() {
                cmds.push(Cmd::LoopStep(-1));
            }
            let playing = self.transport.playing();
            if ui.button(if playing { "⏸" } else { "▶" }).on_hover_text("Lecture / Pause (Espace)").clicked() {
                cmds.push(Cmd::PlayPause);
            }
            if ui.button("⏭").on_hover_text("Boucle suivante").clicked() {
                cmds.push(Cmd::LoopStep(1));
            }
            if self.repeat.is_some() {
                ui.label("en boucle");
            }
            if playing && self.transport.rate != 1.0 {
                ui.label(format!("× {}", self.transport.rate));
            }
            ui.separator();
            if let Some(l) = self.doc.loop_at(frame) {
                let i = self.doc.loops.iter().position(|x| x.frame == l.frame).unwrap();
                let d = self.doc.loop_end(i).map(|e| format!(" ({})", self.doc.rate.duration(e - l.frame))).unwrap_or_default();
                ui.label(format!("Boucle {}{d}", l.number));
                ui.separator();
            }
            ui.label(format!("Piste {}", self.track + 1));
            ui.separator();
            let (mode, col) = if self.editing.is_some() { ("ÉDITION", Color32::from_rgb(255, 170, 40)) } else { ("DÉTECTION", Color32::from_rgb(90, 150, 255)) };
            ui.label(RichText::new(mode).strong().color(col));
            ui.separator();
            // VO ou VI d'un clic ; la VI n'existe qu'avec un fichier associé.
            let (vi, f2) = (self.audio_file.is_some(), crate::command::key_label("F2"));
            if ui.selectable_label(!self.vi, self.heard_now().short()).on_hover_text(format!("Son de la vidéo ({f2})")).clicked() && self.vi {
                cmds.push(Cmd::SwapAudio);
            }
            let tip = if vi { format!("Fichier audio VI ({f2})") } else { "Aucune VI : Fichier > Associer une VI".into() };
            if ui.add_enabled(vi, egui::SelectableLabel::new(self.vi, "VI")).on_hover_text(&tip).on_disabled_hover_text(&tip).clicked() && !self.vi {
                cmds.push(Cmd::SwapAudio);
            }
            if self.muted {
                ui.label("muet");
            }
            if let Some(c) = &self.chase {
                let on = c.link.heard().is_some_and(|h| h.at.elapsed().as_millis() < 300);
                // Sans timecode, dire ce qui manque : c'est là que se perd le branchement.
                let word = match c.sound() {
                    _ if on => "SYNCHRO",
                    Some(false) => "SYNCHRO : aucun son",
                    Some(true) => "SYNCHRO : son sans timecode",
                    None => "SYNCHRO : en attente",
                };
                let t = RichText::new(word).strong().color(if on { Color32::from_rgb(60, 180, 90) } else { ui.visuals().warn_fg_color });
                let tip = match c.sound() {
                    _ if on => format!("Timecode reçu de « {} ».", c.link.name),
                    Some(false) => format!("Rien n'arrive par « {} » : vérifiez l'entrée choisie, la voie, et que la station lit.", c.link.name),
                    Some(true) => format!("« {} » reçoit un son qui n'est pas du LTC : vérifiez l'entrée et la voie.", c.link.name),
                    None => format!("En attente du timecode de « {} ».", c.link.name),
                } + " Un clic arrête le suivi.";
                if ui.button(t).on_hover_text(tip).clicked() {
                    cmds.push(Cmd::Sync);
                }
            }
            let mut v = self.settings.volume;
            let r = ui.add(egui::Slider::new(&mut v, 0.0..=1.0).show_value(false).step_by(0.1)).on_hover_text(format!("Volume {} % ({})", (v * 100.0).round(), crate::command::key_label("Ctrl + + / -")));
            // Lu par un lecteur d'écran, et dans les essais, en pour cent.
            r.widget_info(|| egui::WidgetInfo::slider(true, (v * 100.0).round() as f64, "Volume"));
            if r.changed() {
                self.set_volume(v);
            }
            if let Some(i) = self.current_line() {
                let l = &self.doc.lines[i];
                ui.separator();
                let role = self.doc.role_of(l);
                let c = role.map_or(ui.visuals().text_color(), |r| rythmo::role_color(r.color, self.dark()));
                ui.label(RichText::new(role.map_or("sans rôle", |r| &r.name)).color(c).strong());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(p) = &self.to_open {
                    if ui.link("Ouvrir").on_hover_text(p.display().to_string()).clicked() {
                        let _ = open::that(p);
                    }
                }
                if !self.messages.is_empty() {
                    let now = self.status();
                    let t = if now.is_empty() { RichText::new("Messages").color(note_color(ui.visuals().dark_mode)) } else { RichText::new(now).color(ui.visuals().warn_fg_color) };
                    let r = ui.menu_button(t, |ui| {
                        ui.set_max_width(520.0);
                        for m in self.messages.iter().rev().take(12) {
                            ui.label(m);
                        }
                    }).response.on_hover_text("Voir les derniers messages");
                    ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Polite));
                }
                // Le panneau des voix montre déjà l'avancement.
                if let Some(j) = self.rec.job.as_ref().filter(|_| !self.rec.panel) {
                    if ui.button("Annuler").clicked() {
                        j.cancel();
                    }
                    ui.add(egui::ProgressBar::new(j.progress()).desired_width(150.0).text(format!("Export {:.0} %", j.progress() * 100.0)));
                }
                self.ddd_badge(ui, cmds);
            });
        });
    }

    /// Vrai si le script montre la phrase `i` avec ce filtre.
    pub fn script_shows_with(&self, f: &ScriptFilter, i: usize) -> bool {
        let l = &self.doc.lines[i];
        match f {
            ScriptFilter::All => true,
            // Un rôle supprimé depuis ne cache rien.
            ScriptFilter::Role(r) => self.doc.role(r).is_none() || l.role.as_deref() == Some(r.as_str()),
            ScriptFilter::NoText => l.clean_text().trim().is_empty(),
            ScriptFilter::Noted => !l.note.is_empty(),
            ScriptFilter::NoVoice => self.line_voice(i) != Some(true),
        }
    }

    pub fn script_shows(&self, i: usize) -> bool {
        self.script_shows_with(&self.script_filter, i) && self.script_says(i, &plain(&self.script_text))
    }

    /// Vrai si la phrase, sa VO ou sa note contient ce texte, déjà passé par `plain`.
    fn script_says(&self, i: usize, wanted: &str) -> bool {
        let l = &self.doc.lines[i];
        wanted.is_empty() || [l.clean_text().as_str(), &l.vo, &l.note].iter().any(|t| plain(t).contains(wanted))
    }

    fn script_filter_choice(&mut self, ui: &mut Ui) {
        if matches!(&self.script_filter, ScriptFilter::Role(r) if self.doc.role(r).is_none()) {
            self.script_filter = ScriptFilter::All;
        }
        let label = |f: &ScriptFilter| match f {
            ScriptFilter::All => "Toutes les phrases".to_string(),
            ScriptFilter::Role(r) => self.doc.role(r).map_or_else(String::new, |r| format!("Rôle : {}", r.name)),
            ScriptFilter::NoText => "Sans texte".into(),
            ScriptFilter::NoVoice => "Sans voix gardée".into(),
            ScriptFilter::Noted => "Avec une note".into(),
        };
        let mut choices = vec![ScriptFilter::All];
        choices.extend(self.doc.roles.iter().map(|r| ScriptFilter::Role(r.id.clone())));
        choices.extend([ScriptFilter::NoText, ScriptFilter::NoVoice, ScriptFilter::Noted]);
        let mut pick = self.script_filter.clone();
        egui::ComboBox::from_id_salt("filtre-script").width(ui.available_width() - 8.0).selected_text(label(&pick)).show_ui(ui, |ui| {
            for c in choices {
                let t = label(&c);
                ui.selectable_value(&mut pick, c, t);
            }
        });
        self.script_filter = pick;
        ui.horizontal(|ui| {
            let clear = !self.script_text.is_empty();
            let room = ui.available_width() - if clear { 34.0 } else { 8.0 };
            ui.add(egui::TextEdit::singleline(&mut self.script_text).hint_text("Filtrer par texte…").desired_width(room));
            if clear && ui.button("✖").on_hover_text("Tout montrer").clicked() {
                self.script_text.clear();
            }
        });
    }

    /// Ce qu'on peut faire aux phrases choisies ensemble.
    fn picked_bar(&self, ui: &mut Ui, n: usize, o: &mut Vec<Cmd>) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(rythmeo_core::count(n, "phrase choisie"));
            if ui.button("✖").on_hover_text("Ne plus les choisir (Échap)").clicked() {
                o.push(Cmd::Cancel);
            }
            ui.menu_button("Rôle", |ui| self.role_items(ui, o));
            ui.menu_button("Piste", |ui| {
                for t in 0..TRACKS {
                    item(ui, o, &format!("Piste {}", t + 1), "", Cmd::MoveTrack(t));
                }
            });
            for (t, tip, c) in [("Décaler…", "Plus tôt ou plus tard", Cmd::ShiftPicked), ("Voix off", "Hors champ, ou non", Cmd::Off), ("Supprimer", "", Cmd::DeleteLine)] {
                let b = ui.button(t);
                let b = if tip.is_empty() { b } else { b.on_hover_text(tip) };
                if b.clicked() {
                    o.push(c);
                }
            }
        });
        ui.separator();
    }

    fn role_items(&self, ui: &mut Ui, o: &mut Vec<Cmd>) {
        item(ui, o, "Aucun rôle", "", Cmd::SetRole(None));
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for r in &self.doc.roles {
                item(ui, o, &r.name, "", Cmd::SetRole(Some(r.id.clone())));
            }
        });
    }

    fn script(&mut self, ui: &mut Ui, cmds: &mut Vec<Cmd>) {
        enum Row {
            Loop(usize),
            Line(usize),
        }
        if !self.doc.lines.is_empty() {
            self.script_filter_choice(ui);
        }
        let picked: std::collections::HashSet<usize> = self.picked_lines().into_iter().collect();
        if !picked.is_empty() {
            self.picked_bar(ui, picked.len(), cmds);
        }
        let mut rows = Vec::with_capacity(self.doc.lines.len() + self.doc.loops.len());
        let mut next = 0;
        for (i, l) in self.doc.lines.iter().enumerate() {
            while next < self.doc.loops.len() && self.doc.loops[next].frame <= l.start() {
                rows.push(Row::Loop(next));
                next += 1;
            }
            // Les boucles restent, comme repères.
            if self.script_shows(i) {
                rows.push(Row::Line(i));
            }
        }
        rows.extend((next..self.doc.loops.len()).map(Row::Loop));
        if !plain(&self.script_text).is_empty() {
            // On cherche une phrase : les repères de boucle la noieraient.
            rows.retain(|r| matches!(r, Row::Line(_)));
        }
        if rows.is_empty() && !self.doc.lines.is_empty() {
            ui.add_space(12.0);
            note(ui, "Aucune phrase ne correspond.");
            return;
        }
        if rows.is_empty() {
            ui.add_space(12.0);
            note(ui, "Les phrases s'affichent ici.\n\nPour en commencer une, placez-vous sur une image et tapez 2, ou cliquez sur la première flèche de la barre de signes.");
            return;
        }
        let frame = self.transport.frame();
        let cur = self.editing.as_ref().map(|e| e.line)
            .or_else(|| self.doc.line_at(self.track, frame))
            .or_else(|| self.doc.lines.iter().rposition(|l| l.start() <= frame));
        let h = 38.0;
        let mut area = egui::ScrollArea::vertical().auto_shrink(false);
        // Suit la lecture : la ligne courante est ramenée à l'écran quand elle change.
        let id = ui.id().with("cur");
        let last = ui.data(|d| d.get_temp::<Option<usize>>(id)).flatten();
        if cur != last {
            ui.data_mut(|d| d.insert_temp(id, cur));
            if let Some(n) = rows.iter().position(|r| matches!(r, Row::Line(i) if Some(*i) == cur)) {
                let full = h + ui.spacing().item_spacing.y;
                area = area.vertical_scroll_offset((n as f32 * full - ui.available_height() / 2.0).max(0.0));
            }
        }
        let mut go = None;
        let mut pick = None;
        area.show_rows(ui, h, rows.len(), |ui, range| {
            for row in &rows[range] {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
                let p = ui.painter_at(rect);
                let text = ui.visuals().text_color();
                match row {
                    Row::Loop(i) => {
                        let l = &self.doc.loops[*i];
                        p.rect_filled(rect, 2.0, ui.visuals().faint_bg_color);
                        let d = self.doc.loop_end(*i).map(|e| format!("   Durée : {}", self.doc.rate.duration(e - l.frame))).unwrap_or_default();
                        p.text(rect.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER,
                            format!("Boucle {}   {}{d}", l.number, self.doc.rate.format(l.frame)), FontId::proportional(14.0), Color32::from_rgb(90, 150, 255));
                        if resp.clicked() {
                            go = Some((l.frame, None));
                        }
                    }
                    Row::Line(i) => {
                        let l = &self.doc.lines[*i];
                        let chosen = picked.contains(i);
                        if chosen {
                            p.rect_filled(rect, 2.0, ui.visuals().selection.bg_fill.gamma_multiply(PICKED));
                            p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(4.0, h)), 0.0, ui.visuals().selection.stroke.color);
                        } else if Some(*i) == cur {
                            p.rect_filled(rect, 2.0, ui.visuals().selection.bg_fill.gamma_multiply(if picked.is_empty() { PICKED } else { PICKED / 2.0 }));
                        } else if resp.hovered() {
                            p.rect_filled(rect, 2.0, ui.visuals().faint_bg_color);
                        }
                        let role = self.doc.role_of(l);
                        let c = role.map_or(text, |r| rythmo::role_color(r.color, self.dark()));
                        let name = format!("{}{}", role.map_or("—", |r| &r.name), if l.off { " (off)" } else { "" });
                        p.text(rect.min + Vec2::new(8.0, 2.0), Align2::LEFT_TOP, name, FontId::proportional(13.0), c);
                        p.text(Pos2::new(rect.right() - 8.0, rect.top() + 3.0), Align2::RIGHT_TOP, self.doc.rate.format(l.start()), FontId::monospace(12.5), text);
                        let voice = self.line_voice(*i);
                        // Coupé avant la pastille de voix et la marque de note, jamais dessous.
                        let room = if !l.note.is_empty() { 40.0 } else if voice.is_some() { 24.0 } else { 8.0 };
                        let mut job = egui::text::LayoutJob::simple_singleline(l.clean_text(), FontId::proportional(14.0), text);
                        job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 8.0 - room);
                        let g = p.layout_job(job);
                        p.galley(Pos2::new(rect.left() + 8.0, rect.bottom() - 2.0 - g.size().y), g, text);
                        if let Some(kept) = voice {
                            let at = Pos2::new(rect.right() - 14.0, rect.bottom() - 10.0);
                            if kept {
                                p.circle_filled(at, 4.0, Color32::from_rgb(60, 180, 90));
                            } else {
                                p.circle_stroke(at, 3.5, (1.5, Color32::from_rgb(235, 170, 40)));
                            }
                        }
                        if !l.note.is_empty() {
                            rythmo::note_mark(&p, Pos2::new(rect.right() - 30.0, rect.bottom() - 15.0));
                        }
                        let tip = [("", l.clean_text()), ("VO : ", l.vo.clone()), ("Note : ", l.note.clone())];
                        let tip = tip.iter().filter(|t| !t.1.is_empty()).map(|(a, b)| format!("{a}{b}")).collect::<Vec<_>>().join("\n");
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, chosen || (picked.is_empty() && Some(*i) == cur),
                            format!("{}, {}, {}", role.map_or("Sans rôle", |r| &r.name), self.doc.rate.format(l.start()), if l.text.is_empty() { "sans texte".into() } else { l.clean_text() })));
                        let resp = if tip.is_empty() { resp } else { resp.on_hover_text(tip) };
                        let m = ui.input(|i| i.modifiers);
                        if resp.clicked() && (m.command || m.shift) {
                            pick = Some((*i, m.shift));
                        } else if resp.clicked() || resp.double_clicked() {
                            go = Some((l.start(), Some((l.track, resp.double_clicked().then_some(*i)))));
                        }
                    }
                }
            }
        });
        if let Some((i, range)) = pick {
            let shown: Vec<usize> = rows.iter().filter_map(|r| if let Row::Line(i) = r { Some(*i) } else { None }).collect();
            let at = |k: usize| shown.iter().position(|&x| x == k);
            // Maj + clic part de la dernière phrase choisie, sinon de la phrase courante.
            let from = shown.iter().copied().find(|&k| Some(self.place_of(k)) == self.pick_from).or(cur).and_then(at);
            let here = self.place_of(i);
            if let (true, Some(a), Some(b)) = (range, from, at(i)) {
                self.picked.extend(shown[a.min(b)..=a.max(b)].iter().map(|&k| (self.doc.lines[k].track, self.doc.lines[k].start())));
                self.pick_from.get_or_insert((self.doc.lines[shown[a]].track, self.doc.lines[shown[a]].start()));
            } else {
                if !self.picked.remove(&here) {
                    self.picked.insert(here);
                }
                self.pick_from = Some(here);
            }
        }
        if let Some((f, t)) = go {
            self.unpick();
            self.leave_edit();
            self.goto(f);
            if let Some((t, edit)) = t {
                self.track = t;
                if let Some(i) = edit {
                    self.enter_edit(i);
                }
            }
        }
    }

    /// Image demandée mais pas encore décodée.
    pub fn video_pending(&self) -> bool {
        self.video.as_ref().is_some_and(|v| v.error().is_none() && v.get(self.video_index(self.transport.pos)).is_none())
    }

    fn video_view(&mut self, ui: &mut Ui, rect: Rect, pos: f64, slot: usize) {
        let index = self.video_index(pos);
        let Some(v) = &self.video else {
            self.textures[slot] = None;
            let text = if self.opening() { "Ouverture…" } else { "Aucune image" };
            ui.painter().text(rect.center() - Vec2::new(0.0, 14.0), Align2::CENTER_CENTER, text, FontId::proportional(20.0), Color32::from_gray(150));
            return;
        };
        if slot == 0 {
            v.request(index, self.transport.rate < 0.0);
        }
        let found = v.get(index).map(|f| (index, f)).or_else(|| {
            let within = if self.transport.playing() { 12 } else { 0 };
            v.nearest(index, within)
        });
        if let Some((n, f)) = found {
            let size = [f.width, f.height];
            let same = |t: &&(i64, egui::TextureHandle)| t.0 == n && t.1.size() == size;
            if self.textures[slot].as_ref().filter(same).is_none() {
                // Une autre fenêtre montre déjà cette image : la même texture sert.
                if let Some(t) = self.textures.iter().flatten().find(same).cloned() {
                    self.textures[slot] = Some(t);
                } else {
                    let img = egui::ColorImage { size, pixels: opaque(&f.rgba) };
                    // La fenêtre principale est peinte en dernier : sa texture ne change plus une fois dessinée.
                    let own = self.textures[slot].as_ref().map(|t| t.1.id()).filter(|id| slot == 0 || self.textures[0].as_ref().is_none_or(|m| m.1.id() != *id));
                    match own {
                        Some(id) => {
                            self.textures.iter_mut().flatten().filter(|t| t.1.id() == id).for_each(|t| t.0 = n);
                            self.textures[slot].as_mut().unwrap().1.set(img, egui::TextureOptions::LINEAR);
                        }
                        None => self.textures[slot] = Some((n, ui.ctx().load_texture(format!("video{slot}"), img, egui::TextureOptions::LINEAR))),
                    }
                }
            }
        }
        if let Some((_, t)) = &self.textures[slot] {
            let s = Vec2::new(v.info.width as f32, v.info.height as f32);
            let k = (rect.width() / s.x).min(rect.height() / s.y);
            let r = Rect::from_center_size(rect.center(), s * k);
            ui.painter().image(t.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        if let Some(e) = v.error() {
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, e, FontId::proportional(16.0), Color32::LIGHT_RED);
        }
    }
}

/// Pixels vidéo, toujours opaques : pas de prémultiplication à calculer.
pub fn opaque(rgba: &[u8]) -> Vec<Color32> {
    rgba.as_chunks::<4>().0.iter().map(|p| Color32::from_rgb(p[0], p[1], p[2])).collect()
}

/// Barre de signes : ce que posent les touches du pavé numérique.
fn sign_bar(ui: &mut Ui, cmds: &mut Vec<Cmd>) {
    let blue = Color32::from_rgb(90, 150, 255);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (n, (k, key)) in SIGNS.into_iter().enumerate() {
            if n == 4 {
                // Avant : ce qui commence ou finit une phrase. Après : ce qui se pose dedans.
                ui.separator();
            }
            if rythmo::sign_button(ui, k, &command::key_label(key)).clicked() {
                cmds.push(Cmd::Sign(k));
            }
        }
        ui.separator();
        let cross = |p: &egui::Painter, c: Pos2, _: Color32| {
            for d in [-1.0, 1.0] {
                p.line_segment([c - Vec2::new(5.0, 5.0 * d), c + Vec2::new(5.0, 5.0 * d)], egui::Stroke::new(2.0_f32, blue));
            }
        };
        if rythmo::icon_button(ui, "Boucle", "0", cross).clicked() {
            cmds.push(Cmd::Loop);
        }
        let dashes = |p: &egui::Painter, c: Pos2, ink: Color32| {
            p.extend(egui::Shape::dashed_line(&[c - Vec2::new(0.0, 8.0), c + Vec2::new(0.0, 8.0)], egui::Stroke::new(1.5_f32, ink), 4.0, 3.0));
        };
        if rythmo::icon_button(ui, "Changement de plan", "1", dashes).clicked() {
            cmds.push(Cmd::Shot);
        }
    });
}

/// Phrases montrées dans le script.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ScriptFilter {
    #[default]
    All,
    /// Identifiant du rôle.
    Role(String),
    NoText,
    NoVoice,
    Noted,
}
