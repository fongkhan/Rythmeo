//! Préférences, rangées en onglets.

use crate::app::App;
use crate::dialogs::{buttons, Answer};
use crate::rythmo::{self, STYLES};
use crate::settings::Settings;
use eframe::egui::{self, Ui};
use rythmeo_core::{Document, Line, Sign, SignKind};

const TABS: [&str; 5] = ["Affichage", "Bande rythmo", "Écriture", "Image et son", "Fichiers"];

impl App {
    pub fn prefs_ui(&mut self, ui: &mut Ui, s: &mut Settings) -> Answer {
        // L'onglet ouvert reste le même d'une fois à l'autre.
        let id = egui::Id::new("onglet-preferences");
        let mut tab = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0);
        ui.horizontal(|ui| {
            for (i, t) in TABS.iter().enumerate() {
                ui.selectable_value(&mut tab, i, egui::RichText::new(*t).size(15.0));
            }
        });
        ui.data_mut(|d| d.insert_temp(id, tab));
        ui.separator();
        // Même taille d'un onglet à l'autre : les boutons ne bougent pas sous la souris.
        ui.allocate_ui(egui::vec2(600.0, 230.0), |ui| {
            ui.set_min_size(egui::vec2(600.0, 230.0));
            match tab {
                0 => {
                    ui.horizontal(|ui| {
                        ui.label("Apparence :");
                        for (auto, dark, label) in [(true, s.dark, "Comme l'ordinateur"), (false, true, "Sombre"), (false, false, "Claire")] {
                            if ui.radio(s.dark_auto == auto && s.dark == dark, label).clicked() {
                                (s.dark_auto, s.dark) = (auto, dark);
                            }
                        }
                    });
                    ui.checkbox(&mut s.follow_system, "Suivre les réglages d'accessibilité de l'ordinateur : contraste, animations, taille du texte");
                    ui.horizontal(|ui| {
                        ui.label("Taille de l'interface :");
                        ui.add(egui::Slider::new(&mut s.ui_scale, 1.0..=2.0).step_by(0.1).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)));
                    });
                    ui.checkbox(&mut s.contrast, "Contraste renforcé : traits plus épais, signes plus grands, aucun rôle estompé");
                }
                1 => self.band_prefs(ui, s),
                2 => {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut s.spell, "Souligner les mots inconnus, avec le correcteur de l'ordinateur. Langue du texte :");
                        ui.add(egui::TextEdit::singleline(&mut s.ttal_lang).desired_width(50.0)).on_hover_text("fr, fr-CA, en…");
                    });
                    if s.spell && s.ttal_lang == self.settings.ttal_lang && self.speller.borrow().missing {
                        ui.colored_label(ui.visuals().warn_fg_color, "L'ordinateur n'a pas de dictionnaire pour cette langue.");
                    }
                    ui.checkbox(&mut s.ask_role, "Demander le rôle à chaque nouvelle phrase");
                    ui.checkbox(&mut s.auto_close_reactions, "Fermer automatiquement les réacs");
                }
                3 => {
                    ui.strong("Vidéo");
                    ui.checkbox(&mut s.control_screen_at_start, "Afficher l'écran de contrôle au lancement");
                    ui.label("Décalage de l'écran principal par rapport à l'écran de contrôle :");
                    ui.add(egui::Slider::new(&mut s.main_delay_ms, -500..=500).suffix(" ms"));
                    ui.add_space(6.0);
                    ui.strong("Son");
                    ui.horizontal(|ui| {
                        ui.label("Sortie :");
                        let own = "Celle de l'ordinateur";
                        egui::ComboBox::from_id_salt("sortie-son").width(300.0).selected_text(s.output_name.as_deref().unwrap_or(own)).show_ui(ui, |ui| {
                            // Relue au plus toutes les deux secondes : l'énumération prend un moment.
                            let id = egui::Id::new("sorties-son");
                            let seen = ui.data(|d| d.get_temp::<(std::time::Instant, Vec<String>)>(id)).filter(|(t, _)| t.elapsed().as_secs() < 2);
                            let (_, list) = seen.unwrap_or_else(|| {
                                let v = (std::time::Instant::now(), rythmeo_media::audio::outputs());
                                ui.data_mut(|d| d.insert_temp(id, v.clone()));
                                v
                            });
                            ui.selectable_value(&mut s.output_name, None, own);
                            for n in list {
                                ui.selectable_value(&mut s.output_name, Some(n.clone()), n);
                            }
                        });
                    });
                    ui.label("Retard du son à compenser, en plus de celui qu'annonce la carte son (casque Bluetooth…) :");
                    ui.add(egui::Slider::new(&mut s.audio_latency_ms, 0..=500).suffix(" ms"));
                }
                _ => {
                    ui.checkbox(&mut s.prefix_copies, "Préfixer les copies enregistrées par « Copie de »");
                    ui.checkbox(&mut s.reopen_last, "Rouvrir le dernier projet au lancement");
                    ui.add_space(6.0);
                    ui.strong("Sauvegarde automatique");
                    ui.checkbox(&mut s.autosave, "Activer la sauvegarde automatique");
                    ui.horizontal(|ui| {
                        ui.label("Intervalle :");
                        ui.add(egui::DragValue::new(&mut s.autosave_minutes).range(1..=120).suffix(" min"));
                    });
                    #[cfg(windows)]
                    if !crate::package::from_store() {
                        ui.add_space(6.0);
                        ui.strong("Fichiers .detx dans Windows");
                        self.association_ui(ui);
                    }
                    if !crate::package::from_store() {
                        ui.add_space(6.0);
                        ui.strong("Mises à jour");
                        let mut on = s.check_updates && s.updates_asked;
                        if ui.checkbox(&mut on, "Chercher une nouvelle version au lancement (une fois par jour, sur GitHub)").changed() {
                            (s.check_updates, s.updates_asked) = (on, true);
                        }
                    }
                }
            }
        });
        buttons(ui, "OK", false)
    }

    fn band_prefs(&self, ui: &mut Ui, s: &mut Settings) {
        let b = &mut s.band;
        ui.horizontal(|ui| {
            ui.label("Style :");
            for (name, back, bar, width) in STYLES {
                if ui.selectable_label((b.back, b.bar, b.width) == (back, bar, width), name).clicked() {
                    (b.back, b.bar, b.width) = (back, bar, width);
                }
            }
        });
        ui.horizontal(|ui| {
            let mut own = b.back.is_some();
            if ui.checkbox(&mut own, "Fond de couleur").on_hover_text("Sinon, le fond suit l'apparence claire ou sombre.").changed() {
                b.back = own.then_some([10, 14, 30]);
            }
            if let Some(c) = &mut b.back {
                ui.color_edit_button_srgb(c);
            }
            ui.add_space(16.0);
            let l = ui.label("Barre de lecture :");
            ui.color_edit_button_srgb(&mut b.bar).labelled_by(l.id);
            ui.add(egui::Slider::new(&mut b.width, 1.0..=10.0).step_by(1.0).suffix(" px")).on_hover_text("Épaisseur");
        });
        ui.horizontal(|ui| {
            let l = ui.label("Place de la barre, depuis la gauche :");
            ui.add(egui::Slider::new(&mut b.sync, 0.05..=0.75).step_by(0.05).custom_formatter(|v, _| format!("{:.0} %", v * 100.0))).labelled_by(l.id);
        });
        // Deux répliques d'exemple, dans l'allure choisie.
        let mut d = Document::new();
        for (t, (name, color, text)) in [("Zoé", [230, 90, 160], "Tu as entendu ?"), ("Malo", [60, 130, 230], "Rien du tout.")].into_iter().enumerate() {
            let role = d.add_role(name).ok();
            d.roles[t].color = color;
            let (from, to) = (t as i64 * 40, t as i64 * 40 + 45);
            d.lines.push(Line { role, text: text.into(), track: t as u8 * 2, signs: vec![
                Sign { frame: from, kind: SignKind::InOpen, anchor: Some(0) }, Sign { frame: to, kind: SignKind::OutOpen, anchor: Some(text.chars().count()) },
            ], ..Default::default() });
        }
        let v = rythmo::View {
            doc: &d, pos: 10.0, zoom: 4.0, track: u8::MAX, show_text: true, show_grid: false, dark: b.dark(self.dark()), style: b.safe(), caret: None,
            interactive: false, wave: None, focus: None, bold: false, still: true, misses: Default::default(),
        };
        rythmo::show(ui, egui::vec2(ui.available_width(), 112.0), &v);
        let text = if b.murky() { "Sur ce fond, certaines couleurs de rôles se liront mal : prenez-le plus sombre ou plus clair." }
            else if s.contrast || self.contrast() { "Le contraste renforcé est actif : il remplace la couleur de fond." }
            else { "Vaut pour la bande, l'écran comédien et la vidéo exportée." };
        crate::views::note(ui, text);
    }
}
