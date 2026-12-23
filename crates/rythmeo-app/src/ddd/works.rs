//! « Traitements DDD » : séparation, transcription, sons de voix, et ce qu'on en fait.

use super::{media_error, step, Heard, Task};
use crate::app::App;
use crate::dialogs::{buttons, close_button, Answer, Dialog};
use eframe::egui::{self, Ui};
use rythmeo_ddd::works::{self, Found, Kind, Offers, Order, Pace, Passage, Pending};
use rythmeo_ddd::{Error, Progress};
use rythmeo_media::{extract, probe, source};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

/// Langues proposées : code, nom.
const LANGS: [(&str, &str); 10] = [
    ("", "devinée"), ("fr", "français"), ("en", "anglais"), ("ja", "japonais"), ("ko", "coréen"),
    ("de", "allemand"), ("es", "espagnol"), ("it", "italien"), ("pt", "portugais"), ("zh", "chinois"),
];

struct Job {
    kind: Kind,
    /// Média et piste ; `None` pour un travail retrouvé d'une autre fois.
    target: Option<(PathBuf, usize)>,
    cancel: Arc<AtomicBool>,
    task: Task<()>,
}

#[derive(Default)]
pub struct State {
    jobs: Vec<Job>,
    asking: Option<Task<Offers>>,
    offers: Option<Offers>,
    /// Travaux lancés une autre fois, à reprendre.
    resuming: Option<Task<Vec<Pending>>>,
    lang: &'static str,
    errors: Vec<String>,
    /// Perdu sur DDD sans que ce soit sa faute : il peut repartir.
    relaunch: Option<Kind>,
    /// Refusé parce que les places du compte sont prises : le traitement, et la liste des autres.
    crowded: Option<Crowded>,
    pub found: Found,
}

struct Crowded {
    kind: Kind,
    asking: Option<Task<Vec<works::Work>>>,
    works: Vec<works::Work>,
}

impl State {
    pub fn busy(&self) -> bool {
        !self.jobs.is_empty() || self.asking.is_some() || self.resuming.is_some() || self.crowded.as_ref().is_some_and(|c| c.asking.is_some())
    }
    pub fn progress(&self) -> Option<&Progress> {
        self.jobs.first().map(|j| &*j.task.progress)
    }
    /// Cesse de suivre les travaux ; ils continuent sur DDD.
    pub fn stop(&mut self) {
        self.jobs.clear();
        self.asking = None;
        self.resuming = None;
        self.offers = None;
        self.crowded = None;
    }
}

/// Attentes réelles, sauf pendant les essais.
fn pace() -> Pace {
    if cfg!(test) {
        let d = std::time::Duration::from_millis(5);
        Pace { pause: d, poll: d }
    } else {
        Pace::default()
    }
}

/// Prépare le son d'un travail : la voix déjà séparée, ou la piste du film.
fn extraction(media: PathBuf, track: usize, trim: f64, duration: f64, kind: Kind) -> impl Fn(Option<&Path>, &Path, &Progress) -> rythmeo_ddd::Result<()> {
    move |voice, out, p| {
        let shape = if kind == Kind::Separation { extract::Shape::Wide } else { extract::Shape::Speech };
        let (src, track, trim) = voice.map_or((media.as_path(), track, trim), |v| (v, 0, 0.0));
        extract::sound(src, track, trim, shape, out, &step(p, duration)).map_err(|e| media_error(e, p))
    }
}

impl App {
    pub fn open_ddd_works(&mut self) {
        self.refresh_stems();
        self.ddd.works.errors.clear();
        self.ddd.works.relaunch = None;
        self.ddd.works.asking = Some(self.task(|s, p| works::offers(&s.link(), p)));
        if self.ddd.works.jobs.is_empty() {
            self.ddd.works.resuming = Some(self.task(|s, _| {
                let who = s.session.account()?.ok_or(Error::Disconnected)?.id;
                Ok(works::pending(s, &who))
            }));
        }
        self.open_dialog_window(Dialog::DddWorks);
    }

