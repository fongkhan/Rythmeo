//! Analyse d'une prise par DDD, ligne par ligne. Une aide : rien n'est déplacé ni effacé d'après elle.

use super::Task;
use crate::app::App;
use crate::dialogs::{Answer, Dialog};
use eframe::egui::{self, Ui};
use rythmeo_ddd::api::{self, Analysis, MAX_TAKE};
use rythmeo_media::extract;
use rythmeo_media::takes::{Reader, State as TakeState, Take};
use rythmeo_media::voices::AFTER;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

/// Résultat gardé avec la prise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Note {
    Done(Analysis),
    Silent { aucune_parole: bool },
    /// Prise de plusieurs lignes, peut-être pas encore toutes analysées.
    Lines { lignes: Vec<Line> },
}

/// Une ligne de la prise ; sans analyse : aucune parole entendue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    debut: f64,
    fin: f64,
    analyse: Option<Analysis>,
}

impl Line {
    fn at(&self, p: (f64, f64)) -> bool {
        (self.debut - p.0).abs() < 0.001 && (self.fin - p.1).abs() < 0.001
    }
}

#[derive(Default)]
pub struct State {
    waiting: VecDeque<String>,
    running: Option<(String, (f64, f64), Task<Option<Analysis>>)>,
    errors: HashMap<String, String>,
}

impl State {
    pub fn busy(&self) -> bool {
        self.running.is_some() || !self.waiting.is_empty()
    }
}

/// Ce qui s'affiche à côté d'une prise.
pub enum Row {
    Hidden,
    Text(String),
    Running(String),
    Ask,
    /// Ce qui a manqué, et la page des tarifs si c'est l'offre.
    Retry(String, Option<String>),
}

impl Row {
    /// Vrai si l'analyse est demandée.
    pub fn show(&self, ui: &mut Ui) -> bool {
        match self {
            Row::Hidden => false,
            Row::Text(t) => {
                crate::views::note(ui, t).on_hover_text("Analyse de DDD, à titre d'aide");
                false
            }
            Row::Running(t) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    crate::views::note(ui, t);
                });
                false
            }
            Row::Ask => ui.small_button("Analyser").on_hover_text("Demander à DDD le décalage d'attaque et la durée de parole").clicked(),
            Row::Retry(e, prices) => {
                ui.colored_label(ui.visuals().warn_fg_color, e);
                if let Some(page) = prices.as_ref().filter(|_| ui.link("Voir les tarifs").clicked()) {
                    let _ = open::that(page);
                }
                ui.small_button("Réessayer").clicked()
            }
        }
    }
}

fn seconds(s: f64) -> String {
    super::decimal(s, 2) + " s"
}

fn summary(a: &Analysis, duration: f64) -> String {
    let d = a.decalage_attaque_s;
    let attack = match d.abs() {
        x if x < 0.005 => "attaque juste".to_string(),
        x if d > 0.0 => format!("en retard de {}", seconds(x)),
        x => format!("en avance de {}", seconds(x)),
    };
    format!("Score {:.0} · {attack} · parole {} pour {}", a.score, seconds(a.duree_parole_s), seconds(duration))
}

const SILENT: &str = "Aucune parole entendue";

fn describe(note: &Note, t: &Take) -> String {
    match note {
        Note::Done(a) => summary(a, t.to - t.from),
        Note::Silent { .. } => SILENT.into(),
        Note::Lines { lignes } => lignes.iter().enumerate().map(|(i, l)| {
            let text = l.analyse.map_or(SILENT.to_string(), |a| summary(&a, l.fin - l.debut));
            format!("Ligne {} : {text}", i + 1)
        }).collect::<Vec<_>>().join("\n"),
    }
}

