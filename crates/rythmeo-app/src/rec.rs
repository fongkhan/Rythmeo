//! Enregistrement des voix : prises, micro, panneau (voir `docs/prises.md`).

use crate::app::App;
use crate::command::Cmd;
use crate::files::{self, ask, warn};
use crate::rythmo;
use eframe::egui::{self, Align2, Color32, FontId, Rect, RichText, Sense, Ui, Vec2};
use rythmeo_core::Document;
use rythmeo_media::dub::{self, Film};
use rythmeo_media::mic::{self, Mic, Recording};
use rythmeo_media::qc::{self, Quality};
use rythmeo_media::takes::{self, Finished, Found, Places, Reader, State, Status, Store, Take, FREE};
use rythmeo_media::voices::{Source, Voices, AFTER};
use rfd::FileDialog;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// Pause entre deux prises enchaînées.
const PAUSE: Duration = Duration::from_millis(1200);

/// Ce qu'on enregistre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum What {
    Line,
    Loop,
    /// Une voix libre : d'ici jusqu'à l'arrêt, avec ou sans phrases.
    Free,
}

/// Passage à enregistrer, en secondes de film. Une voix libre n'a pas de fin : `to` est infini.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub role: String,
    pub name: String,
    pub from: f64,
    pub to: f64,
    pub parts: Vec<(f64, f64)>,
    pub label: String,
}

pub enum Phase {
    Idle,
    /// Décompte : début, et dernier chiffre annoncé.
    Counting { since: Instant, shown: u64, target: Target },
    Rolling { target: Target, number: i64 },
    /// La bande défile, rien ne s'enregistre.
    Rehearsing { target: Target },
    /// Entre deux prises enchaînées.
    Pause { until: Instant, target: Target },
}

pub struct Rec {
    pub panel: bool,
    pub store: Option<Store>,
    opening: Option<Receiver<Result<Option<Store>, String>>>,
    /// Films de cet ordinateur qui ont peut-être les prises de ce document.
    pub found: Vec<Found>,
    pub takes: Vec<Take>,
    pub mic: Option<Mic>,
    mic_error: String,
    mics: Vec<String>,
    level: f32,
    pub what: What,
    /// Rôle enregistré par boucle, ou à qui est une voix libre.
    role: Option<String>,
    pub phase: Phase,
    recording: Option<Recording>,
    /// Prises dont l'écriture se termine.
    ending: Vec<Recording>,
    /// Analyses faites par DDD, par prise.
    pub analyses: HashMap<String, crate::ddd::Note>,
    /// Comédien de la séance, et vrai si la question a été posée.
    pub actor: Option<String>,
    pub actor_asked: bool,
    /// La prise attend la réponse à « Qui enregistre ? ».
    pub start_after: bool,
    /// Comédien de chaque prise, quand il est connu.
    pub actors: HashMap<String, String>,
    /// Texte des phrases au moment de chaque prise.
    pub said: HashMap<String, String>,
    /// Prises de cette séance pas encore écrites, et leur comédien.
    speaking: HashMap<String, String>,
    quality: Vec<Receiver<(String, Option<Quality>)>>,
    /// Prise écoutée seule, et fin de l'écoute.
    pub solo: Option<(String, f64)>,
    pub job: Option<dub::Job>,
    mirror_error: Option<String>,
    /// Phrases sans voix, recomptées chaque seconde.
    mute: Option<(Instant, usize)>,
}

impl Rec {
    pub fn new() -> Self {
        Rec {
            panel: false, store: None, opening: None, found: Vec::new(), takes: Vec::new(), mic: None, mic_error: String::new(), mics: Vec::new(), level: 0.0,
            what: What::Line, role: None, phase: Phase::Idle, recording: None, ending: Vec::new(), analyses: HashMap::new(),
            actor: None, actor_asked: false, start_after: false, actors: HashMap::new(), said: HashMap::new(), speaking: HashMap::new(), quality: Vec::new(), solo: None, job: None, mirror_error: None, mute: None,
        }
    }

    /// Décompte, prise ou enchaînement en cours.
    pub fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    #[cfg(test)]
    pub fn set_role(&mut self, role: Option<String>) {
        self.role = role;
    }

    #[cfg(test)]
    pub fn rolling(&self) -> bool {
        matches!(self.phase, Phase::Rolling { .. })
    }

    /// Vrai si l'affichage doit être rafraîchi sans action de l'utilisateur.
    pub fn alive(&self) -> bool {
        self.panel && self.mic.is_some() || self.busy() || self.opening.is_some() || !self.ending.is_empty() || !self.quality.is_empty() || self.job.is_some()
    }

    #[cfg(test)]
    pub fn ready(&self) -> bool {
        self.opening.is_none() && self.ending.is_empty() && self.quality.is_empty()
    }

    pub fn refresh(&mut self) {
        self.takes = self.store.as_ref().map(Store::takes).unwrap_or_default();
        self.analyses = self.store.as_ref().map(Store::analyses).unwrap_or_default().into_iter()
            .filter_map(|(id, s)| Some((id, serde_json::from_str(&s).ok()?))).collect();
        self.actors = self.store.as_ref().map(Store::actors).unwrap_or_default();
        self.said = self.store.as_ref().map(Store::said).unwrap_or_default();
    }

    pub fn source(&self) -> Option<Source> {
        self.store.as_ref().map(|s| Source { base: s.base().to_path_buf(), side: s.side().map(Path::to_path_buf) })
    }

    pub fn kept(&self) -> Vec<Take> {
        self.takes.iter().filter(|t| t.kept && t.state == State::Ready).cloned().collect()
    }
}

/// Nom du film tel qu'on le reconnaît d'un document à l'autre.
fn video_key(doc: &Document) -> String {
    doc.header.video.rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase()
}

fn places() -> Places {
    Places::new(&crate::settings::data_dir())
}

impl App {
    /// Instant du film, en secondes depuis sa première image.
    pub fn film_time(&self, pos: f64) -> f64 {
        (pos - self.doc.header.timestamp as f64) / self.fps()
    }

    fn film_pos(&self, t: f64) -> f64 {
        (self.doc.header.timestamp as f64 + t * self.fps()).max(0.0)
    }

    // ---- Base des prises ---------------------------------------------------