    pub(super) fn start_work(&mut self, kind: Kind) {
        self.ddd.works.crowded = None;
        self.ddd.works.relaunch = None;
        let Some(media) = self.video.as_ref().filter(|v| v.info.has_audio).map(|v| v.source.clone()) else { return };
        let (track, lang) = (self.audio_track, self.ddd.works.lang);
        let cancel = Arc::new(AtomicBool::new(false));
        let (c, m) = (cancel.clone(), media.clone());
        let task = self.task(move |s, p| {
            let who = s.session.account()?.ok_or(Error::Disconnected)?.id;
            let info = probe::probe_video(&m).map_err(Error::Invalid)?;
            let trim = source::sound_trim(&info);
            let extract = extraction(m.clone(), track, trim, info.duration, kind);
            let lang = if kind == Kind::Transcription { lang } else { "" };
            works::run(s, &who, &Order { kind, media: &m, track, langue: lang, origine_s: trim, extract: &extract }, p, &c, pace())
        });
        self.ddd.works.jobs.push(Job { kind, target: Some((media, track)), cancel, task });
    }

    pub(super) fn works_tick(&mut self) {
        if let Some(r) = self.ddd.works.asking.as_ref().and_then(Task::poll) {
            self.ddd.works.asking = None;
            match r {
                Ok(o) => self.ddd.works.offers = Some(o),
                Err(e) => {
                    let t = self.ddd_error(&e);
                    self.ddd.works.errors.push(t);
                }
            }
        }
        if let Some(r) = self.ddd.works.resuming.as_ref().and_then(Task::poll) {
            self.ddd.works.resuming = None;
            for w in r.unwrap_or_default() {
                let cancel = Arc::new(AtomicBool::new(false));
                let (c, kind) = (cancel.clone(), w.kind);
                let task = self.task(move |s, p| works::follow(s, &w, p, &c, pace()));
                self.ddd.works.jobs.push(Job { kind, target: None, cancel, task });
            }
        }
        if let Some(r) = self.ddd.works.crowded.as_ref().and_then(|c| c.asking.as_ref()).and_then(Task::poll) {
            let list = r.map_err(|e| self.ddd_error(&e));
            if let Some(c) = &mut self.ddd.works.crowded {
                c.asking = None;
                match list {
                    Ok(v) => c.works = v,
                    Err(t) => self.ddd.works.errors.push(t),
                }
            }
        }
        let mut done = Vec::new();
        self.ddd.works.jobs.retain(|j| match j.task.poll() {
            Some(r) => {
                done.push((j.kind, j.target.is_some(), r));
                false
            }
            None => true,
        });
        for (kind, here, r) in done {
            match r {
                Ok(()) => {
                    self.refresh_stems();
                    self.say(format!("Traitement DDD terminé : {}.", kind.label().to_lowercase()));
                    self.ddd.works.asking = Some(self.task(|s, p| works::offers(&s.link(), p)));
                }
                Err(Error::Cancelled) => self.say("Traitement DDD annulé."),
                Err(e) if e.code() == "travail_en_cours" => {
                    self.say("Vos places de traitement sur DDD sont prises.");
                    self.ddd.works.crowded = Some(Crowded { kind, asking: Some(self.task(|s, p| works::list(&s.link(), p))), works: Vec::new() });
                }
                Err(e) => {
                    let t = self.ddd_error(&e);
                    self.say(t.clone());
                    self.ddd.works.errors.push(format!("{} : {t}", kind.label()));
                    // Le travail s'est perdu sur DDD : il repart avec une clé neuve, sur la vidéo d'ici.
                    if here && matches!(&e, Error::Rejected { code, .. } if code == "worker_perdu" || code == "entree_perdue") {
                        self.ddd.works.relaunch = Some(kind);
                    }
                }
            }
        }
    }