/// Lignes de la prise, dans l'ordre.
fn lines_of(t: &Take) -> Vec<(f64, f64)> {
    let mut v = if t.parts.is_empty() { vec![(t.from, t.to)] } else { t.parts.clone() };
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

/// Lignes qui restent à analyser, sans celles que DDD refuserait.
fn missing(t: &Take, note: Option<&Note>) -> Vec<(f64, f64)> {
    if t.is_free() {
        return Vec::new();
    }
    let known = match note {
        Some(Note::Lines { lignes }) => in_place(t, lignes.clone()),
        _ => Vec::new(),
    };
    let done = |p: &(f64, f64)| match note {
        None => false,
        Some(Note::Lines { .. }) => known.iter().any(|l| l.at(*p)),
        Some(_) => true,
    };
    lines_of(t).into_iter().filter(|p| p.1 > p.0 && p.1 - p.0 <= MAX_TAKE && !done(p)).collect()
}

/// Résultats recalés sur les lignes de la prise, qui a pu suivre ses phrases depuis l'analyse.
/// shortcut: une seule ligne analysée, et une autre de même durée : on peut les confondre ; garder un numéro de ligne si cela arrive.
fn in_place(t: &Take, lignes: Vec<Line>) -> Vec<Line> {
    let lines = lines_of(t);
    let moved = |d: f64| lignes.iter().map(|l| Line { debut: l.debut + d, fin: l.fin + d, ..*l }).collect::<Vec<_>>();
    let first = lignes.first().map_or(0.0, |l| l.debut);
    std::iter::once(0.0).chain(lines.iter().map(|p| p.0 - first)).map(moved)
        .find(|v| v.iter().all(|l| lines.iter().any(|p| l.at(*p)))).unwrap_or(lignes)
}

/// Ajoute le résultat d'une ligne à ceux de la prise.
fn add(t: &Take, note: Option<Note>, part: (f64, f64), analyse: Option<Analysis>) -> Note {
    if lines_of(t).len() == 1 {
        return analyse.map_or(Note::Silent { aucune_parole: true }, Note::Done);
    }
    let mut lignes = match note {
        Some(Note::Lines { lignes }) => in_place(t, lignes),
        _ => Vec::new(),
    };
    lignes.push(Line { debut: part.0, fin: part.1, analyse });
    lignes.sort_by(|a, b| a.debut.total_cmp(&b.debut));
    Note::Lines { lignes }
}

/// Fin du son envoyé : un peu après la ligne, sans entrer dans la suivante du même rôle. `starts` : débuts des lignes du rôle.
fn sound_end(part: (f64, f64), starts: impl Iterator<Item = f64>) -> f64 {
    starts.filter(|s| *s > part.0 + 0.001).fold(part.1 + AFTER, f64::min).max(part.1)
}

/// Son envoyé : du début de la ligne à `end`, sans l'élan ni le décalage réglé.
fn sound(reader: &mut Reader, t: &Take, from: f64, end: f64) -> Vec<f32> {
    let at = ((from - t.start) * t.rate as f64).round() as i64;
    let want = ((end - from).min(MAX_TAKE) * t.rate as f64).round() as i64;
    let mut v = vec![0f32; want.min(t.frames as i64 - at).max(0) as usize];
    reader.read(&t.id, at, &mut v);
    v
}

/// Nom d'un comédien, sur une ligne.
fn tidy(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect()
}

/// Le même comédien, sans les capitales ni les espaces au bord.
fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

impl App {
    /// Vrai si ce comédien a donné son accord.
    pub fn agreed(&self, name: &str) -> bool {
        self.settings.ddd_voices.iter().any(|v| same(v, name))
    }

    /// Vrai si cette prise a le droit de partir : l'accord est celui de son comédien, quel que soit celui de la séance.
    fn may_send(&self, id: &str) -> bool {
        self.connected() && self.rec.actors.get(id).is_some_and(|a| self.agreed(a))
    }

    pub fn analysis_of(&self, id: &str) -> Row {
        let Some(t) = self.rec.takes.iter().find(|t| t.id == id) else { return Row::Hidden };
        // Une voix libre ne dit aucune phrase : rien à comparer.
        if t.is_free() {
            return Row::Hidden;
        }
        let note = self.rec.analyses.get(id);
        let text = note.map(|n| describe(n, t));
        let left = missing(t, note).len();
        if let Some(x) = text.clone().filter(|_| left == 0) {
            return Row::Text(x);
        }
        let with = |s: String| text.as_ref().map_or(s.clone(), |x| format!("{x}\n{s}"));
        let s = &self.ddd.takes;
        match &s.running {
            Some((r, _, t)) if r == id => return Row::Running(with(match t.progress.phase() {
                rythmeo_ddd::Phase::Waiting(_) => t.progress.label(),
                _ => "Analyse…".into(),
            })),
            _ if s.waiting.iter().any(|w| w == id) => return Row::Running(with("En attente".into())),
            _ => {}
        }
        match s.errors.get(id) {
            _ if !self.connected() => text.map_or(Row::Hidden, Row::Text),
            Some(e) => Row::Retry(with(e.clone()), self.prices_for(e)),
            None if text.is_some() => Row::Retry(with("Des lignes restent à analyser.".into()), None),
            None => Row::Ask,
        }
    }

    /// Demande l'analyse d'une prise. Sans l'accord de son comédien, rien ne part : la question lui est posée.
    pub fn ask_analysis(&mut self, id: &str) {
        let Some(t) = self.rec.takes.iter().find(|t| t.id == id && t.state == TakeState::Ready) else { return };
        if !self.connected() {
            return;
        }
        if missing(t, self.rec.analyses.get(id)).is_empty() {
            if !self.rec.analyses.contains_key(id) {
                self.ddd.takes.errors.insert(id.into(), "Trop longue pour l'analyse : 60 s au plus par ligne.".into());
            }
            return;
        }
        let who = self.rec.actors.get(id).cloned();
        if !self.may_send(id) {
            let known = who.is_some();
            // Le comédien de la séance n'est pas forcément celui d'une prise sans nom.
            let name = who.unwrap_or_default();
            return self.open_dialog_window(Dialog::DddConsent { take: Some(id.into()), name, known });
        }
        self.queue_analysis(id);
    }

    /// D'office : d'un comédien qui a déjà donné son accord. L'appelant ne la demande que pour une prise retenue.
    pub fn auto_analysis(&mut self, id: &str) {
        let waits = self.rec.takes.iter().any(|t| t.id == id && t.state == TakeState::Ready && !missing(t, self.rec.analyses.get(id)).is_empty());
        if self.settings.ddd_auto_analyse && waits && self.may_send(id) {
            self.queue_analysis(id);
        }
    }

    fn queue_analysis(&mut self, id: &str) {
        let s = &mut self.ddd.takes;
        s.errors.remove(id);
        if !s.waiting.iter().any(|w| w == id) && s.running.as_ref().is_none_or(|r| r.0 != id) {
            s.waiting.push_back(id.into());
        }
    }

    pub fn withdraw_consent(&mut self, name: &str) {
        self.settings.ddd_voices.retain(|v| !same(v, name));
        self.settings.save();
        // Ce qui partait s'arrête ; ce qui attendait sera écarté.
        if self.ddd.takes.running.as_ref().is_some_and(|r| !self.may_send(&r.0)) {
            self.ddd.takes.running = None;
        }
    }

    fn give_consent(&mut self, take: Option<String>, name: &str) {
        let name = tidy(name);
        if name.is_empty() {
            return;
        }
        if !self.agreed(&name) {
            self.settings.ddd_voices.push(name.clone());
            self.settings.save();
        }
        if let Some(id) = take {
            if !self.rec.actors.contains_key(&id) {
                self.with_store(|s| s.set_actor(&id, &name));
            }
            self.ask_analysis(&id);
        }
    }

    /// Fin de la séance d'enregistrement : le comédien suivant sera demandé.
    pub fn end_session(&mut self) {
        (self.rec.actor, self.rec.actor_asked, self.rec.start_after) = (None, false, false);
    }

    /// Demande qui enregistre, une fois par séance. Vrai si la question est posée.
    pub fn ask_actor(&mut self, record: bool) -> bool {
        let ask = self.connected() && !self.rec.actor_asked;
        if ask {
            self.open_dialog_window(Dialog::DddActor { name: String::new(), record });
        }
        ask
    }

    pub(super) fn takes_tick(&mut self, _: &egui::Context) {
        if let Some((id, part, r)) = self.ddd.takes.running.as_ref().and_then(|(id, part, t)| Some((id.clone(), *part, t.poll()?))) {
            self.ddd.takes.running = None;
            let take = self.rec.takes.iter().find(|t| t.id == id).cloned();
            match (r, take) {
                (Ok(a), Some(t)) => {
                    let n = add(&t, self.rec.analyses.get(&id).cloned(), part, a);
                    let json = serde_json::to_string(&n).unwrap_or_default();
                    self.with_store(|s| s.set_analysis(&id, &json));
                    if !missing(&t, Some(&n)).is_empty() {
                        self.ddd.takes.waiting.push_front(id);
                    }
                }
                (Ok(_), None) | (Err(rythmeo_ddd::Error::Cancelled), _) => {}
                (Err(e), _) => {
                    let t = self.ddd_error(&e);
                    self.ddd.takes.errors.insert(id, t);
                }
            }
        }
        // Une à la fois, et jamais sans accord, même donné puis retiré.
        if self.ddd.takes.running.is_some() {
            return;
        }
        let Some(id) = self.ddd.takes.waiting.pop_front() else { return };
        if !self.may_send(&id) {
            return;
        }
        let Some((src, t)) = self.rec.source().zip(self.rec.takes.iter().find(|t| t.id == id).cloned()) else { return };
        let Some(part) = missing(&t, self.rec.analyses.get(&id)).first().copied() else { return };
        let words = self.words_of(&t.role, part);
        let end = sound_end(part, self.lines_of_role(&t.role).map(|l| self.film_time(l.start() as f64)));
        let task = self.task(move |s, p| {
            let mut reader = Reader::open(&src.base, src.side.as_deref());
            let wav = extract::wav(&sound(&mut reader, &t, part.0, end), t.rate);
            match api::analyse(&s.link(), p, &wav, part.1 - part.0, &words) {
                Ok(a) => Ok(Some(a)),
                Err(e) if e.code() == "aucune_parole" => Ok(None),
                Err(e) => Err(e),
            }
        });
        self.ddd.takes.running = Some((id, part, task));
    }

    fn lines_of_role<'a>(&'a self, role: &'a str) -> impl Iterator<Item = &'a rythmeo_core::Line> {
        self.doc.lines.iter().filter(move |l| l.role.as_deref().unwrap_or_default() == role)
    }

    /// Texte du rôle dans le passage.
    fn words_of(&self, role: &str, (from, to): (f64, f64)) -> String {
        let film = |f: i64| self.film_time(f as f64);
        self.lines_of_role(role)
            .filter(|l| film(l.start()) < to && film(l.last_frame()) > from)
            .map(|l| l.clean_text()).collect::<Vec<_>>().join(" ")
    }

    /// Comédien de la séance et réglages de l'analyse, au bas du panneau des voix.
    pub fn analysis_options(&mut self, ui: &mut Ui) {
        if !self.connected() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let name = self.rec.actor.clone();
            ui.label(format!("Comédien : {}", name.as_deref().unwrap_or("pas indiqué")));
            if ui.small_button("Changer…").clicked() {
                self.rec.actor_asked = false;
                self.ask_actor(false);
            }
            match name {
                Some(n) if self.agreed(&n) => {
                    if ui.small_button("Retirer l'accord").on_hover_text("Ses prises ne partiront plus vers DDD pour y être analysées").clicked() {
                        self.withdraw_consent(&n);
                    }
                }
                Some(n) if ui.small_button("Donner l'accord…").clicked() => {
                    self.open_dialog_window(Dialog::DddConsent { take: None, name: n, known: true });
                }
                _ => {}
            }
        });
        let mut on = self.settings.ddd_auto_analyse;
        if ui.checkbox(&mut on, "Analyser les prises retenues avec DDD").on_hover_text("Seulement celles des comédiens qui ont donné leur accord").changed() {
            self.settings.ddd_auto_analyse = on;
            self.settings.save();
            let name = self.rec.actor.clone();
            match name {
                Some(n) if on && !self.agreed(&n) => self.open_dialog_window(Dialog::DddConsent { take: None, name: n, known: true }),
                _ => {}
            }
        }
    }

    pub fn ddd_consent(&mut self, ui: &mut Ui, take: &mut Option<String>, name: &mut String, known: bool) -> Answer {
        ui.set_max_width(440.0);
        if known {
            ui.label(format!("Question à {name} :"));
        } else {
            ui.horizontal(|ui| {
                ui.label("Voix de :");
                ui.add(egui::TextEdit::singleline(name).hint_text("nom du comédien"));
            });
        }
        ui.label("La prise part vers DDD pour être analysée, puis elle y est effacée.");
        crate::views::note(ui, "L'accord est celui de la personne dont la voix est enregistrée. Il est demandé une fois à chacune, et se retire à tout moment dans le panneau des voix ou dans Compte DDD.");
        ui.add_space(8.0);
        let mut answer = Answer::None;
        ui.horizontal(|ui| {
            if ui.add_enabled(!tidy(name).is_empty(), egui::Button::new("J'accepte")).clicked() {
                self.give_consent(take.take(), name);
                answer = Answer::Cancel;
            }
            if ui.button("Je refuse").clicked() {
                answer = Answer::Cancel;
            }
        });
        answer
    }

    pub fn ddd_actor(&mut self, ui: &mut Ui, name: &mut String, record: bool) -> Answer {
        ui.set_max_width(440.0);
        ui.label("Qui enregistre pendant cette séance ?");
        ui.add(egui::TextEdit::singleline(name).hint_text("nom du comédien"));
        let mut known: Vec<&String> = self.settings.ddd_voices.iter().chain(self.rec.actors.values()).collect();
        known.sort_by_key(|n| n.trim().to_lowercase());
        known.dedup_by(|a, b| same(a, b));
        if !known.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for n in known {
                    if ui.small_button(n).clicked() {
                        *name = n.clone();
                    }
                }
            });
        }
        crate::views::note(ui, "Ce nom reste sur cet ordinateur et avec les prises. Il sert à demander à chacun son accord avant d'analyser sa voix.");
        let tidy = tidy(name);
        let ask = self.settings.ddd_auto_analyse && !tidy.is_empty() && !self.agreed(&tidy);
        if ask {
            ui.add_space(6.0);
            ui.label(format!("Question à {tidy} : la prise part vers DDD pour être analysée, puis elle y est effacée. L'accord se retire à tout moment."));
        }
        ui.add_space(8.0);
        let mut go = None;
        ui.horizontal(|ui| {
            if ask {
                if ui.button("J'accepte").clicked() {
                    go = Some((Some(tidy.clone()), true));
                }
                if ui.button("Je refuse").clicked() {
                    go = Some((Some(tidy.clone()), false));
                }
            } else if ui.add_enabled(!tidy.is_empty(), egui::Button::new("Continuer")).clicked() {
                go = Some((Some(tidy.clone()), false));
            }
            if ui.button("Sans nom").on_hover_text("Ces prises ne seront pas analysées d'office").clicked() {
                go = Some((None, false));
            }
        });
        match go {
            Some((who, yes)) => {
                self.set_session(who, yes, record);
                Answer::Cancel
            }
            None => Answer::None,
        }
    }

    /// Réponse à « Qui enregistre ? ».
    fn set_session(&mut self, who: Option<String>, agrees: bool, record: bool) {
        if let Some(n) = who.as_deref().filter(|_| agrees) {
            self.give_consent(None, n);
        }
        (self.rec.actor, self.rec.actor_asked, self.rec.start_after) = (who, true, record);
    }

    #[cfg(test)]
    pub fn consent(&mut self, take: Option<String>, name: &str) {
        self.give_consent(take, name);
    }

    #[cfg(test)]
    pub fn session(&mut self, who: Option<&str>) {
        self.set_session(who.map(str::to_string), false, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sound_stops_before_the_next_line() {
        let end = |starts: &[f64]| sound_end((2.0, 3.0), starts.iter().copied());
        assert_eq!(end(&[]), 3.5);
        assert_eq!(end(&[0.0, 2.0, 2.0004, 3.2, 4.0]), 3.2, "ni la ligne elle-même, ni celles d'avant");
        assert_eq!(end(&[3.6]), 3.5);
        assert_eq!(end(&[2.5, 3.2]), 3.0, "jamais avant la fin de la ligne");
    }

    #[test]
    fn a_moved_take_keeps_its_results() {
        let a = Some(Analysis { decalage_attaque_s: 0.0, score: 80.0, duree_parole_s: 1.0 });
        let mut t = Take {
            id: String::new(), role: String::new(), role_name: String::new(), number: 1, start: 0.0, from: 1.0, to: 6.0, rate: 48000, frames: 0,
            status: rythmeo_media::takes::Status::Proposed, kept: true, nudge: 0, parts: vec![(1.0, 2.0), (4.0, 6.0)], issues: String::new(), lufs: None, peak: None,
            created: 0, touched: 0, state: TakeState::Ready,
        };
        let note = add(&t, None, (4.0, 6.0), a);
        // Toute la boucle avance de dix secondes.
        t.parts = vec![(11.0, 12.0), (14.0, 16.0)];
        assert_eq!(missing(&t, Some(&note)), [(11.0, 12.0)]);
        let note = add(&t, Some(note), (11.0, 12.0), a);
        assert!(missing(&t, Some(&note)).is_empty(), "{note:?}");
    }

    #[test]
    fn results_read_in_plain_words() {
        let a = |d| Analysis { decalage_attaque_s: d, score: 87.6, duree_parole_s: 2.31 };
        assert_eq!(summary(&a(0.12), 2.4), "Score 88 · en retard de 0,12 s · parole 2,31 s pour 2,40 s");
        assert!(summary(&a(-0.2), 1.0).contains("en avance de 0,20 s") && summary(&a(0.0), 1.0).contains("attaque juste"));
        let lines = Note::Lines { lignes: vec![Line { debut: 1.0, fin: 2.0, analyse: Some(a(0.5)) }, Line { debut: 3.0, fin: 4.0, analyse: None }] };
        for n in [Note::Done(a(0.5)), Note::Silent { aucune_parole: true }, lines] {
            assert_eq!(serde_json::from_str::<Note>(&serde_json::to_string(&n).unwrap()).unwrap(), n);
        }
        assert!(same("ZOÉ", " Zoé ") && !same("Alba D.", "Alba M.") && tidy("  Zoé \n Martin ") == "Zoé Martin");
    }
}