    /// Ouvre en arrière-plan les prises du document.
    pub fn open_takes(&mut self, film: Option<String>) {
        self.rec.store = None;
        self.rec.found.clear();
        self.rec.refresh();
        let (path, video) = (self.path.clone(), video_key(&self.doc));
        if path.is_none() && film.is_none() && video.is_empty() {
            return;
        }
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(Store::open(&places(), path.as_deref(), &video, film.as_deref(), false));
        });
        self.rec.opening = Some(rx);
    }

    /// Ferme les prises du document précédent.
    pub fn close_takes(&mut self) {
        self.finish_take();
        for r in std::mem::take(&mut self.rec.ending) {
            let f = r.wait();
            self.take_written(f, &r, false);
        }
        self.rec.opening = None;
        self.ddd.forget_takes();
        self.end_session();
        self.rec.quality.clear();
        self.rec.store = None;
        self.rec.found.clear();
        self.rec.solo = None;
        self.rec.mirror_error = None;
        self.rec.refresh();
    }

    fn adopt_store(&mut self, r: Result<Option<Store>, String>) {
        match r {
            Err(e) => warn(&format!("Les prises de ce film ne peuvent pas être ouvertes. {e}")),
            Ok(None) => {
                self.rec.found = places().search(self.path.as_deref(), &video_key(&self.doc));
                if !self.rec.found.is_empty() {
                    self.say("Des prises de ce film existent sur cet ordinateur : voir Voix > Enregistrement.");
                }
            }
            Ok(Some(mut s)) => {
                for n in std::mem::take(&mut s.notes) {
                    if cfg!(test) {
                        self.say(n);
                    } else {
                        warn(&n);
                    }
                }
                self.rec.store = Some(s);
                self.rec.refresh();
                // Prises retrouvées après un plantage : pas encore contrôlées.
                let new: Vec<String> = self.rec.takes.iter().filter(|t| t.state == State::Ready && t.lufs.is_none() && t.issues.is_empty()).map(|t| t.id.clone()).collect();
                for id in new.into_iter().take(20) {
                    self.check_quality(&id);
                }
            }
        }
    }

    /// Prises du document, créées au besoin.
    fn ensure_store(&mut self) -> bool {
        if let Some(rx) = self.rec.opening.take() {
            if let Ok(r) = rx.recv() {
                self.adopt_store(r);
            }
        }
        if self.rec.store.is_none() {
            match Store::open(&places(), self.path.as_deref(), &video_key(&self.doc), None, true) {
                Ok(s) => self.adopt_store(Ok(s)),
                // La prise ira en secours.
                Err(e) => self.say(format!("Base des prises indisponible : {e}")),
            }
        }
        self.rec.store.is_some()
    }

    /// Le document vient d'être enregistré, peut-être sous un autre nom.
    pub fn takes_saved(&mut self) {
        let Some(path) = self.path.clone() else { return };
        let video = video_key(&self.doc);
        match self.rec.store.take() {
            Some(s) => match s.saved_as(&path, &video) {
                Ok(s) => self.rec.store = Some(s),
                Err((s, e)) => {
                    self.rec.store = Some(*s);
                    warn(&format!("Le document est enregistré, mais ses prises n'ont pas pu suivre : {e}"));
                }
            },
            None if self.rec.opening.is_none() => self.open_takes(None),
            None => {}
        }
        // Après la copie d'un « Enregistrer sous » : les prises de l'ancien document restent où il les attend.
        self.with_store(Store::settle);
        self.rec.refresh();
    }

    /// Les prises suivent les phrases déplacées depuis `before`, si toutes les leurs ont bougé d'autant.
    pub fn follow_lines(&mut self, before: &Document) {
        let same_time = before.rate == self.doc.rate && before.header.timestamp == self.doc.header.timestamp;
        if self.rec.takes.is_empty() || !same_time {
            return;
        }
        let moves = before.moved_lines(&self.doc);
        if moves.iter().all(|d| *d == 0) {
            return;
        }
        let film = |f: i64| self.film_time(f as f64);
        let (mut ids, mut stay) = (HashMap::<i64, Vec<String>>::new(), false);
        for t in self.rec.takes.iter().filter(|t| t.state != State::Recording) {
            let mut own = before.lines.iter().zip(&moves)
                .filter(|(l, _)| !l.is_open() && l.role.as_deref().unwrap_or_default() == t.role && t.covers(film(l.start()), film(l.last_frame()))).map(|(_, d)| *d);
            let Some(d) = own.next() else { continue };
            let rest: Vec<i64> = own.collect();
            if rest.iter().all(|x| *x == d) {
                ids.entry(d).or_default().push(t.id.clone());
            } else {
                stay = true;
            }
        }
        ids.remove(&0);
        let fps = self.fps();
        if !ids.is_empty() {
            self.with_store(|s| {
                ids.iter().for_each(|(d, ids)| s.shift(ids, *d as f64 / fps));
                Ok(())
            });
        }
        if stay {
            self.say("Une prise de boucle reste à sa place : ses phrases n'ont pas toutes bougé ensemble.");
        }
    }

    pub fn with_store(&mut self, f: impl FnOnce(&mut Store) -> Result<(), String>) {
        if let Some(s) = &mut self.rec.store {
            if let Err(e) = f(s) {
                self.say(format!("La modification n'a pas pu être enregistrée : {e}"));
            }
            self.rec.refresh();
        }
    }

    // ---- Prise -------------------------------------------------------------

    /// Phrase ou boucle à enregistrer, à la position actuelle.
    pub fn target(&self) -> Result<Target, String> {
        let frame = self.transport.frame();
        let film = |f: i64| self.film_time(f as f64);
        let parts = |role: &str, from: i64, to: i64| -> Vec<(f64, f64)> {
            self.doc.lines.iter().filter(|l| l.role.as_deref().unwrap_or_default() == role && !l.is_open() && l.start() < to && l.last_frame() > from)
                .map(|l| (film(l.start()), film(l.last_frame()))).collect()
        };
        let name = |role: &str| self.doc.role(role).map_or("Sans rôle".to_string(), |r| r.name.clone());
        if self.rec.what == What::Free {
            let role = self.rec.role.as_ref().and_then(|r| self.doc.role(r));
            return Ok(Target {
                role: role.map_or(FREE.into(), |r| format!("{FREE}:{}", r.id)), name: role.map_or("Voix libre".into(), |r| format!("{} (libre)", r.name)),
                from: film(frame), to: f64::INFINITY, parts: Vec::new(), label: format!("à partir de {}", self.doc.rate.format(frame)),
            });
        }
        let current = self.current_line().or_else(|| {
            let after = self.doc.lines.iter().position(|l| l.track == self.track && l.start() >= frame);
            after.filter(|i| self.doc.lines[*i].start() - frame < 2 * self.doc.rate.fps as i64)
        });
        if self.rec.what == What::Loop {
            let i = self.doc.loops.iter().rposition(|l| l.frame <= frame).ok_or("Placez-vous dans une boucle.")?;
            let l = &self.doc.loops[i];
            let last = self.doc.lines.iter().filter(|x| x.start() >= l.frame).map(|x| x.last_frame()).max();
            let end = self.doc.loop_end(i).or(last).filter(|e| *e > l.frame).ok_or("Cette boucle est vide.")?;
            let has = |r: &str| !parts(r, l.frame, end).is_empty();
            let here = current.and_then(|c| self.doc.lines[c].role.clone());
            let role = self.rec.role.clone().filter(|r| has(r)).or(here.filter(|r| has(r)))
                .or_else(|| self.doc.roles.iter().find(|r| has(&r.id)).map(|r| r.id.clone()))
                .or_else(|| has("").then(String::new)).ok_or("Aucune phrase dans cette boucle.")?;
            return Ok(Target { name: name(&role), from: film(l.frame), to: film(end), parts: parts(&role, l.frame, end), label: format!("Boucle {}", l.number), role });
        }
        let i = current.ok_or("Placez-vous sur une phrase.")?;
        let l = &self.doc.lines[i];
        if l.is_open() {
            return Err("Cette phrase n'est pas terminée.".into());
        }
        let role = l.role.clone().unwrap_or_default();
        let text: String = l.clean_text().chars().take(40).collect();
        let (from, to) = (film(l.start()), film(l.last_frame()));
        Ok(Target { name: name(&role), role, from, to, parts: vec![(from, to)], label: text })
    }

    /// Lance ou arrête une prise.
    pub fn toggle_record(&mut self) {
        if self.rec.busy() {
            return self.stop_record();
        }
        self.leave_edit();
        self.rec.panel = true;
        if self.ask_actor(true) {
            return;
        }
        if !self.open_mic() {
            return self.say(self.rec.mic_error.clone());
        }
        match self.target() {
            Err(e) => self.say(e),
            Ok(t) => self.begin(t),
        }
    }

    /// Fait défiler la phrase ou la boucle visée comme pour une prise, sans micro.
    pub fn rehearse(&mut self) {
        if self.rec.busy() {
            return self.stop_record();
        }
        self.leave_edit();
        match self.target() {
            Err(e) => self.say(e),
            Ok(t) if t.to.is_infinite() => self.say("Une voix libre n'a pas de passage à répéter : lancez simplement la lecture."),
            Ok(target) => {
                self.stop();
                self.rec.solo = None;
                self.transport.seek(self.film_pos(target.from - self.settings.rec_preroll as f64));
                self.rec.phase = Phase::Rehearsing { target };
                self.play(1.0);
            }
        }
    }

    /// Fait entendre la prise retenue du passage visé, sinon la dernière.
    pub fn relisten(&mut self) {
        if self.rec.busy() {
            return;
        }
        let Ok(t) = self.target() else { return self.say("Placez-vous sur une phrase enregistrée.") };
        let free = t.to.is_infinite();
        let own = self.rec.takes.iter().filter(|x| x.state == State::Ready && if free { x.is_free() } else { x.role == t.role && x.overlaps(t.from, t.to) });
        // De toutes les voix libres, la dernière : elles ne sont pas des essais d'un même passage.
        match own.max_by_key(|x| (x.kept && !free, x.created, x.number)).map(|x| x.id.clone()) {
            Some(id) => self.play_take(&id),
            None => self.say("Aucune prise à réécouter ici."),
        }
    }

    /// Texte que dit aujourd'hui le rôle d'une prise, sur son passage.
    fn text_of_take(&self, t: &Take) -> String {
        let lines = self.doc.lines.iter().filter(|l| l.role.as_deref().unwrap_or_default() == t.role && !l.is_open()
            && t.overlaps(self.film_time(l.start() as f64), self.film_time(l.last_frame() as f64)));
        lines.map(|l| l.clean_text().split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n")
    }

    /// Vrai si le texte a changé depuis la prise. Une prise d'avant la 0.14 ne le dit pas : elle reste bonne.
    pub fn outdated(&self, t: &Take) -> bool {
        self.rec.said.get(&t.id).is_some_and(|s| *s != self.text_of_take(t))
    }

    /// La prise convient au texte d'aujourd'hui, même changé.
    pub fn confirm_text(&mut self, id: &str) {
        let Some(text) = self.rec.takes.iter().find(|t| t.id == id).map(|t| self.text_of_take(t)) else { return };
        self.with_store(|s| s.set_said(id, &text));
    }

    fn begin(&mut self, target: Target) {
        self.stop();
        // Avant le décompte : ses bips s'entendent aussi.
        self.check_sound();
        self.rec.solo = None;
        self.transport.seek(self.film_pos(target.from - self.settings.rec_preroll as f64));
        if self.settings.rec_countdown {
            self.beep(false);
            self.rec.phase = Phase::Counting { since: Instant::now(), shown: 3, target };
        } else {
            self.roll(target);
        }
    }

    fn beep(&self, go: bool) {
        if let Some(a) = self.audio.as_ref().filter(|_| self.settings.rec_beep) {
            a.beep(if go { 880.0 } else { 440.0 });
        }
    }

    fn roll(&mut self, target: Target) {
        // Un clic pendant le décompte a pu déplacer la lecture.
        self.transport.seek(self.film_pos(target.from - self.settings.rec_preroll as f64));
        if self.ensure_store() {
            let (path, video) = (self.path.clone(), video_key(&self.doc));
            let _ = self.rec.store.as_ref().map(|s| s.describe(path.as_deref(), &video));
        }
        let Some(mic) = &self.rec.mic else { return };
        let number = self.rec.store.as_ref().map_or(1, |s| s.next_number(&target.role, target.from, target.to));
        let take = Take {
            id: takes::new_id(), role: target.role.clone(), role_name: target.name.clone(), number, start: self.film_time(self.transport.pos), from: target.from,
            to: if target.to.is_infinite() { target.from } else { target.to },
            rate: mic.rate, frames: 0, status: Status::Proposed, kept: false, nudge: 0, parts: target.parts.clone(), issues: String::new(), lufs: None, peak: None,
            created: takes::now(), touched: takes::now(), state: State::Recording,
        };
        if let Some(a) = &self.rec.actor {
            self.rec.speaking.insert(take.id.clone(), a.clone());
        }
        let base = self.rec.store.as_ref().map(|s| s.base().to_path_buf());
        let film = self.rec.store.as_ref().map(|s| s.film.clone()).unwrap_or_default();
        let doc = self.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
        // Le micro d'abord : l'élan est enregistré aussi.
        self.rec.recording = Some(mic.record(base, &places(), &film, &doc, take));
        self.rec.phase = Phase::Rolling { target, number };
        self.play(1.0);
    }

    /// Termine la prise en cours. Le document, lui, n'est pas modifié.
    fn finish_take(&mut self) {
        if let Some(mut r) = self.rec.recording.take() {
            r.stop(self.settings.mic_latency_ms as f64 / 1000.0);
            self.rec.ending.push(r);
        }
        self.rec.phase = Phase::Idle;
    }

    /// Échap, ou bouton : arrête tout, en gardant ce qui est déjà enregistré.
    pub fn stop_record(&mut self) {
        let from = match &self.rec.phase {
            Phase::Rolling { target, .. } | Phase::Rehearsing { target } => Some(target.from),
            _ => None,
        };
        self.finish_take();
        self.stop();
        match from {
            Some(t) => self.transport.seek(self.film_pos(t).round()),
            None => self.say("Enregistrement annulé."),
        }
    }

    pub fn rec_tick(&mut self) {
        if let Some(r) = self.rec.opening.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.rec.opening = None;
            self.adopt_store(r);
        }
        if self.rec.start_after && self.dialog.is_none() {
            self.rec.start_after = false;
            self.toggle_record();
        }
        if let Some((_, end)) = &self.rec.solo {
            if !self.transport.playing() {
                self.rec.solo = None;
            } else if self.film_time(self.transport.pos) >= *end {
                self.stop();
                self.rec.solo = None;
            }
        }
        if self.rec.mic.as_ref().is_some_and(Mic::failed) {
            self.rec.mic = None;
            self.rec.mic_error = "Le micro a été débranché.".into();
            if self.rec.busy() {
                self.stop_record();
                self.say("Le micro a été débranché : la prise s'arrête là.");
            }
        }
        match std::mem::replace(&mut self.rec.phase, Phase::Idle) {
            Phase::Idle => {}
            Phase::Counting { since, shown, target } => {
                let left = 3u64.saturating_sub(since.elapsed().as_secs());
                if self.dialog.is_some() || self.transport.playing() {
                    self.say("Enregistrement annulé.");
                } else if left == 0 {
                    self.beep(true);
                    self.roll(target);
                } else {
                    if left != shown {
                        self.beep(false);
                    }
                    self.rec.phase = Phase::Counting { since, shown: left, target };
                }
            }
            Phase::Rolling { target, number } => {
                let audio = self.audio.as_ref().and_then(|a| a.elapsed());
                let now = Instant::now();
                if let Some(pos) = self.transport.media_pos(self.fps(), audio) {
                    let t = self.film_time(pos);
                    if let Some(r) = &mut self.rec.recording {
                        r.observe(now, t);
                    }
                }
                let over = self.film_time(self.transport.pos) >= target.to + AFTER;
                // Arrêtée d'ailleurs : clic dans le script, fin du film…
                if over || !self.transport.playing() {
                    self.finish_take();
                    if over {
                        self.stop();
                        // Retour sur la phrase : ses prises restent sous les yeux.
                        self.transport.seek(self.film_pos(target.from).round());
                        if self.settings.rec_repeat {
                            self.rec.phase = Phase::Pause { until: now + PAUSE, target };
                        }
                    }
                } else {
                    self.rec.phase = Phase::Rolling { target, number };
                }
            }
            Phase::Rehearsing { target } => {
                if self.film_time(self.transport.pos) >= target.to + AFTER {
                    self.stop();
                    self.transport.seek(self.film_pos(target.from).round());
                } else if self.transport.playing() {
                    self.rec.phase = Phase::Rehearsing { target };
                }
            }
            Phase::Pause { until, target } => {
                if self.dialog.is_some() || self.transport.playing() {
                } else if Instant::now() >= until {
                    self.begin(target);
                } else {
                    self.rec.phase = Phase::Pause { until, target };
                }
            }
        }
        for r in std::mem::take(&mut self.rec.ending) {
            match r.poll() {
                Some(f) => self.take_written(f, &r, true),
                None => self.rec.ending.push(r),
            }
        }
        let mut measured = Vec::new();
        self.rec.quality.retain(|rx| match rx.try_recv() {
            Ok(q) => {
                measured.push(q);
                false
            }
            Err(e) => e == std::sync::mpsc::TryRecvError::Empty,
        });
        for (id, q) in measured {
            if let Some(q) = q {
                self.with_store(|s| s.set_quality(&id, &q.issues.join(","), q.lufs, q.peak));
            }
        }
        if let Some(r) = self.rec.job.as_ref().and_then(|j| j.done.try_recv().ok()) {
            self.rec.job = None;
            match r {
                Ok(p) => {
                    self.exported(p);
                }
                Err(e) => self.say(e),
            }
        }
        let error = self.rec.store.as_ref().and_then(Store::mirror_error);
        if error != self.rec.mirror_error {
            if error.is_some() {
                self.say("Les prises sont en sûreté sur cet ordinateur, mais le fichier .prises du projet n'a pas pu être mis à jour.");
            }
            self.rec.mirror_error = error;
        }
    }

    fn take_written(&mut self, f: Finished, r: &Recording, check: bool) {
        match f {
            Finished::Stored(id) => {
                self.rec.refresh();
                let Some(t) = self.rec.takes.iter().find(|t| t.id == id).cloned() else { return };
                let alone = !self.rec.takes.iter().any(|o| o.kept && o.role == t.role && o.overlaps(t.from, t.to));
                self.with_store(|s| s.keep(&id, alone));
                self.confirm_text(&id);
                // Un document sans nom perdrait ses voix : on proposera de l'enregistrer.
                self.dirty |= self.path.is_none();
                if let Some(name) = self.rec.speaking.remove(&id) {
                    self.with_store(|s| s.set_actor(&id, &name));
                }
                let gaps = r.gaps.load(Relaxed);
                self.say(match gaps {
                    0 => format!("Prise {} enregistrée.", t.number),
                    n => format!("Prise {} enregistrée, mais le son du micro a manqué {n} fois.", t.number),
                });
                if check {
                    self.check_quality(&id);
                    if alone {
                        self.auto_analysis(&id);
                    }
                }
            }
            Finished::Rescued(p) => {
                let m = format!("La base des prises a refusé l'écriture. La prise est gardée dans « {} », et reviendra à la prochaine ouverture du document.", p.display());
                if cfg!(test) { self.say(m) } else { warn(&m) }
            }
            Finished::Empty => self.say("Le micro n'a envoyé aucun son : rien n'a été enregistré."),
            Finished::Lost => {
                let m = "La prise n'a pu être écrite nulle part. Vérifiez la place libre sur le disque.";
                if cfg!(test) { self.say(m) } else { warn(m) }
            }
        }
    }

    /// Mesure le son des phrases de la prise, en arrière-plan.
    fn check_quality(&mut self, id: &str) {
        let Some((src, t)) = self.rec.source().zip(self.rec.takes.iter().find(|t| t.id == id).cloned()) else { return };
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut reader = Reader::open(&src.base, src.side.as_deref());
            let mut sound = Vec::new();
            let parts = if t.parts.is_empty() { vec![(t.from, t.to)] } else { t.parts.clone() };
            for (a, b) in parts {
                let at = ((a - t.start) * t.rate as f64) as i64;
                let n = ((b - a).max(0.0) * t.rate as f64) as usize;
                let mut buf = vec![0f32; n.min(t.frames as usize)];
                reader.read(&t.id, at, &mut buf);
                sound.extend(buf);
            }
            let _ = tx.send((t.id.clone(), qc::analyse(&sound, t.rate)));
        });
        self.rec.quality.push(rx);
    }

    // ---- Écoute ------------------------------------------------------------

    /// Son du film à faire entendre, et voix par-dessus.
    pub fn sound_plan(&self, rate: f64) -> (Option<(PathBuf, usize, f64)>, Option<Voices>) {
        let voices = |list: Vec<Take>| {
            let v = self.rec.source().filter(|_| rate == 1.0 && !list.is_empty())?.voices(&list, self.settings.rec_level);
            (!v.is_empty()).then_some(v)
        };
        let listen = if matches!(self.rec.phase, Phase::Rehearsing { .. }) { self.settings.rehearse_listen } else { self.settings.rec_listen };
        let film = match listen {
            2 => None,
            1 => self.film_sound(true).or_else(|| self.film_sound(false)),
            _ => self.film_sound(false),
        };
        match (&self.rec.phase, &self.rec.solo) {
            (Phase::Rolling { target, .. } | Phase::Rehearsing { target }, _) => {
                let others = if self.settings.rec_others { self.rec.kept().into_iter().filter(|t| t.role != target.role).collect() } else { Vec::new() };
                (film, voices(others))
            }
            (_, Some((id, _))) => (film, voices(self.rec.takes.iter().filter(|t| t.id == *id).cloned().collect())),
            _ => (self.audio_source(), if self.settings.hear_takes { voices(self.rec.kept()) } else { None }),
        }
    }

    /// Fait entendre une prise à sa place dans le film.
    pub fn play_take(&mut self, id: &str) {
        let Some(t) = self.rec.takes.iter().find(|t| t.id == id).cloned() else { return };
        self.leave_edit();
        self.stop();
        self.transport.seek(self.film_pos(t.from - 1.0));
        self.rec.solo = Some((t.id, t.to + AFTER));
        self.play(1.0);
    }

    // ---- Micro -------------------------------------------------------------

    fn open_mic(&mut self) -> bool {
        if self.rec.mic.is_none() {
            if cfg!(test) {
                self.rec.mic_error = "Pas de micro pendant les essais.".into();
                return false;
            }
            match Mic::open(self.settings.mic_name.as_deref(), self.settings.mic_channel) {
                Ok(m) => {
                    if self.settings.mic_name.as_ref().is_some_and(|n| *n != m.name) {
                        self.say(format!("Le micro choisi est absent : « {} » le remplace.", m.name));
                    }
                    self.rec.mic = Some(m);
                    self.rec.mic_error.clear();
                }
                Err(e) => self.rec.mic_error = e,
            }
        }
        self.rec.mic.is_some()
    }

    pub fn toggle_voice_panel(&mut self) {
        self.rec.panel = !self.rec.panel;
        if self.rec.panel {
            if !cfg!(test) {
                self.rec.mics = mic::list();
            }
            self.open_mic();
        } else {
            if self.rec.busy() {
                self.stop_record();
            }
            // Panneau fermé, micro fermé, séance finie.
            self.rec.mic = None;
            self.end_session();
        }
    }

    // ---- Exports -----------------------------------------------------------

    pub fn film(&self) -> Film {
        let last = self.doc.lines.iter().map(|l| l.last_frame()).max().map_or(0.0, |f| self.film_time(f as f64) + 1.0);
        let video = self.video.as_ref().map(|v| v.frames().filter(|n| *n > 0).map_or(v.info.duration, |n| n as f64 / v.info.fps()));
        Film { timestamp: self.doc.header.timestamp as f64 / self.fps(), duration: video.unwrap_or(last).max(0.0), date: files::today() }
    }

    fn export_source(&mut self) -> Option<(Source, Vec<Take>)> {
        self.stop();
        let kept = self.rec.kept();
        match self.rec.source() {
            Some(s) if !kept.is_empty() => Some((s, kept)),
            _ => {
                self.say("Aucune prise retenue à exporter.");
                None
            }
        }
    }

    /// Prises retenues, groupées par rôle.
    pub fn voices_by_role(&self, takes: Vec<Take>) -> Vec<(String, Vec<Take>)> {
        let mut v: Vec<(String, String, Vec<Take>)> = Vec::new();
        for t in takes {
            match v.iter_mut().find(|r| r.0 == t.role) {
                Some(r) => r.2.push(t),
                None => {
                    let name = self.doc.role(&t.role).map_or(t.role_name.clone(), |r| r.name.clone());
                    v.push((t.role.clone(), name, vec![t]));
                }
            }
        }
        v.into_iter().map(|(_, n, t)| (n, t)).collect()
    }

    pub fn export_voices(&mut self) {
        let Some((src, kept)) = self.export_source() else { return };
        let d = crate::files::starting(FileDialog::new().set_title("Dossier des voix"), self.settings.export_dir.clone().or(self.project_dir()));
        let Some(dir) = d.pick_folder() else { return };
        self.settings.export_dir = Some(dir.clone());
        self.settings.save();
        let roles = self.voices_by_role(kept);
        self.rec.job = Some(dub::wavs(dir, dub::file_name(&self.stem()), roles, src, self.settings.rec_level, self.film()));
    }

    pub fn import_takes(&mut self) {
        let Some(p) = files::starting(FileDialog::new(), self.project_dir()).add_filter("Prises", &["prises"]).pick_file() else { return };
        if !self.ensure_store() {
            return;
        }
        let mut n = 0;
        self.with_store(|s| {
            n = s.import(&p)?;
            Ok(())
        });
        if n > 0 {
            self.say(format!("{}.", rythmeo_core::count(n, "prise ajoutée")));
        } else {
            self.say("Aucune nouvelle prise dans ce fichier.");
        }
    }

    // ---- Affichage ---------------------------------------------------------

    /// Décompte et témoin de prise, par-dessus l'image.
    pub fn rec_overlay(&self, ui: &Ui, rect: Rect) {
        let p = ui.painter_at(rect);
        let k = (rect.height() / 600.0).clamp(0.5, 2.0);
        let badge = |text: String, color: Color32| {
            let at = rect.left_top() + Vec2::new(18.0, 16.0) * k;
            let g = p.layout_no_wrap(text, FontId::proportional(20.0 * k), Color32::WHITE);
            let back = Rect::from_min_size(at, g.size() + Vec2::new(44.0, 12.0) * k);
            p.rect_filled(back, 6.0 * k, Color32::from_black_alpha(190));
            p.circle_filled(back.left_center() + Vec2::new(17.0 * k, 0.0), 8.0 * k, color);
            p.galley(at + Vec2::new(32.0, 6.0) * k, g, Color32::WHITE);
        };
        // Un cadre de couleur dit l'état de loin ; le mot le dit sans la couleur.
        let frame = |color: Color32| {
            p.rect_stroke(rect, 0.0, egui::Stroke::new(5.0 * k, color), egui::StrokeKind::Inside);
        };
        const BLUE: Color32 = Color32::from_rgb(70, 140, 255);
        const GREEN: Color32 = Color32::from_rgb(50, 175, 90);
        match &self.rec.phase {
            Phase::Idle => {
                if let Some(t) = self.rec.solo.as_ref().and_then(|s| self.rec.takes.iter().find(|t| t.id == s.0)) {
                    frame(GREEN);
                    badge(format!("RÉÉCOUTE - {}, prise {}", t.role_name, t.number), GREEN);
                }
            }
            Phase::Rehearsing { target } => {
                frame(BLUE);
                badge(format!("RÉPÉTITION - {}", target.name), BLUE);
            }
            Phase::Counting { shown, target, .. } => {
                badge(format!("{} - {}", target.name, target.label), Color32::from_rgb(255, 170, 40));
                p.circle_filled(rect.center(), 90.0 * k, Color32::from_black_alpha(170));
                p.text(rect.center(), Align2::CENTER_CENTER, shown.to_string(), FontId::proportional(110.0 * k), Color32::WHITE);
            }
            Phase::Rolling { target, number } => {
                let t = self.film_time(self.transport.pos);
                let (word, color) = if t < target.from { ("ATTENTION", Color32::from_rgb(255, 170, 40)) } else { ("PRISE", Color32::from_rgb(235, 50, 50)) };
                frame(color);
                badge(format!("{word} {number} - {}", target.name), color);
            }
            Phase::Pause { target, .. } => badge(format!("{} - prise suivante", target.name), Color32::GRAY),
        }
    }

    /// Marque d'une phrase dans le script : vrai si une voix est retenue, faux s'il n'y a que des essais.
    pub fn line_voice(&self, i: usize) -> Option<bool> {
        let l = &self.doc.lines[i];
        if self.rec.takes.is_empty() {
            return None;
        }
        let (from, to) = (self.film_time(l.start() as f64), self.film_time(l.last_frame() as f64));
        let role = l.role.as_deref().unwrap_or_default();
        let mut own = self.rec.takes.iter().filter(|t| t.state == State::Ready && t.role == role && t.overlaps(from, to.max(from + 0.01))).peekable();
        own.peek()?;
        // Une voix dont le texte a changé depuis est à refaire.
        Some(own.any(|t| t.kept && !self.outdated(t)))
    }

    /// Pour chaque rôle qui parle : phrases avec une voix retenue, phrases à enregistrer.
    pub fn progress(&self) -> Vec<(String, usize, usize)> {
        let mut ids: Vec<String> = self.doc.roles.iter().map(|r| r.id.clone()).collect();
        ids.push(String::new());
        ids.into_iter().filter_map(|id| {
            let lines: Vec<usize> = (0..self.doc.lines.len()).filter(|&i| self.recordable(i, &id)).collect();
            let done = lines.iter().filter(|&&i| self.line_voice(i) == Some(true)).count();
            (!lines.is_empty()).then_some((id, done, lines.len()))
        }).collect()
    }

    fn recordable(&self, i: usize, role: &str) -> bool {
        let l = &self.doc.lines[i];
        !l.is_open() && l.role.as_deref().unwrap_or_default() == role
    }

    /// Phrases d'un rôle encore sans voix retenue, dans l'ordre du film, groupées par boucle.
    pub fn mute_lines(&self, role: &str) -> Vec<(Option<i32>, Vec<usize>)> {
        let mut idx: Vec<usize> = (0..self.doc.lines.len()).filter(|&i| self.recordable(i, role) && self.line_voice(i) != Some(true)).collect();
        idx.sort_by_key(|&i| self.doc.lines[i].start());
        let mut out: Vec<(Option<i32>, Vec<usize>)> = Vec::new();
        for i in idx {
            let lp = self.doc.loops.iter().filter(|x| x.frame <= self.doc.lines[i].start()).max_by_key(|x| x.frame).map(|x| x.number);
            match out.last_mut() {
                Some((n, v)) if *n == lp => v.push(i),
                _ => out.push((lp, vec![i])),
            }
        }
        out
    }

    /// Rôle de la séance : celui de la prise visée, sinon le premier qui a encore des phrases à faire.
    fn session_role(&self) -> Option<String> {
        self.target().ok().filter(|t| t.to.is_finite()).map(|t| t.role)
            .or_else(|| self.progress().into_iter().find(|p| p.1 < p.2).map(|p| p.0))
    }

    /// Va à la phrase suivante du rôle sans voix retenue ; après la dernière, repart du début.
    pub fn next_mute(&mut self) {
        let Some(role) = self.session_role() else { return self.say("Aucune phrase à enregistrer.") };
        let frame = self.transport.frame();
        let todo: Vec<usize> = self.mute_lines(&role).into_iter().flat_map(|g| g.1).collect();
        match todo.iter().find(|&&i| self.doc.lines[i].start() > frame).or(todo.first()) {
            Some(&i) => {
                self.leave_edit();
                self.goto_line(i);
            }
            None => self.say("Toutes les phrases de ce rôle ont une voix retenue."),
        }
    }

    /// Page à imprimer : par rôle et par boucle, les phrases qui restent à enregistrer.
    pub fn session_plan(&self) -> String {
        use std::fmt::Write;
        let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let title = esc(&format!("Plan de séance - {}", self.stem()));
        let mut o = format!("<!DOCTYPE html>\n<html lang=\"fr\"><head><meta charset=\"utf-8\"><title>{title}</title>\n<style>body{{font-family:sans-serif;margin:2em}}h2{{break-after:avoid;margin-top:1.5em}}td{{padding:2px 10px;vertical-align:top}}td:first-child{{font-family:monospace;white-space:nowrap}}</style></head><body>\n<h1>{title}</h1>\n");
        for (role, done, total) in self.progress() {
            if done == total {
                continue;
            }
            let name = self.doc.role(&role).map_or("Sans rôle".to_string(), |r| r.name.clone());
            let _ = writeln!(o, "<h2>{} - {} à enregistrer sur {total}, environ {}</h2>", esc(&name), rythmeo_core::count(total - done, "phrase"), self.estimate(total - done));
            for (lp, lines) in self.mute_lines(&role) {
                let _ = writeln!(o, "<h3>{}</h3>\n<table>", lp.map_or("Avant la première boucle".into(), |n| format!("Boucle {n}")));
                for i in lines {
                    let l = &self.doc.lines[i];
                    let _ = writeln!(o, "<tr><td>{}</td><td>{}</td></tr>", self.doc.rate.format(l.start()), esc(&l.clean_text()));
                }
                o.push_str("</table>\n");
            }
        }
        o.push_str("</body></html>\n");
        o
    }

    /// Durée de séance estimée pour `n` phrases, au rythme prévu.
    fn estimate(&self, n: usize) -> String {
        match (n * 60).div_ceil(self.settings.plan_rate.max(1) as usize) {
            m if m < 60 => format!("{m} min"),
            m => format!("{} h {:02}", m / 60, m % 60),
        }
    }

    /// Même contenu que le plan de séance, une phrase par ligne, pour un tableur.
    pub fn session_sheet(&self) -> String {
        use rythmeo_core::stats::cell;
        let mut o = String::from("\u{feff}Rôle;Boucle;Timecode;Durée (s);Texte;Note\r\n");
        for (role, ..) in self.progress() {
            let name = self.doc.role(&role).map_or("Sans rôle", |r| &r.name);
            for (lp, lines) in self.mute_lines(&role) {
                for l in lines.into_iter().map(|i| &self.doc.lines[i]) {
                    let time = format!("{:.1}", self.doc.rate.seconds(l.last_frame() - l.start())).replace('.', ",");
                    let row = [cell(name, ';'), lp.map_or(String::new(), |n| n.to_string()), self.doc.rate.format(l.start()), time, cell(&l.clean_text(), ';'), cell(&l.note, ';')];
                    o += &(row.join(";") + "\r\n");
                }
            }
        }
        o
    }

    pub fn save_session_plan(&mut self) {
        let plan = self.session_plan();
        self.export("PLAN DE SEANCE", "Page web", "html", move |_| plan);
    }

    pub fn voice_panel(&mut self, ui: &mut Ui, cmds: &mut Vec<Cmd>) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.heading("Voix");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("✖").on_hover_text("Fermer le panneau et le micro").clicked() {
                    cmds.push(Cmd::VoicePanel);
                }
            });
        });
        self.found_panel(ui);
        let busy = self.rec.busy();
        ui.add_enabled_ui(!busy, |ui| self.mic_panel(ui));
        ui.separator();
        self.target_panel(ui, cmds);
        ui.separator();
        egui::TopBottomPanel::bottom("voice_foot").show_separator_line(false).frame(egui::Frame::NONE).show_inside(ui, |ui| self.foot_panel(ui, cmds));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| ui.add_enabled_ui(!busy, |ui| self.takes_panel(ui)));
        });
    }

    fn found_panel(&mut self, ui: &mut Ui) {
        if self.rec.opening.is_some() {
            crate::views::note(ui, "Ouverture des prises…");
        }
        let mut choice = None;
        for f in &self.rec.found {
            ui.group(|ui| {
                ui.label(format!("Prises d'un document disparu sur la même vidéo : {}.", f.takes));
                if !f.doc.is_empty() {
                    crate::views::note(ui, &f.doc);
                }
                if ui.button("Les associer à ce document").clicked() {
                    choice = Some(f.film.clone());
                }
            });
        }
        if choice.is_some() {
            self.open_takes(choice);
        }
    }

    fn mic_panel(&mut self, ui: &mut Ui) {
        let mut reopen = false;
        ui.horizontal(|ui| {
            ui.label("Micro :");
            let name = self.rec.mic.as_ref().map(|m| m.name.clone()).or(self.settings.mic_name.clone()).unwrap_or_else(|| "Micro du système".into());
            egui::ComboBox::from_id_salt("mic").width(170.0).selected_text(name).truncate().show_ui(ui, |ui| {
                if ui.selectable_label(self.settings.mic_name.is_none(), "Micro du système").clicked() {
                    self.settings.mic_name = None;
                    reopen = true;
                }
                for n in &self.rec.mics {
                    if ui.selectable_label(self.settings.mic_name.as_ref() == Some(n), n).clicked() {
                        self.settings.mic_name = Some(n.clone());
                        reopen = true;
                    }
                }
            });
            if ui.button("⟲").on_hover_text("Chercher les micros branchés").clicked() {
                self.rec.mics = mic::list();
                reopen = true;
            }
        });
        let channels = self.rec.mic.as_ref().map_or(1, |m| m.channels as usize);
        if channels > 1 {
            ui.horizontal(|ui| {
                ui.label("Entrée :");
                for c in 0..channels.min(8) {
                    if ui.selectable_label(self.settings.mic_channel.min(channels - 1) == c, (c + 1).to_string()).clicked() {
                        self.settings.mic_channel = c;
                        reopen = true;
                    }
                }
            });
        }
        if reopen {
            self.settings.save();
            self.rec.mic = None;
            self.open_mic();
        }
        // Vumètre : monte aussitôt, redescend doucement.
        let peak = self.rec.mic.as_ref().map_or(0.0, Mic::peak);
        let dt = ui.input(|i| i.stable_dt).min(0.2);
        self.rec.level = peak.max(self.rec.level * (-4.0 * dt).exp());
        let db = 20.0 * self.rec.level.max(1e-4).log10();
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 16.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(r, 3.0, ui.visuals().extreme_bg_color);
        let x = |d: f32| r.left() + r.width() * ((d + 60.0) / 60.0).clamp(0.0, 1.0);
        let color = if db > -3.0 { Color32::from_rgb(230, 60, 50) } else if db > -10.0 { Color32::from_rgb(235, 170, 40) } else { Color32::from_rgb(60, 180, 90) };
        p.rect_filled(Rect::from_min_max(r.min, egui::pos2(x(db), r.bottom())), 3.0, color);
        for d in [-40.0, -20.0, -10.0, -3.0] {
            p.vline(x(d), r.y_range(), (1.0, ui.visuals().weak_text_color()));
        }
        if self.rec.mic.is_some() {
            p.text(r.right_center() - Vec2::new(6.0, 0.0), Align2::RIGHT_CENTER, format!("{db:.0} dB"), FontId::monospace(11.0), ui.visuals().strong_text_color());
        } else {
            ui.colored_label(ui.visuals().warn_fg_color, &self.rec.mic_error);
        }
        let before = self.settings.clone();
        ui.horizontal(|ui| {
            ui.label("Écoute :");
            let vi = self.audio_file.is_some();
            let s = &mut self.settings;
            let shown = match s.rec_listen {
                1 if vi => "VI",
                1 => "VO (aucune VI)",
                2 => "Rien",
                _ => "VO",
            };
            egui::ComboBox::from_id_salt("listen").selected_text(shown).show_ui(ui, |ui| {
                ui.selectable_value(&mut s.rec_listen, 1, "VI");
                ui.selectable_value(&mut s.rec_listen, 0, "VO");
                ui.selectable_value(&mut s.rec_listen, 2, "Rien");
            });
            ui.checkbox(&mut s.rec_others, "Autres rôles").on_hover_text("Entendre les voix retenues des autres rôles. Portez un casque, sinon le micro les capte.");
        });
        let s = &mut self.settings;
        ui.horizontal(|ui| {
            ui.checkbox(&mut s.rec_countdown, "Décompte");
            ui.checkbox(&mut s.rec_beep, "Bips");
            ui.add_enabled(self.rec.what != What::Free, egui::Checkbox::new(&mut s.rec_repeat, "Enchaîner")).on_hover_text("Recommencer aussitôt une nouvelle prise, jusqu'à Échap");
        });
        ui.horizontal(|ui| {
            ui.label("Élan :");
            ui.add(egui::DragValue::new(&mut s.rec_preroll).range(0.0..=10.0).speed(0.1).fixed_decimals(1).suffix(" s"));
            ui.label("Retard du micro :").on_hover_text("À augmenter si les voix tombent trop tard (micro Bluetooth…)");
            ui.add(egui::DragValue::new(&mut s.mic_latency_ms).range(-500..=1000).suffix(" ms"));
        });
        if self.settings != before {
            self.settings.save();
        }
    }

    fn target_panel(&mut self, ui: &mut Ui, cmds: &mut Vec<Cmd>) {
        let busy = self.rec.busy();
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal(|ui| {
                ui.label("Enregistrer :");
                ui.selectable_value(&mut self.rec.what, What::Line, "une phrase");
                ui.selectable_value(&mut self.rec.what, What::Loop, "une boucle");
                ui.selectable_value(&mut self.rec.what, What::Free, "librement").on_hover_text("D'ici jusqu'à ce que vous arrêtiez, même sans phrase dans la bande");
            });
            ui.horizontal(|ui| {
                let free = self.rec.what == What::Free;
                if self.rec.what != What::Line {
                    ui.label("Rôle :");
                    let shown = if free {
                        self.rec.role.as_ref().and_then(|r| self.doc.role(r)).map_or("Aucun".into(), |r| r.name.clone())
                    } else {
                        self.target().map(|t| t.name).unwrap_or_else(|_| "—".into())
                    };
                    let mut role = self.rec.role.clone();
                    egui::ComboBox::from_id_salt("rec_role").selected_text(shown).show_ui(ui, |ui| {
                        if free {
                            ui.selectable_value(&mut role, None, "Aucun");
                        }
                        for r in &self.doc.roles {
                            ui.selectable_value(&mut role, Some(r.id.clone()), &r.name);
                        }
                    });
                    self.rec.role = role;
                }
            });
        });
        let running = match &self.rec.phase {
            Phase::Counting { target, .. } | Phase::Rolling { target, .. } | Phase::Rehearsing { target } | Phase::Pause { target, .. } => Some(target.clone()),
            Phase::Idle => None,
        };
        let target = running.map_or_else(|| self.target(), Ok);
        match &target {
            Ok(t) => {
                let color = self.doc.role(&t.role).map_or(ui.visuals().text_color(), |r| rythmo::role_color(r.color, self.dark()));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&t.name).color(color).strong());
                    ui.add(egui::Label::new(&t.label).truncate());
                });
            }
            Err(e) => {
                crate::views::note(ui, e);
            }
        }
        let (text, fill) = if busy { ("■  Arrêter", Color32::from_rgb(110, 110, 115)) } else { ("⏺  Enregistrer", Color32::from_rgb(190, 40, 40)) };
        let can = busy || target.is_ok() && self.rec.mic.is_some();
        let b = egui::Button::new(RichText::new(text).size(18.0).color(Color32::WHITE)).fill(fill).min_size(Vec2::new(ui.available_width(), 36.0));
        if ui.add_enabled(can, b).on_hover_text(crate::command::key_label("Ctrl+Maj+R")).clicked() {
            cmds.push(Cmd::Record);
        }
        ui.add_enabled_ui(!busy && target.is_ok(), |ui| {
            ui.horizontal(|ui| {
                if ui.add_enabled(target.as_ref().is_ok_and(|t| t.to.is_finite()), egui::Button::new("Répéter")).on_hover_text(format!("Sans enregistrer ({})", crate::command::key_label("Ctrl+Maj+P"))).clicked() {
                    cmds.push(Cmd::Rehearse);
                }
                let s = &mut self.settings;
                let before = s.rehearse_listen;
                let name = |n: u8| ["avec la VO", "avec la VI", "sans le film"][n.min(2) as usize];
                egui::ComboBox::from_id_salt("rehearse_listen").width(96.0).selected_text(name(before)).show_ui(ui, |ui| {
                    for n in 0..3 {
                        ui.selectable_value(&mut s.rehearse_listen, n, name(n));
                    }
                });
                if s.rehearse_listen != before {
                    s.save();
                }
                if ui.button("Réécouter").on_hover_text(format!("La prise retenue, sinon la dernière ({})", crate::command::key_label("Ctrl+Maj+L"))).clicked() {
                    cmds.push(Cmd::Relisten);
                }
            });
        });
    }

    fn takes_panel(&mut self, ui: &mut Ui) {
        let Ok(target) = self.target() else {
            crate::views::note(ui, "Les prises de la phrase ou de la boucle choisie s'affichent ici.");
            return;
        };
        let free = target.to.is_infinite();
        let own = |t: &Take| if free { t.is_free() } else { t.role == target.role && t.overlaps(target.from, target.to.max(target.from + 0.01)) };
        let list: Vec<usize> = (0..self.rec.takes.len()).filter(|i| self.rec.takes[*i].state == State::Ready && own(&self.rec.takes[*i])).collect();
        if list.is_empty() {
            crate::views::note(ui, if free { "Placez-vous où la voix doit commencer, puis Enregistrer. Échap ou Espace l'arrête." } else { "Aucune prise pour l'instant." });
        }
        let mut act: Option<(String, Act)> = None;
        for i in list {
            let id = self.rec.takes[i].id.clone();
            let analysis = self.analysis_of(&id);
            let old = self.outdated(&self.rec.takes[i]);
            let place = free.then(|| {
                let t = &self.rec.takes[i];
                let who = t.role_name.strip_suffix(" (libre)").map_or(String::new(), |n| format!("{n}, "));
                format!("{who}{}, {:.1} s", self.doc.rate.format(self.film_pos(t.from).round() as i64), t.to - t.from).replace('.', ",")
            });
            let t = &mut self.rec.takes[i];
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("▶").on_hover_text("Écouter avec l'image").clicked() {
                        act = Some((id.clone(), Act::Play));
                    }
                    ui.strong(format!("Prise {}", t.number));
                    let star = RichText::new("★").size(18.0).color(if t.kept { Color32::from_rgb(240, 190, 40) } else { ui.visuals().weak_text_color() });
                    if ui.add(egui::Button::new(star).frame(false)).on_hover_text(if t.kept { "Prise retenue" } else { "Retenir cette prise" }).clicked() {
                        act = Some((id.clone(), Act::Keep(!t.kept)));
                    }
                    egui::ComboBox::from_id_salt(("status", &id)).width(96.0).selected_text(t.status.label()).show_ui(ui, |ui| {
                        for s in Status::ALL {
                            if ui.selectable_label(t.status == s, s.label()).clicked() {
                                act = Some((id.clone(), Act::Status(s)));
                            }
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("🗑").on_hover_text("Mettre à la corbeille").clicked() {
                            act = Some((id.clone(), Act::Trash(true)));
                        }
                    });
                });
                if let Some(p) = place {
                    ui.label(p);
                }
                ui.horizontal(|ui| {
                    ui.label("Décaler :").on_hover_text("Plus : la voix arrive plus tard");
                    let r = ui.add(egui::DragValue::new(&mut t.nudge).range(-5000..=5000).suffix(" ms"));
                    if r.drag_stopped() || r.lost_focus() || r.changed() && !r.dragged() && !r.has_focus() {
                        act = Some((id.clone(), Act::Nudge(t.nudge)));
                    }
                    if !t.issues.is_empty() {
                        let text = t.issues.split(',').map(qc::label).collect::<Vec<_>>().join(", ");
                        ui.colored_label(ui.visuals().warn_fg_color, format!("⚠ {text}"));
                    } else if let Some(l) = t.lufs {
                        crate::views::note(ui, format!("{l:.0} LUFS"));
                    }
                });
                if old {
                    ui.horizontal(|ui| {
                        ui.colored_label(ui.visuals().warn_fg_color, "⚠ à refaire : le texte a changé");
                        if ui.small_button("Garder telle quelle").on_hover_text("Cette prise convient aussi au nouveau texte").clicked() {
                            act = Some((id.clone(), Act::TextOk));
                        }
                    });
                }
                if analysis.show(ui) {
                    act = Some((id.clone(), Act::Analyse));
                }
            });
        }
        let trash: Vec<(String, String)> = self.rec.takes.iter().filter(|t| t.state == State::Trashed).map(|t| (t.id.clone(), format!("{}, prise {}", t.role_name, t.number))).collect();
        if !trash.is_empty() {
            ui.add_space(8.0);
            egui::CollapsingHeader::new(format!("Corbeille ({})", trash.len())).id_salt("trash").show(ui, |ui| {
                for (id, name) in &trash {
                    ui.horizontal(|ui| {
                        ui.label(name);
                        if ui.small_button("Reprendre").clicked() {
                            act = Some((id.clone(), Act::Trash(false)));
                        }
                    });
                }
                if ui.button("Vider la corbeille…").clicked() && ask("Effacer définitivement le son des prises de la corbeille ? Cette action ne peut pas être annulée.") {
                    self.with_store(|s| s.empty_trash().map(|_| ()));
                }
            });
        }
        match act {
            Some((id, Act::Play)) => self.play_take(&id),
            Some((id, Act::Keep(k))) => {
                self.with_store(|s| s.keep(&id, k));
                if k {
                    self.auto_analysis(&id);
                }
            }
            Some((id, Act::Status(v))) => self.with_store(|s| s.set_status(&id, v)),
            Some((id, Act::Trash(g))) => self.with_store(|s| s.trash(&id, g)),
            Some((id, Act::TextOk)) => self.confirm_text(&id),
            Some((id, Act::Analyse)) => self.ask_analysis(&id),
            Some((id, Act::Nudge(n))) => self.with_store(|s| s.set_nudge(&id, n)),
            None => {}
        }
    }

    fn foot_panel(&mut self, ui: &mut Ui, cmds: &mut Vec<Cmd>) {
        ui.separator();
        let ready = self.rec.takes.iter().filter(|t| t.state == State::Ready).count();
        if self.rec.mute.is_none_or(|m| m.0.elapsed().as_secs() >= 1) {
            let n = (0..self.doc.lines.len()).filter(|i| !self.doc.lines[*i].is_open() && self.line_voice(*i) != Some(true)).count();
            self.rec.mute = Some((Instant::now(), n));
        }
        let mute = self.rec.mute.map_or(0, |m| m.1);
        crate::views::note(ui, format!("{}, {}, {} sans voix", rythmeo_core::count(ready, "prise"), rythmeo_core::count(self.rec.kept().len(), "retenue"), rythmeo_core::count(mute, "phrase")));
        egui::CollapsingHeader::new("Avancement").id_salt("rec_progress").show(ui, |ui| {
            let role = self.session_role();
            for (id, done, total) in self.progress() {
                let name = self.doc.role(&id).map_or("Sans rôle".to_string(), |r| r.name.clone());
                let left = if done < total { format!(", environ {}", self.estimate(total - done)) } else { String::new() };
                let text = format!("{name} : {done} / {total}{left}");
                if role.as_deref() == Some(id.as_str()) { ui.strong(text) } else { ui.label(text) };
            }
            if let Some(role) = &role {
                for (lp, lines) in self.mute_lines(role) {
                    crate::views::note(ui, format!("{} : {} à faire", lp.map_or("Avant la 1re boucle".into(), |n| format!("Boucle {n}")), lines.len()));
                }
            }
            ui.horizontal(|ui| {
                ui.label("Rythme prévu :");
                let r = ui.add(egui::DragValue::new(&mut self.settings.plan_rate).range(1..=500).suffix(" phrases / h"));
                if r.drag_stopped() || r.lost_focus() {
                    self.settings.save();
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Phrase suivante sans voix").on_hover_text(crate::command::key_label("Ctrl+Maj+N")).clicked() {
                    cmds.push(Cmd::NextMute);
                }
                if ui.button("Plan de séance…").clicked() {
                    cmds.push(Cmd::SessionPlan);
                }
            });
        });
        if let Some(e) = &self.rec.mirror_error {
            ui.colored_label(ui.visuals().warn_fg_color, "Fichier .prises du projet pas à jour").on_hover_text(e);
        }
        let before = (self.settings.hear_takes, self.settings.rec_level);
        ui.checkbox(&mut self.settings.hear_takes, "Entendre les voix pendant la lecture");
        ui.checkbox(&mut self.settings.rec_level, "Niveler les voix").on_hover_text("Amène chaque prise à -16 LUFS, à l'écoute et à l'export. Les prises enregistrées restent telles quelles.");
        if before != (self.settings.hear_takes, self.settings.rec_level) {
            self.settings.save();
        }
        self.analysis_options(ui);
        match &self.rec.job {
            Some(j) => {
                ui.add(egui::ProgressBar::new(j.progress()).text("Export"));
                if ui.button("Annuler").clicked() {
                    j.cancel();
                }
            }
            None => {
                ui.horizontal(|ui| {
                    if ui.button("Exporter les voix…").clicked() {
                        cmds.push(Cmd::ExportVoices);
                    }
                    if ui.button("Exporter la vidéo…").clicked() {
                        cmds.push(Cmd::ExportMovie);
                    }
                });
            }
        }
        ui.add_space(6.0);
    }
}

enum Act {
    Play,
    Keep(bool),
    Status(Status),
    Trash(bool),
    Nudge(i64),
    Analyse,
    TextOk,
}