    pub fn ddd_works(&mut self, ui: &mut Ui, next: &mut Option<Dialog>) -> Answer {
        ui.set_width(520.0);
        if !self.connected() {
            return self.ask_connection(ui);
        }
        let Some((name, duration, sound, media)) = self.video.as_ref().map(|v| (super::file_label(&v.source), v.info.duration, v.info.has_audio, v.source.clone())) else {
            ui.label("Ouvrez d'abord une vidéo.");
            self.other_jobs(ui, None);
            return close_button(ui);
        };
        let track = self.audio_track;
        ui.strong(&name);
        if let Some(t) = self.video.as_ref().filter(|v| v.info.audio_tracks.len() > 1).and_then(|v| v.info.audio_tracks.get(track)) {
            ui.label(format!("{t} (menu Audio pour en changer)"));
        }
        crate::views::note(ui, "Seul le son part vers DDD, sans nom ni métadonnées. Il y est effacé à la fin du traitement ; les résultats, au bout de 72 h. Ici, ils restent dans le cache.");
        if !sound {
            ui.colored_label(ui.visuals().warn_fg_color, "Cette vidéo n'a pas de son.");
            return close_button(ui);
        }
        match self.ddd.works.offers.as_ref().and_then(|o| o.minutes) {
            Some((left, max)) => ui.label(format!("Minutes restantes : {left:.0} sur {max:.0}")),
            None if self.ddd.works.asking.is_some() => ui.spinner(),
            None => ui.label(""),
        };
        let shown: Vec<Kind> = Kind::ALL.into_iter().filter(|k| self.work_shown(*k, &media, track)).collect();
        if shown.is_empty() {
            crate::views::note(ui, "DDD ne propose aucun traitement pour l'instant.");
        }
        for kind in shown {
            ui.separator();
            ui.strong(kind.label());
            let target = Some((media.clone(), track));
            let job = self.ddd.works.jobs.iter().find(|j| j.kind == kind && j.target == target);
            if let Some(j) = job {
                j.task.bar(ui);
                if !j.cancel.load(Relaxed) && ui.button("Annuler").clicked() {
                    cancel(j);
                }
                continue;
            }
            self.results(ui, kind, next);
            if kind == Kind::Separation && self.ddd.works.found.stems.is_some() || kind == Kind::SonsDeVoix && self.ddd.works.found.sounds.is_some() {
                continue;
            }
            let offer = self.ddd.works.offers.as_ref().and_then(|o| o.kinds.iter().find(|x| x.kind == kind)).cloned();
            if self.ddd.works.offers.is_some() && !offer.as_ref().is_some_and(|o| o.available) {
                // Ses résultats restent utilisables.
                continue;
            }
            ui.horizontal(|ui| {
                if kind == Kind::Transcription {
                    ui.label("Langue :");
                    let lang = &mut self.ddd.works.lang;
                    let shown = LANGS.iter().find(|l| l.0 == *lang).map_or("", |l| l.1);
                    egui::ComboBox::from_id_salt("ddd_lang").selected_text(shown).show_ui(ui, |ui| {
                        for (code, name) in LANGS {
                            ui.selectable_value(lang, code, name);
                        }
                    });
                    if self.ddd.works.found.transcripts.iter().any(|t| t.0 == self.ddd.works.lang) {
                        return;
                    }
                }
                match &offer {
                    None => {
                        crate::views::note(ui, "…");
                    }
                    Some(o) if duration > o.max_s => {
                        crate::views::note(ui, format!("Film trop long : {} au plus.", works::minutes(o.max_s as u64)));
                    }
                    Some(o) => {
                        if ui.button("Lancer").clicked() {
                            self.start_work(kind);
                        }
                        let time = if o.cost > 0.0 { format!(", environ {} de calcul", works::minutes((o.cost * duration) as u64)) } else { String::new() };
                        let engine = if o.fallback { ", moteur simplifié" } else { "" };
                        crate::views::note(ui, format!("{} min du quota{time}{engine}", super::decimal(duration / 60.0 * o.weight, 1)));
                    }
                }
            });
        }
        self.other_jobs(ui, Some((&media, track)));
        self.crowd(ui);
        if let Some(e) = self.ddd.works.errors.last() {
            ui.separator();
            self.trouble(ui, e);
            if let Some(kind) = self.ddd.works.relaunch {
                if ui.button("Relancer").clicked() {
                    self.ddd.works.errors.clear();
                    self.start_work(kind);
                }
            }
        }
        close_button(ui)
    }

