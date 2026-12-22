//! Fenêtre principale : menus, script, vidéo, cartouche, rythmo, écran de contrôle.

use crate::app::App;
use crate::command::{self, Cmd};
use crate::ddd::Heard;
use crate::monitors;
use crate::rythmo;
use rythmeo_core::{reactions::REACTIONS, SignKind, TRACKS};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Ui, Vec2};

fn item(ui: &mut Ui, out: &mut Vec<Cmd>, label: &str, key: &str, c: Cmd) {
    if ui.add(egui::Button::new(label).shortcut_text(command::key_label(key))).clicked() {
        out.push(c);
        ui.close_menu();
    }
}

fn check(ui: &mut Ui, out: &mut Vec<Cmd>, on: bool, label: &str, key: &str, c: Cmd) {
    let l = format!("{} {label}", if on { "✔" } else { "    " });
    item(ui, out, &l, key, c);
}

impl App {
    fn menus(&self, ui: &mut Ui, o: &mut Vec<Cmd>) {
        egui::menu::bar(ui, |ui| {
            ui.menu_button("Fichier", |ui| {
                ui.set_min_width(290.0);
                item(ui, o, "Nouveau", "Ctrl+N", Cmd::New);
                item(ui, o, "Ouvrir…", "Ctrl+O", Cmd::Open);
                item(ui, o, "Ouvrir une sauvegarde…", "", Cmd::OpenBackup);
                item(ui, o, "Enregistrer", "Ctrl+S", Cmd::Save);
                item(ui, o, "Enregistrer sous…", "Ctrl+Maj+S", Cmd::SaveAs);
                item(ui, o, "Enregistrer une copie sous…", "Ctrl+Alt+S", Cmd::SaveCopy);
                ui.menu_button("Importer", |ui| {
                    item(ui, o, "Détection…", "", Cmd::ImportDetection);
                    item(ui, o, "Sous-titres…", "", Cmd::ImportSubtitles);
                    item(ui, o, "Liste de rôles…", "", Cmd::ImportRoles);
                });
                ui.menu_button("Exporter", |ui| {
                    item(ui, o, "Script et croisillé…", "Ctrl+E", Cmd::ExportScript);
                    item(ui, o, "Sous-titres…", "Ctrl+Maj+E", Cmd::ExportSubtitles);
                });
                ui.separator();
                item(ui, o, "Ouvrir une vidéo ou un son…", "Ctrl+Maj+V", Cmd::OpenVideo);
                item(ui, o, "Associer un fichier audio…", "", Cmd::OpenAudio);
                item(ui, o, "Propriétés", "Ctrl+P", Cmd::Properties);
                ui.separator();
                ui.menu_button("Fichiers récents", |ui| self.recent_menu(ui, o));
                ui.separator();
                item(ui, o, "Quitter", "Alt+F4", Cmd::Quit);
            });
            ui.menu_button("Édition", |ui| {
                ui.set_min_width(290.0);
                ui.add_enabled_ui(self.history.can_undo() || self.editing.is_some(), |ui| item(ui, o, "Annuler", "Ctrl+Z", Cmd::Undo));
                ui.add_enabled_ui(self.history.can_redo(), |ui| item(ui, o, "Rétablir", "Ctrl+Y", Cmd::Redo));
                ui.separator();
                item(ui, o, "Couper", "Ctrl+X", Cmd::Cut);
                item(ui, o, "Copier", "Ctrl+C", Cmd::Copy);
                item(ui, o, "Coller", "Ctrl+V", Cmd::Paste);
                item(ui, o, "Sélectionner tout", "Ctrl+A", Cmd::SelectAll);
                item(ui, o, "Rechercher…", "Ctrl+F", Cmd::Find);
                item(ui, o, "Rechercher le suivant", "F3", Cmd::FindNext);
                item(ui, o, "Remplacer…", "Ctrl+H", Cmd::Replace);
                ui.separator();
                ui.menu_button("Piste", |ui| {
                    item(ui, o, "Piste suivante", "Ctrl+Bas", Cmd::TrackStep(1));
                    item(ui, o, "Piste précédente", "Ctrl+Haut", Cmd::TrackStep(-1));
                    for t in 0..TRACKS {
                        item(ui, o, &format!("Piste {}", t + 1), &format!("F{}", t + 5), Cmd::Track(t));
                    }
                });
                ui.menu_button("Ajouter un signe", |ui| {
                    use SignKind::*;
                    for (k, key) in [(InOpen, "2"), (OutOpen, "3"), (InClose, "Ctrl+2"), (OutClose, "Ctrl+3"), (Mpb, "4"), (Fvr, "5"), (Neutral, "6"), (A, "7"), (I, "Ctrl+6"), (O, "8"), (Weuque, "9")] {
                        item(ui, o, k.label(), key, Cmd::Sign(k));
                    }
                    ui.separator();
                    item(ui, o, "Boucle", "0", Cmd::Loop);
                    item(ui, o, "Changement de plan", "1", Cmd::Shot);
                });
                ui.menu_button("Réactions", |ui| {
                    for r in REACTIONS {
                        let key = if r.key.is_uppercase() { format!("Maj+{}", r.key) } else { r.key.to_uppercase().to_string() };
                        item(ui, o, r.text, &key, Cmd::Reaction(r.key));
                    }
                });
                item(ui, o, "Déplacer le signe à gauche", "Ctrl+Gauche", Cmd::MoveSign(-1));
                item(ui, o, "Déplacer le signe à droite", "Ctrl+Droite", Cmd::MoveSign(1));
                item(ui, o, "Supprimer le signe", "Suppr", Cmd::DeleteSign);
                item(ui, o, "Décrocher tous les signes", "Ctrl+Maj+D", Cmd::DetachAll);
                ui.separator();
                item(ui, o, "Ouvrir / éditer / fermer la phrase", "Entrée", Cmd::ToggleEdit);
                item(ui, o, "Annuler la phrase", "Échap", Cmd::Cancel);
                item(ui, o, "Supprimer la phrase", "Ctrl+Suppr", Cmd::DeleteLine);
                ui.menu_button("Déplacer la phrase", |ui| {
                    for t in 0..TRACKS {
                        item(ui, o, &format!("Piste {}", t + 1), &format!("Ctrl+F{}", t + 5), Cmd::MoveTrack(t));
                    }
                });
                item(ui, o, "Voix off", "Ctrl+U", Cmd::Off);
                ui.separator();
                item(ui, o, "Rôles…", "Ctrl+R", Cmd::Roles);
                item(ui, o, "Détection des changements de plan…", "", Cmd::DetectShots);
                item(ui, o, "Proposer des phrases depuis le son…", "", Cmd::DetectLines);
                item(ui, o, "Vérifier", "F4", Cmd::Verify);
                item(ui, o, "Statistiques par rôle…", "", Cmd::Stats);
                item(ui, o, "Décaler la rythmo…", "", Cmd::Shift);
                ui.separator();
                item(ui, o, "Préférences…", "", Cmd::Prefs);
            });
            ui.menu_button("Contrôle", |ui| {
                ui.set_min_width(290.0);
                item(ui, o, "Lecture / Pause", "Espace", Cmd::PlayPause);
                item(ui, o, "Lecture en boucle", "K", Cmd::PlayLoop);
                item(ui, o, "Réécouter la phrase avec élan", "Maj+K", Cmd::ReplayLine);
                item(ui, o, "Lecture inverse", "Bas", Cmd::Play(-1.0));
                item(ui, o, "Stop", "", Cmd::Stop);
                item(ui, o, "Image suivante", "Alt+Droite", Cmd::Step(1));
                item(ui, o, "Image précédente", "Alt+Gauche", Cmd::Step(-1));
                item(ui, o, "Une seconde plus tard", "Page bas", Cmd::Seconds(1));
                item(ui, o, "Une seconde plus tôt", "Page haut", Cmd::Seconds(-1));
                item(ui, o, "Dix secondes plus tard", "Maj+Page bas", Cmd::Seconds(10));
                item(ui, o, "Dix secondes plus tôt", "Maj+Page haut", Cmd::Seconds(-10));
                ui.menu_button("Vitesse", |ui| {
                    for r in [-10.0, -3.0, -1.0, -0.75, -0.5, -0.25, -0.125, 0.125, 0.25, 0.5, 0.75, 1.0, 3.0, 10.0f64] {
                        item(ui, o, &format!("{} × {}", if r < 0.0 { "Arrière" } else { "Avant" }, r.abs()), "", Cmd::Play(r));
                    }
                });
                ui.separator();
                item(ui, o, "Signe précédent", "Gauche", Cmd::Sign1(-1));
                item(ui, o, "Signe suivant", "Droite", Cmd::Sign1(1));
                item(ui, o, "Phrase précédente", "Maj+Tab / F9", Cmd::Line(-1));
                item(ui, o, "Phrase suivante", "Tab / F10", Cmd::Line(1));
                item(ui, o, "Phrase précédente de ce rôle", "Ctrl+F9", Cmd::RoleLine(-1));
                item(ui, o, "Phrase suivante de ce rôle", "Ctrl+F10", Cmd::RoleLine(1));
                item(ui, o, "Boucle précédente", "F11", Cmd::LoopStep(-1));
                item(ui, o, "Boucle suivante", "F12", Cmd::LoopStep(1));
                ui.separator();
                item(ui, o, "Changer le timestamp…", "", Cmd::Timestamp);
            });
            ui.menu_button("Position", |ui| {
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
            ui.menu_button("Affichage", |ui| {
                ui.set_min_width(260.0);
                check(ui, o, self.show_text, "Texte", "Ctrl+Alt+F9", Cmd::ToggleText);
                check(ui, o, self.show_grid, "Grille et signes", "Ctrl+Alt+F10", Cmd::ToggleGrid);
                check(ui, o, self.settings.waveform, "Forme d'onde", "", Cmd::ToggleWave);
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
                ui.menu_button("Écran comédien", |ui| self.actor_menu(ui, o));
                check(ui, o, self.remote.is_some(), "Tablettes…", "", Cmd::Tablets);
            });
            ui.menu_button("Audio", |ui| {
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
            ui.menu_button("Voix", |ui| {
                ui.set_min_width(290.0);
                check(ui, o, self.rec.panel, "Enregistrement des voix", "", Cmd::VoicePanel);
                item(ui, o, if self.rec.busy() { "Arrêter l'enregistrement" } else { "Enregistrer une prise" }, "Ctrl+Maj+R", Cmd::Record);
                item(ui, o, "Phrase suivante sans voix", "Ctrl+Maj+N", Cmd::NextMute);
                check(ui, o, self.settings.hear_takes, "Entendre les voix pendant la lecture", "", Cmd::HearTakes);
                ui.separator();
                item(ui, o, "Exporter les voix…", "", Cmd::ExportVoices);
                item(ui, o, "Exporter une maquette vidéo…", "", Cmd::ExportMockup);
                item(ui, o, "Plan de séance…", "", Cmd::SessionPlan);
                item(ui, o, "Importer des prises…", "", Cmd::ImportTakes);
            });
            ui.menu_button("DDD", |ui| {
                ui.set_min_width(240.0);
                let on = !self.settings.ddd_account.is_empty();
                item(ui, o, if on { "Compte DDD…" } else { "Se connecter à DDD…" }, "", Cmd::DddAccount);
                ui.separator();
                ui.add_enabled_ui(on, |ui| {
                    item(ui, o, "Envoyer vers DDD…", "", Cmd::DddSend);
                    item(ui, o, "Traitements DDD…", "", Cmd::DddWorks);
                });
                if !on {
                    ui.weak("Facultatif. Demande une offre Studio, Pro ou Bêta Studio de DDD.");
                }
            });
            ui.menu_button("Aide", |ui| {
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
        item(ui, o, "Agrandir la bande", "", Cmd::ActorZoom(1.2));
        item(ui, o, "Réduire la bande", "", Cmd::ActorZoom(1.0 / 1.2));
        ui.menu_button("Mettre un rôle en avant", |ui| {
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
            egui::TopBottomPanel::bottom("bar").show(ctx, |ui| self.bar(ui, &mut cmds));
            egui::SidePanel::left("script").default_width(430.0).width_range(220.0..=800.0).show(ctx, |ui| self.script(ui));
            if self.rec.panel {
                egui::SidePanel::right("voices").default_width(340.0).width_range(320.0..=600.0).show(ctx, |ui| self.voice_panel(ui, &mut cmds));
            }
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::BLACK)).show(ctx, |ui| {
            let r = ui.max_rect();
            self.video_view(ui, r, pos, 0);
            self.rec_overlay(ui, r);
        });
        for c in cmds {
            self.run(c, ctx);
        }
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
            doc: &self.doc, pos: self.transport.pos, zoom: self.settings.zoom * self.settings.actor_zoom * band_h / 290.0, track: u8::MAX,
            show_text: true, show_grid: false, dark: true, caret: None, interactive: false, wave: None,
            focus: self.actor_role.as_deref().filter(|_| !self.settings.contrast),
            bold: self.settings.contrast,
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
        self.rec_overlay(ui, rect);
        resp.double_clicked()
    }

    fn rythmo(&mut self, ui: &mut Ui, size: Vec2, pos: f64, interactive: bool, cmds: &mut Vec<Cmd>) {
        let caret = self.editing.as_ref().map(|e| rythmo::Caret { line: e.line, at: e.caret, sel: e.sel });
        let v = rythmo::View {
            doc: &self.doc, pos, zoom: self.settings.zoom, track: self.track, show_text: self.show_text,
            show_grid: self.show_grid, dark: self.settings.dark, caret, interactive,
            wave: self.wave.as_ref().zip(self.audio_source().map(|s| s.2)),
            focus: None,
            bold: self.settings.contrast,
        };
        let (acts, resp) = rythmo::show(ui, size, &v);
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
        if self.current_line().is_some() {
            item(ui, o, "Éditer le texte", "Entrée", Cmd::ToggleEdit);
            ui.menu_button("Changer de rôle", |ui| {
                item(ui, o, "Aucun rôle", "", Cmd::SetRole(None));
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for r in &self.doc.roles {
                        item(ui, o, &r.name, "", Cmd::SetRole(Some(r.id.clone())));
                    }
                });
                ui.separator();
                item(ui, o, "Liste des rôles…", "Ctrl+R", Cmd::Roles);
            });
            ui.menu_button("Changer de piste", |ui| {
                for t in 0..TRACKS {
                    item(ui, o, &format!("Piste {}", t + 1), "", Cmd::MoveTrack(t));
                }
            });
            item(ui, o, "Voix off", "Ctrl+U", Cmd::Off);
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
            ui.label(RichText::new(self.doc.rate.format(frame)).monospace().size(26.0).strong());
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
            let tip = if vi { format!("Fichier audio VI ({f2})") } else { "Aucune VI : Fichier > Associer un fichier audio".into() };
            if ui.add_enabled(vi, egui::SelectableLabel::new(self.vi, "VI")).on_hover_text(&tip).on_disabled_hover_text(&tip).clicked() && !self.vi {
                cmds.push(Cmd::SwapAudio);
            }
            if self.muted {
                ui.label("muet");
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
                let c = role.map_or(ui.visuals().text_color(), |r| rythmo::role_color(r.color, self.settings.dark));
                ui.label(RichText::new(role.map_or("sans rôle", |r| &r.name)).color(c).strong());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(self.status()).color(ui.visuals().warn_fg_color));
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
            ScriptFilter::NoVoice => self.line_voice(i) != Some(true),
        }
    }

    pub fn script_shows(&self, i: usize) -> bool {
        self.script_shows_with(&self.script_filter, i)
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
        };
        let mut choices = vec![ScriptFilter::All];
        choices.extend(self.doc.roles.iter().map(|r| ScriptFilter::Role(r.id.clone())));
        choices.extend([ScriptFilter::NoText, ScriptFilter::NoVoice]);
        let mut pick = self.script_filter.clone();
        egui::ComboBox::from_id_salt("filtre-script").width(ui.available_width() - 8.0).selected_text(label(&pick)).show_ui(ui, |ui| {
            for c in choices {
                let t = label(&c);
                ui.selectable_value(&mut pick, c, t);
            }
        });
        self.script_filter = pick;
    }

    fn script(&mut self, ui: &mut Ui) {
        enum Row {
            Loop(usize),
            Line(usize),
        }
        if !self.doc.lines.is_empty() {
            self.script_filter_choice(ui);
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
        if rows.is_empty() {
            ui.add_space(12.0);
            ui.weak(command::key_label("Le script s'affiche ici.\n\nOuvrez une vidéo (Ctrl+Maj+V) ou un DetX (Ctrl+O), placez-vous sur une image puis tapez 2 pour commencer une phrase."));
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
                        if Some(*i) == cur {
                            p.rect_filled(rect, 2.0, ui.visuals().selection.bg_fill.gamma_multiply(0.45));
                        } else if resp.hovered() {
                            p.rect_filled(rect, 2.0, ui.visuals().faint_bg_color);
                        }
                        let role = self.doc.role_of(l);
                        let c = role.map_or(text, |r| rythmo::role_color(r.color, self.settings.dark));
                        let name = format!("{}{}", role.map_or("—", |r| &r.name), if l.off { " (off)" } else { "" });
                        p.text(rect.min + Vec2::new(8.0, 2.0), Align2::LEFT_TOP, name, FontId::proportional(13.0), c);
                        p.text(Pos2::new(rect.right() - 8.0, rect.top() + 3.0), Align2::RIGHT_TOP, self.doc.rate.format(l.start()), FontId::monospace(11.0), text.gamma_multiply(0.6));
                        p.text(Pos2::new(rect.left() + 8.0, rect.bottom() - 2.0), Align2::LEFT_BOTTOM, l.clean_text(), FontId::proportional(14.0), text);
                        if let Some(kept) = self.line_voice(*i) {
                            let at = Pos2::new(rect.right() - 14.0, rect.bottom() - 10.0);
                            if kept {
                                p.circle_filled(at, 4.0, Color32::from_rgb(60, 180, 90));
                            } else {
                                p.circle_stroke(at, 3.5, (1.5, Color32::from_rgb(235, 170, 40)));
                            }
                        }
                        let resp = if l.text.is_empty() { resp } else { resp.on_hover_text(l.clean_text()) };
                        if resp.clicked() || resp.double_clicked() {
                            go = Some((l.start(), Some((l.track, resp.double_clicked().then_some(*i)))));
                        }
                    }
                }
            }
        });
        if let Some((f, t)) = go {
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
            test_card(ui, rect, if self.opening() { "Ouverture…" } else { "Aucune image" });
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
            if self.textures[slot].as_ref().is_none_or(|t| t.0 != n || t.1.size() != [f.width, f.height]) {
                let img = egui::ColorImage { size: [f.width, f.height], pixels: opaque(&f.rgba) };
                match &mut self.textures[slot] {
                    Some((k, t)) => {
                        t.set(img, egui::TextureOptions::LINEAR);
                        *k = n;
                    }
                    None => self.textures[slot] = Some((n, ui.ctx().load_texture(format!("video{slot}"), img, egui::TextureOptions::LINEAR))),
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
    rgba.chunks_exact(4).map(|p| Color32::from_rgb(p[0], p[1], p[2])).collect()
}

/// Mire affichée sans vidéo.
fn test_card(ui: &Ui, rect: Rect, text: &str) {
    let p = ui.painter_at(rect);
    let cols = [(190, 190, 190), (190, 190, 20), (20, 190, 190), (20, 190, 20), (190, 20, 190), (190, 20, 20), (20, 20, 190)];
    let w = rect.width() / cols.len() as f32;
    for (i, c) in cols.iter().enumerate() {
        let r = Rect::from_min_size(rect.min + Vec2::new(i as f32 * w, 0.0), Vec2::new(w + 1.0, rect.height() * 0.8));
        p.rect_filled(r, 0.0, Color32::from_rgb(c.0, c.1, c.2).gamma_multiply(0.45));
    }
    p.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(30.0), Color32::WHITE);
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
}