    /// Faux pour un type que DDD n'offre pas, sauf s'il a des résultats ici ou un travail en cours.
    fn work_shown(&self, kind: Kind, media: &Path, track: usize) -> bool {
        let w = &self.ddd.works;
        let Some(o) = &w.offers else { return true };
        let here = match kind {
            Kind::Separation => w.found.stems.is_some(),
            Kind::Transcription => !w.found.transcripts.is_empty(),
            Kind::SonsDeVoix => w.found.sounds.is_some(),
        };
        here || o.kinds.iter().any(|x| x.kind == kind && x.available)
            || w.jobs.iter().any(|j| j.kind == kind && j.target.as_ref().is_some_and(|(m, t)| m == media && *t == track))
    }

    /// Types montrés, pour les essais.
    #[cfg(test)]
    pub fn works_shown(&self) -> usize {
        Kind::ALL.into_iter().filter(|k| self.work_shown(*k, Path::new(""), 0)).count()
    }

    /// Toutes les places du compte sont prises : ses travaux, et un nouvel essai à la demande.
    fn crowd(&mut self, ui: &mut Ui) {
        let Some(c) = &self.ddd.works.crowded else { return };
        ui.separator();
        ui.colored_label(ui.visuals().warn_fg_color, format!("{} : vos places de traitement sur DDD sont prises.", c.kind.label()));
        if c.asking.is_some() {
            ui.spinner();
        }
        for w in c.works.iter().filter(|w| matches!(w.etat, works::Etat::EnFile | works::Etat::EnCours)) {
            let name = Kind::ALL.iter().find(|k| k.code() == w.kind).map_or(w.kind.as_str(), |k| k.label());
            let state = if w.etat == works::Etat::EnCours { "en cours" } else { "en file" };
            ui.label(format!("{name}, {state}, lancé le {}", w.made.replace('T', " à ").trim_end_matches('Z')));
        }
        let kind = c.kind;
        if ui.button("Réessayer").clicked() {
            self.start_work(kind);
        }
    }

    /// Travaux d'un autre film, ou lancés une autre fois.
    fn other_jobs(&self, ui: &mut Ui, here: Option<(&Path, usize)>) {
        for j in self.ddd.works.jobs.iter().filter(|j| j.target.as_ref().is_none_or(|(m, t)| here != Some((m, *t)))) {
            ui.separator();
            ui.label(format!("{} ({})", j.kind.label(), j.target.as_ref().map_or("lancé plus tôt".into(), |t| super::file_label(&t.0))));
            j.task.bar(ui);
            if !j.cancel.load(Relaxed) && ui.button("Annuler").clicked() {
                cancel(j);
            }
        }
    }

    fn results(&mut self, ui: &mut Ui, kind: Kind, next: &mut Option<Dialog>) {
        match kind {
            Kind::Separation => {
                if self.stems.is_none() {
                    return;
                }
                if self.ddd.works.found.fallback {
                    crate::views::note(ui, "Faite par le moteur simplifié, de moindre qualité.");
                }
                let mut pick = None;
                ui.horizontal(|ui| {
                    ui.label("Écouter :");
                    for h in Heard::ALL {
                        if ui.selectable_label(!self.vi && self.heard == h, h.label()).clicked() {
                            pick = Some(h);
                        }
                    }
                });
                if let Some(h) = pick {
                    self.hear(h);
                }
                let mut changed = false;
                if let Some(s) = self.stems.as_mut().filter(|_| self.heard == Heard::Both) {
                    ui.horizontal(|ui| {
                        for (g, n) in s.gains.iter_mut().zip(["voix", "fond"]) {
                            changed |= ui.add(egui::Slider::new(g, 0.0..=1.5).text(n)).drag_stopped();
                        }
                    });
                }
                if changed {
                    self.hear(Heard::Both);
                }
            }
            Kind::Transcription => {
                for (lang, file) in self.ddd.works.found.transcripts.clone() {
                    let name = LANGS.iter().find(|l| l.0 == lang).map_or(lang.as_str(), |l| l.1);
                    if ui.button(format!("Proposer des phrases (langue {name})…")).clicked() {
                        self.propose(&file, next);
                    }
                }
            }
            Kind::SonsDeVoix => {
                if let Some(file) = self.ddd.works.found.sounds.clone() {
                    if ui.button("Proposer des réactions…").clicked() {
                        self.propose(&file, next);
                    }
                }
            }
        }
    }

    fn propose(&mut self, file: &Path, next: &mut Option<Dialog>) {
        match works::passages(file, self.film_trim()) {
            Ok(v) if v.is_empty() => self.say("Aucun passage trouvé dans ce résultat."),
            Ok(v) => *next = Some(Dialog::Proposals(v.into_iter().map(|p| (true, p)).collect())),
            Err(e) => self.say(e.advice()),
        }
    }

    fn passage_frames(&self, p: &Passage) -> (i64, i64) {
        let frame = |s: f64| self.doc.header.timestamp + (s * self.fps()).round() as i64;
        (frame(p.from), frame(p.to))
    }

    pub fn proposals(&mut self, ui: &mut Ui, list: &mut [(bool, Passage)]) -> Answer {
        ui.set_width(520.0);
        ui.label("Rien n'est ajouté sans votre accord. Les phrases acceptées n'ont pas de rôle et vont sur une piste libre.");
        ui.horizontal(|ui| {
            for (name, on) in [("Toutes", true), ("Aucune", false)] {
                if ui.button(name).clicked() {
                    list.iter_mut().for_each(|l| l.0 = on);
                }
            }
            ui.label(format!("{} sur {}", list.iter().filter(|l| l.0).count(), list.len()));
        });
        egui::ScrollArea::vertical().max_height(380.0).min_scrolled_height(380.0).auto_shrink(false).show_rows(ui, 22.0, list.len(), |ui, rows| {
            for (on, p) in &mut list[rows] {
                ui.horizontal(|ui| {
                    ui.checkbox(on, "");
                    let (a, b) = self.passage_frames(p);
                    if ui.button(self.doc.rate.format(a)).on_hover_text("Aller à cet endroit").clicked() {
                        self.goto(a);
                    }
                    ui.monospace(super::decimal((b - a) as f64 / self.fps(), 1) + " s");
                    ui.add(egui::Label::new(&p.text).truncate());
                });
            }
        });
        buttons(ui, "Ajouter", true)
    }

    pub fn add_proposals(&mut self, list: Vec<(bool, Passage)>) {
        let v: Vec<_> = list.into_iter().filter(|l| l.0).map(|(_, p)| {
            let (a, b) = self.passage_frames(&p);
            (a, b, p.text, p.reaction)
        }).collect();
        if let Some((added, skipped)) = self.edit(|d| Ok(d.add_proposals(&v))) {
            self.say(match skipped {
                0 => format!("{added} phrases ajoutées."),
                n => format!("{added} phrases ajoutées, {n} déjà là ou sans piste libre."),
            });
        }
    }

    #[cfg(test)]
    pub fn work(&mut self, kind: Kind) {
        self.start_work(kind);
    }
    /// Le traitement qui peut être relancé, pour les essais.
    #[cfg(test)]
    pub fn work_relaunch(&self) -> Option<Kind> {
        self.ddd.works.relaunch
    }

    /// Relance comme le bouton, pour les essais.
    #[cfg(test)]
    pub fn relaunch_work(&mut self) {
        if let Some(kind) = self.ddd.works.relaunch {
            self.ddd.works.errors.clear();
            self.start_work(kind);
        }
    }

    #[cfg(test)]
    pub fn work_errors(&self) -> &[String] {
        &self.ddd.works.errors
    }
    #[cfg(test)]
    pub fn works_crowded(&self) -> Option<usize> {
        self.ddd.works.crowded.as_ref().filter(|c| c.asking.is_none()).map(|c| c.works.len())
    }
    #[cfg(test)]
    pub fn works_found(&self) -> Found {
        self.ddd.works.found.clone()
    }
    #[cfg(test)]
    pub fn proposals_of(&mut self, file: &Path) -> Option<Dialog> {
        let mut next = None;
        self.propose(file, &mut next);
        next
    }
}

fn cancel(j: &Job) {
    use rythmeo_ddd::Phase::*;
    j.cancel.store(true, Relaxed);
    // Pas encore lancé sur DDD : il suffit d'arrêter.
    if matches!(j.task.progress.phase(), Starting | Hashing | Extracting | Sending | Checking) {
        j.task.progress.stop.store(true, Relaxed);
    }
}
