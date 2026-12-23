//! « Envoyer vers DDD » : le projet, la vidéo, la détection, puis les médias, dans cet ordre.

use super::{file_label, media_error, step, Task};
use crate::app::App;
use crate::dialogs::{close_button, Answer, Dialog};
use crate::files::VERSION;
use crate::settings::{data_dir, ddd_cache};
use eframe::egui::{self, Ui};
use rythmeo_core::detx;
use rythmeo_ddd::api::{self, Created, Preview, Project, Sent, VideoState, Wanted};
use rythmeo_ddd::asks;
use rythmeo_ddd::upload::{Nature, Prints, Uploader};
use rythmeo_ddd::{Error, Phase, Progress};
use rythmeo_media::{extract, probe, source};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Vidéo créée sur DDD par Rythmeo, et détection qu'elle a reçue (`liens.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Link {
    site: String,
    compte: String,
    projet: u64,
    video: u64,
    sha256: String,
    export: Option<String>,
    /// La vidéo était déjà là : Rythmeo ne l'a pas créée.
    #[serde(default)]
    autre: bool,
    /// Détection partie, dont la réponse n'est pas encore arrivée.
    #[serde(default)]
    attente: Option<Waiting>,
}

/// Envoi de détection à refaire à l'identique après une réponse perdue : DDD rend alors les mêmes identifiants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Waiting {
    cle: String,
    detx: String,
    efface: u64,
}

/// Réponse à l'envoi de la détection, et vrai si une réponse s'est perdue en route.
type Tried = (bool, rythmeo_ddd::Result<Sent>);

fn links_file() -> PathBuf {
    data_dir().join("DDD").join("liens.json")
}

fn links() -> Vec<Link> {
    std::fs::read(links_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn change_links(f: impl FnOnce(&mut Vec<Link>)) {
    let mut v = links();
    f(&mut v);
    let _ = std::fs::create_dir_all(data_dir().join("DDD"));
    let tmp = links_file().with_extension("tmp");
    if let Ok(b) = serde_json::to_vec_pretty(&v) {
        let _ = std::fs::write(&tmp, b).and_then(|_| std::fs::rename(&tmp, links_file()));
    }
}

/// Vidéo prête sur DDD, ou déjà là.
struct Up {
    envoi: Option<String>,
    created: Created,
    sha: String,
    /// Film remis en Matroska, à effacer une fois l'envoi consommé.
    remuxed: Option<PathBuf>,
}

enum Stage {
    /// Projets, et ce qu'il faut savoir du fichier avant de l'envoyer.
    Projects(Task<(Vec<Project>, Found)>),
    Choose(Vec<Project>),
    Upload(Task<Up>),
    /// Le projet a déjà cette vidéo.
    Already { video: u64 },
    Double(Task<Created>),
    /// La vidéo attend la détection.
    Ready,
    Preview(Task<Preview>),
    Agree(Preview),
    Import(Task<Tried>),
    Media(Task<()>),
    Follow(Task<VideoState>),
    /// Entre deux questions.
    Pause(Instant, f64),
    Done(String),
    Failed { text: String, code: String },
}

/// La préparation des médias s'est arrêtée sur DDD sans aboutir.
const MEDIA_FAILED: &str = "medias";

/// Ce qu'il faut savoir avant l'envoi.
pub struct Found {
    remux: bool,
    attached: bool,
    /// Durée du film et durée permise par l'offre, en minutes, quand il la dépasse ; et le nom de l'offre.
    too_long: Option<(f64, f64, String)>,
}

pub struct Send {
    doc: u64,
    media: PathBuf,
    remux: bool,
    /// Le fichier porte une pièce jointe, que DDD refuse : il est remis en Matroska sans elle.
    attached: bool,
    too_long: Option<(f64, f64, String)>,
    /// Vidéos des projets, pour dire ce qu'elles ont déjà.
    projects: Vec<Project>,
    project: Option<u64>,
    separate: bool,
    up: Option<Up>,
    video: Option<u64>,
    /// Détection marquée, telle qu'elle part.
    detx: String,
    sent: bool,
    stage: Stage,
}

impl Send {
    pub fn busy(&self) -> bool {
        !matches!(self.stage, Stage::Choose(_) | Stage::Already { .. } | Stage::Ready | Stage::Agree(_) | Stage::Done(_) | Stage::Failed { .. })
    }

    /// Étape longue, à montrer hors de la boîte.
    pub fn progress(&self) -> Option<&Progress> {
        match &self.stage {
            Stage::Upload(t) => Some(&t.progress),
            _ => None,
        }
    }

    fn fail(&mut self, text: String, code: &str) {
        self.stage = Stage::Failed { text, code: code.into() };
    }
}

/// Envoie le fichier source, jamais une copie de travail. Un fichier que DDD refuserait est remis en Matroska d'abord.
fn upload(s: &api::Site, p: &Progress, media: &Path, remux: bool, project: u64, fresh: bool) -> rythmeo_ddd::Result<Up> {
    let link = s.link();
    let who = s.session.account()?.ok_or(Error::Disconnected)?.id;
    let file = if remux { source::proxy_path(&s.cache.join("remux"), media) } else { media.to_path_buf() };
    if remux && !file.is_file() {
        let info = probe::probe_video(media).map_err(Error::Invalid)?;
        std::fs::create_dir_all(s.cache.join("remux"))?;
        p.begin(Phase::Extracting, 0);
        let part = file.with_extension("part");
        extract::remux(media, &info, &part, &step(p, info.duration)).map_err(|e| media_error(e, p))?;
        std::fs::rename(&part, &file)?;
    }
    let remuxed = remux.then(|| file.clone());
    let sha = Prints::new(&s.cache).of(&file, p)?;
    // Créée lors d'un essai précédent, et encore sans détection.
    let same = |l: &Link| l.site == link.site() && l.compte == who && l.projet == project && l.sha256 == sha && l.export.is_none();
    if let Some(l) = links().into_iter().find(|l| !fresh && same(l)) {
        forget_remux(&remuxed);
        return Ok(Up { envoi: None, created: Created::Video(l.video), sha, remuxed });
    }
    let asks = s.asks(&who);
    // Création dont la réponse s'était perdue : rien à renvoyer.
    for double in [false, true] {
        let w = Wanted { project, sha: &sha, double };
        if let Some(Created::Video(video)) = api::resume_video(&link, &asks, p, w)? {
            made(s, &who, project, video, &sha);
            api::created(&asks, w)?;
            forget_remux(&remuxed);
            return Ok(Up { envoi: None, created: Created::Video(video), sha, remuxed });
        }
    }
    let up = Uploader::new(&link, &who, &s.cache);
    let ready = up.send(&file, Nature::Video, p)?;
    let w = Wanted { project, sha: &sha, double: false };
    let created = api::create_video(&link, &asks, p, w, &ready.envoi)?;
    if let Created::Video(video) = created {
        made(s, &who, project, video, &sha);
        api::created(&asks, w)?;
        up.used(&ready.envoi)?;
        forget_remux(&remuxed);
    }
    Ok(Up { envoi: Some(ready.envoi), created, sha, remuxed })
}

fn forget_remux(file: &Option<PathBuf>) {
    if let Some(f) = file {
        let _ = std::fs::remove_file(f);
    }
}

fn made(s: &api::Site, who: &str, projet: u64, video: u64, sha: &str) {
    let l = Link { site: s.client.origin().as_str().into(), compte: who.into(), projet, video, sha256: sha.into(), export: None, autre: false, attente: None };
    change_links(|v| {
        v.retain(|o| !(o.site == l.site && o.video == l.video));
        v.push(l);
    });
}

/// Vrai si `a` est la phrase envoyée `b` : sa marque, et au moins sa place ou son texte.
fn same_sent(a: &rythmeo_core::Line, b: &rythmeo_core::Line) -> bool {
    let tmp = |l: &rythmeo_core::Line| l.ddd.as_ref().and_then(|d| d.tmp.clone());
    tmp(a).is_some() && tmp(a) == tmp(b) && (a.start() == b.start() || a.clean_text() == b.clean_text())
}

/// L'avertissement d'un film plus long que ce que permet l'offre.
fn too_long(s: &Send) -> Option<String> {
    let (film, max, plan) = s.too_long.as_ref()?;
    let plan = if plan.is_empty() { "L'offre du compte".to_string() } else { format!("L'offre {plan}") };
    Some(format!("Ce film dure {} min. {plan} permet des vidéos de {} min au plus : DDD refusera de la créer, une fois la vidéo envoyée.", film.ceil(), max))
}

impl App {
    pub fn open_ddd_send(&mut self) {
        self.leave_edit();
        let current = self.ddd.send.as_ref().is_some_and(|s| s.busy() || matches!(s.stage, Stage::Ready | Stage::Already { .. }));
        if !current {
            self.ddd.send = None;
            if let Err(e) = self.start_send() {
                return self.say(e);
            }
        }
        self.open_dialog_window(Dialog::DddSend);
    }

    fn start_send(&mut self) -> Result<(), String> {
        let media = self.video.as_ref().map(|v| v.source.clone()).ok_or("Ouvrez d'abord la vidéo de ce document.")?;
        if self.doc.lines.is_empty() {
            return Err("Ce document n'a aucune phrase à envoyer.".into());
        }
        if !self.doc.marks_are_ours() {
            return Err("Les marques « ddd: » de ce fichier ne sont pas celles de DDD : il ne peut pas être envoyé.".into());
        }
        let file = media.clone();
        let stage = Stage::Projects(self.task(move |s, p| {
            let attached = extract::has_attachments(&file);
            let info = probe::probe_video(&file).map_err(Error::Invalid)?;
            let remux = attached || extract::needs_remux(&info);
            let link = s.link();
            let projects = api::projects(&link, p)?;
            // La création de la vidéo serait refusée : mieux vaut le dire avant de l'envoyer.
            let plan = api::plan(&link, p)?;
            let minutes = info.duration / 60.0;
            let too_long = plan.video_minutes.filter(|max| minutes > *max).map(|max| (minutes, max, plan.name));
            Ok((projects, Found { remux, attached, too_long }))
        }));
        self.ddd.send = Some(Send { doc: self.doc_number, media, remux: false, attached: false, too_long: None, projects: Vec::new(), project: None, separate: true, up: None, video: None, detx: String::new(), sent: false, stage });
        Ok(())
    }

    fn start_upload(&mut self, fresh: bool) {
        let Some((media, remux, project)) = self.ddd.send.as_ref().and_then(|s| Some((s.media.clone(), s.remux, s.project?))) else { return };
        let task = self.task(move |s, p| upload(s, p, &media, remux, project, fresh));
        if let Some(s) = &mut self.ddd.send {
            s.stage = Stage::Upload(task);
        }
    }

    /// Crée une autre vidéo depuis le même envoi.
    fn start_double(&mut self) {
        let Some((project, envoi, sha, remuxed)) = self.ddd.send.as_ref().and_then(|s| s.up.as_ref().and_then(|u| Some((s.project?, u.envoi.clone()?, u.sha.clone(), u.remuxed.clone())))) else { return };
        let task = self.task(move |s, p| {
            let link = s.link();
            let who = s.session.account()?.ok_or(Error::Disconnected)?.id;
            let (asks, w) = (s.asks(&who), Wanted { project, sha: &sha, double: true });
            let c = api::create_video(&link, &asks, p, w, &envoi)?;
            if let Created::Video(v) = c {
                made(s, &who, project, v, &sha);
                api::created(&asks, w)?;
                Uploader::new(&link, &who, &s.cache).used(&envoi)?;
                forget_remux(&remuxed);
            }
            Ok(c)
        });
        if let Some(s) = &mut self.ddd.send {
            s.stage = Stage::Double(task);
        }
    }

    /// Marque les phrases, dans tout l'historique, et demande l'aperçu.
    fn start_preview(&mut self) {
        let Some((doc, video)) = self.ddd.send.as_ref().and_then(|s| Some((s.doc, s.video?))) else { return };
        if doc != self.doc_number {
            if let Some(s) = &mut self.ddd.send {
                s.fail("Un autre document est ouvert. Rouvrez celui qui était envoyé, puis recommencez : la vidéo, elle, est sur DDD.".into(), "");
            }
            return;
        }
        self.leave_edit();
        if let Some(w) = self.waiting(video) {
            return self.resume_import(video, w);
        }
        self.history.mark(&mut self.doc);
        let detx = detx::store(&self.doc.to_send(), VERSION);
        let text = detx.clone();
        let task = self.task(move |s, p| api::preview_detection(&s.link(), p, video, &text));
        if let Some(s) = &mut self.ddd.send {
            s.detx = detx;
            s.stage = Stage::Preview(task);
        }
    }

    fn start_import(&mut self, erase: u64) {
        let Some((detx, video, project, sha)) = self.ddd.send.as_ref().and_then(|s| Some((s.detx.clone(), s.video?, s.project?, s.up.as_ref().map(|u| u.sha.clone()).unwrap_or_default()))) else { return };
        let cle = match asks::new_key() {
            Ok(k) => k,
            Err(e) => return self.say(e.to_string()),
        };
        let w = Waiting { cle, detx, efface: erase };
        let site = self.settings.ddd_site().to_string();
        // Gardée avant de partir : même fermé entre-temps, Rythmeo retrouvera les identifiants.
        change_links(|v| {
            if !v.iter().any(|l| l.site == site && l.video == video) {
                v.push(Link { site: site.clone(), compte: String::new(), projet: project, video, sha256: sha, export: None, autre: true, attente: None });
            }
            v.iter_mut().filter(|l| l.site == site && l.video == video).for_each(|l| l.attente = Some(w.clone()));
        });
        self.import(video, w, false);
    }

    fn import(&mut self, video: u64, w: Waiting, before: bool) {
        let task = self.task(move |s, p| {
            let mut lost = before;
            let r = api::send_detection(&s.link(), p, video, &w.detx, w.efface, &w.cle, &mut lost);
            Ok((lost, r))
        });
        if let Some(s) = &mut self.ddd.send {
            s.stage = Stage::Import(task);
        }
    }

    /// Détection partie vers cette vidéo, et restée sans réponse.
    fn waiting(&self, video: u64) -> Option<Waiting> {
        links().into_iter().find(|l| l.site == self.settings.ddd_site() && l.video == video)?.attente
    }

    /// La réponse est arrivée, ou ne viendra pas.
    fn answered(&self, video: u64) {
        change_links(|v| {
            let here = |l: &Link| l.site == self.settings.ddd_site() && l.video == video;
            v.iter_mut().filter(|l| here(l)).for_each(|l| l.attente = None);
            v.retain(|l| !(here(l) && l.autre && l.export.is_none()));
        });
    }

    /// Refait un envoi dont la réponse s'est perdue : les mêmes octets, sous la même clé.
    fn resume_import(&mut self, video: u64, w: Waiting) {
        if !self.sent_from_here(&w.detx) {
            if let Some(s) = &mut self.ddd.send {
                s.fail("Une détection est déjà partie vers cette vidéo, et sa réponse s'est perdue. Rouvrez le document envoyé pour retrouver ses identifiants, ou créez une autre vidéo.".into(), "video_non_vide");
            }
            return;
        }
        if let Some(s) = &mut self.ddd.send {
            s.detx = w.detx.clone();
        }
        self.import(video, w, true);
    }

    /// Vrai si la détection envoyée est celle de ce document, qui porte alors ses marques.
    fn sent_from_here(&mut self, sent: &str) -> bool {
        let Ok(sent) = detx::load(sent, Some(self.doc.rate)) else { return false };
        let tmp = |l: &rythmeo_core::Line| l.ddd.as_ref().and_then(|d| d.tmp.clone());
        let place = |l: &rythmeo_core::Line| (tmp(l), l.start(), l.clean_text());
        // Fermé sans être enregistré : le même document, phrase pour phrase, retrouve ses marques.
        let mut d = self.doc.clone();
        d.mark_lines();
        if d.lines.len() == sent.lines.len() && d.lines.iter().zip(&sent.lines).all(|(a, b)| place(a) == place(b)) {
            self.history.mark(&mut self.doc);
            return true;
        }
        if self.doc.lines.iter().all(|l| tmp(l).is_none()) {
            return false;
        }
        // Modifié depuis : ses marques suffisent. Une copie de phrase ne prend pas l'identifiant de l'autre.
        let mut seen = std::collections::HashSet::new();
        for l in &mut self.doc.lines {
            if tmp(l).is_some_and(|t| !seen.insert(t)) {
                if let Some(d) = &mut l.ddd {
                    d.set_tmp(None);
                }
            }
        }
        let same = |a: &rythmeo_core::Line| sent.lines.iter().any(|b| same_sent(a, b));
        let marked = self.doc.lines.iter().filter(|l| tmp(l).is_some()).count();
        self.doc.lines.iter().filter(|l| same(l)).count() * 2 >= marked
    }

    fn start_media(&mut self) {
        let Some((video, separate)) = self.ddd.send.as_ref().and_then(|s| Some((s.video?, s.separate))) else { return };
        let task = self.task(move |s, p| api::prepare_media(&s.link(), p, video, separate));
        if let Some(s) = &mut self.ddd.send {
            s.stage = Stage::Media(task);
        }
    }

    /// L'envoi n'a pas eu lieu : le document redevient ce qu'il était.
    pub(super) fn unmark(&mut self) {
        let waits = self.ddd.send.as_ref().and_then(|s| s.video).is_some_and(|v| self.waiting(v).is_some());
        if !waits && self.ddd.send.as_ref().is_some_and(|s| s.doc == self.doc_number && !s.detx.is_empty() && !s.sent) {
            self.history.unmark(&mut self.doc);
            if let Some((l, from, _)) = &mut self.clip {
                if *from == self.doc_number {
                    l.unmark();
                }
            }
        }
        if let Some(s) = &mut self.ddd.send {
            s.detx.clear();
        }
    }

    pub(super) fn send_closed(&mut self) {
        // L'aperçu ne vaudrait plus rien après d'autres modifications.
        if self.ddd.send.as_ref().is_some_and(|s| matches!(s.stage, Stage::Preview(_) | Stage::Agree(_))) {
            self.unmark();
            if let Some(s) = &mut self.ddd.send {
                s.stage = Stage::Ready;
            }
        }
    }

    fn graft(&mut self, sent: Sent) {
        let Some(s) = &mut self.ddd.send else { return };
        s.sent = true;
        let (doc, video, detx) = (s.doc, s.video, s.detx.clone());
        let site = self.settings.ddd_site().to_string();
        if doc != self.doc_number {
            // L'envoi reste en attente : rouvert, le document retrouvera ses identifiants.
            return self.say("La détection est sur DDD, mais son document a été fermé avant de recevoir les identifiants. Rouvrez-le aujourd'hui et envoyez-le de nouveau pour les retrouver.");
        }
        let none = Default::default();
        change_links(|v| v.iter_mut().filter(|l| l.site == site && Some(l.video) == video).for_each(|l| (l.export, l.attente) = (Some(sent.export.clone()), None)));
        self.history.graft(&mut self.doc, &sent.export, &sent.ids);
        // Coupée pendant l'envoi, la phrase reçoit aussi son identifiant ; coupée avant, elle n'en a pas.
        if let Some((l, from, export)) = &mut self.clip {
            if *from == self.doc_number {
                let went = detx::load(&detx, Some(self.doc.rate)).is_ok_and(|d| d.lines.iter().any(|o| same_sent(l, o)));
                l.graft(if went { &sent.ids } else { &none });
                *export = Some(sent.export.clone());
            }
        }
        self.dirty = true;
    }

    pub(super) fn send_tick(&mut self) {
        let Some(mut s) = self.ddd.send.take() else { return };
        let stage = std::mem::replace(&mut s.stage, Stage::Ready);
        self.ddd.send = Some(s);
        // Suite à donner, une fois l'étape rangée.
        let mut then: Option<fn(&mut App)> = None;
        let after = |a: &mut App, stage: Stage| if let Some(s) = &mut a.ddd.send { s.stage = stage };
        macro_rules! poll {
            ($t:expr, $same:expr, $ok:expr) => {
                match $t.poll() {
                    None => after(self, $same($t)),
                    Some(Ok(v)) => $ok(self, v),
                    Some(Err(e)) => {
                        let (text, code) = (self.ddd_error(&e), e.code().to_string());
                        if e.status() == 404 {
                            // La vidéo d'un essai précédent n'est plus sur DDD.
                            let video = self.ddd.send.as_ref().and_then(|s| s.video);
                            change_links(|v| v.retain(|l| Some(l.video) != video || l.export.is_some() || l.attente.is_some()));
                        }
                        self.unmark();
                        after(self, Stage::Failed { text, code });
                    }
                }
            };
        }
        match stage {
            Stage::Projects(t) => poll!(t, Stage::Projects, |a: &mut App, (v, f): (Vec<Project>, Found)| {
                let Some(s) = &mut a.ddd.send else { return };
                (s.remux, s.attached, s.too_long) = (f.remux, f.attached, f.too_long);
                s.projects.clone_from(&v);
                s.stage = Stage::Choose(v);
            }),
            Stage::Upload(t) => poll!(t, Stage::Upload, |a: &mut App, u: Up| {
                let Some(s) = &mut a.ddd.send else { return };
                s.stage = match u.created {
                    Created::Video(v) => {
                        s.video = Some(v);
                        Stage::Ready
                    }
                    Created::Already(video) => Stage::Already { video },
                };
                s.up = Some(u);
                if a.dialog.is_none() {
                    a.say("La vidéo est sur DDD : DDD > Envoyer vers DDD pour la suite.");
                }
            }),
            Stage::Double(t) => poll!(t, Stage::Double, |a: &mut App, c: Created| {
                if let (Some(s), Created::Video(v)) = (&mut a.ddd.send, c) {
                    s.video = Some(v);
                    s.stage = Stage::Ready;
                }
            }),
            Stage::Preview(t) => poll!(t, Stage::Preview, |a: &mut App, v: Preview| after(a, Stage::Agree(v))),
            // Rien ne doit tenir une copie du document d'avant pendant que les identifiants s'y rangent.
            Stage::Import(t) if self.editing.is_some() || self.drag.is_some() || matches!(self.dialog, Some(Dialog::Shift { .. })) => after(self, Stage::Import(t)),
            Stage::Import(t) => match t.poll() {
                Some(Ok((_, Ok(v)))) => {
                    self.graft(v);
                    then = Some(App::start_media);
                }
                // Peut-être arrivée : les marques restent, pour recevoir les identifiants au prochain essai.
                Some(Ok((true, Err(e)))) if !asks::refused(&e) => {
                    let text = format!("{} La détection est peut-être arrivée sur DDD. Enregistrez le document, puis réessayez d'ici demain : ses identifiants se retrouveront.", self.ddd_error(&e));
                    if self.ddd.send.as_ref().is_some_and(|s| s.doc == self.doc_number) {
                        self.dirty = true;
                    }
                    after(self, Stage::Failed { text, code: String::new() });
                }
                Some(Ok((lost, Err(e)))) => {
                    let (mut text, code) = (self.ddd_error(&e), e.code().to_string());
                    if lost {
                        text += " Les identifiants de la détection envoyée ne peuvent plus se retrouver.";
                    }
                    if let Some(v) = self.ddd.send.as_ref().and_then(|s| s.video) {
                        self.answered(v);
                    }
                    self.unmark();
                    after(self, Stage::Failed { text, code });
                }
                Some(Err(e)) => {
                    let text = self.ddd_error(&e);
                    after(self, Stage::Failed { text, code: String::new() });
                }
                None => after(self, Stage::Import(t)),
            },
            Stage::Media(t) => poll!(t, Stage::Media, |a: &mut App, _| after(a, Stage::Pause(Instant::now(), 0.0))),
            Stage::Follow(t) => poll!(t, Stage::Follow, |a: &mut App, v: VideoState| {
                let video = a.ddd.send.as_ref().and_then(|s| s.video).unwrap_or(0);
                // DDD a fini dès que le drapeau tombe : prête, ou pas aboutie.
                after(a, if !v.busy && v.status == "ready" {
                    Stage::Done(format!("La vidéo n° {video} est prête sur DDD."))
                } else if !v.busy {
                    let why = v.failure.map_or(String::new(), |d| format!(" : {d}"));
                    Stage::Failed { text: format!("La préparation des médias de la vidéo n° {video} n'a pas abouti sur DDD{why}"), code: MEDIA_FAILED.into() }
                } else {
                    Stage::Pause(Instant::now() + Duration::from_secs(if cfg!(test) { 0 } else { 5 }), v.progress)
                });
            }),
            Stage::Pause(at, n) if Instant::now() < at => after(self, Stage::Pause(at, n)),
            Stage::Pause(..) => {
                let video = self.ddd.send.as_ref().and_then(|s| s.video).unwrap_or(0);
                let t = self.task(move |s, p| api::video_state(&s.link(), p, video));
                after(self, Stage::Follow(t));
            }
            stage => after(self, stage),
        }
        if let Some(f) = then {
            f(self);
        }
    }

    pub fn ddd_send(&mut self, ui: &mut Ui, _next: &mut Option<Dialog>) -> Answer {
        ui.set_width(460.0);
        if !self.connected() {
            return self.ask_connection(ui);
        }
        let Some(s) = &mut self.ddd.send else { return Answer::Cancel };
        ui.strong(file_label(&s.media));
        let size = std::fs::metadata(&s.media).map_or(0, |m| m.len());
        let size = if size < 1_000_000_000 { format!("{} Mo", size.div_ceil(1_000_000)) } else { super::decimal(size as f64 / 1e9, 2) + " Go" };
        crate::views::note(ui, format!("{size}, {} phrases", self.doc.lines.len()));
        ui.add_space(6.0);
        let mut act: Option<fn(&mut App)> = None;
        let mut answer = Answer::None;
        let spin = |ui: &mut Ui, t: &str| {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t);
            });
        };
        match &s.stage {
            Stage::Projects(_) => spin(ui, "Lecture des projets…"),
            Stage::Choose(projects) if projects.is_empty() => {
                ui.label("Ce compte n'a aucun projet. Créez-en un sur le site de DDD.");
            }
            Stage::Choose(projects) => {
                let chosen = projects.iter().find(|p| Some(p.id) == s.project);
                ui.horizontal(|ui| {
                    ui.label("Projet :");
                    let mut pick = s.project;
                    egui::ComboBox::from_id_salt("ddd_project").width(300.0).selected_text(chosen.map_or("Choisissez…", |p| &p.name)).show_ui(ui, |ui| {
                        for p in projects {
                            ui.selectable_value(&mut pick, Some(p.id), &p.name);
                        }
                    });
                    s.project = pick;
                });
                ui.checkbox(&mut s.separate, "Séparer la voix et le fond");
                if !s.separate {
                    ui.colored_label(ui.visuals().warn_fg_color, "Sans séparation, l'export du site gardera la VO à 30 % sous les prises.");
                }
                ui.add_space(4.0);
                let video = if s.remux { "l'image et le son de la vidéo, avec son timecode pour seule métadonnée" } else { "la vidéo telle quelle, avec ses métadonnées (dont son timecode)" };
                crate::views::note(ui, format!("Partiront : {video}, sous un nom neutre ; puis la détection, sans chemin de cet ordinateur. La vidéo reste dans le projet jusqu'à ce que vous l'y supprimiez."));
                if s.remux {
                    let why = if s.attached { "Ce fichier porte une pièce jointe, que DDD refuse" } else { "DDD ne reçoit pas ce format" };
                    crate::views::note(ui, format!("{why} : l'image et le son sont d'abord remis en Matroska, sans perte. Il faut autant de place libre que la vidéo."));
                }
                if self.doc.export_id().is_some() {
                    crate::views::note(ui, "Cette détection a déjà été envoyée : une nouvelle vidéo sera créée.");
                }
                if let Some(text) = too_long(s) {
                    ui.colored_label(ui.visuals().warn_fg_color, text);
                }
                if ui.add_enabled(s.project.is_some(), egui::Button::new("Envoyer la vidéo")).clicked() {
                    act = Some(|a| a.start_upload(a.doc.export_id().is_some()));
                }
            }
            Stage::Upload(t) => {
                t.bar(ui);
                crate::views::note(ui, "Vous pouvez fermer cette boîte et continuer à travailler. Après une coupure, l'envoi reprend où il en était.");
                if ui.button("Interrompre").clicked() {
                    act = Some(|a| a.ddd.send = None);
                }
            }
            Stage::Already { video } => {
                ui.label(format!("Le projet a déjà cette vidéo (n° {video})."));
                let lines = s.projects.iter().flat_map(|p| &p.videos).find(|v| v.id == *video).and_then(|v| v.lines).unwrap_or(0);
                if lines > 0 {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("Elle a déjà {}. Seules celles de la préparation automatique peuvent être remplacées.", rythmeo_core::count(lines as usize, "réplique")));
                }
                // Au contrat 1, un document déjà envoyé ne peut pas renvoyer sa détection.
                if self.doc.export_id().is_none() && ui.button("Se servir de celle-là").clicked() {
                    act = Some(|a| {
                        if let Some(s) = &mut a.ddd.send {
                            if let Stage::Already { video } = s.stage {
                                s.video = Some(video);
                                s.stage = Stage::Ready;
                            }
                        }
                    });
                }
                if ui.button("Créer quand même une autre vidéo").clicked() {
                    act = Some(App::start_double);
                }
            }
            Stage::Double(_) => spin(ui, "Création de la vidéo…"),
            Stage::Ready => {
                ui.label(format!("La vidéo est sur DDD (n° {}). Il reste à envoyer la détection.", s.video.unwrap_or(0)));
                if ui.button("Préparer la détection").clicked() {
                    act = Some(App::start_preview);
                }
            }
            Stage::Preview(_) => spin(ui, "Aperçu…"),
            Stage::Agree(v) => {
                let erase = &v.erase;
                show_preview(ui, v);
                if *erase > 0 {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("Répliques de la préparation automatique du site qui seront effacées : {erase}."));
                }
                if ui.button(if *erase > 0 { "Effacer et envoyer la détection" } else { "Envoyer la détection" }).clicked() {
                    act = Some(|a| {
                        if let Some(Stage::Agree(v)) = a.ddd.send.as_ref().map(|s| &s.stage) {
                            let n = v.erase;
                            a.start_import(n);
                        }
                    });
                }
            }
            Stage::Import(_) => spin(ui, "Envoi de la détection…"),
            Stage::Media(_) => spin(ui, "Préparation des médias…"),
            Stage::Follow(_) | Stage::Pause(..) => {
                ui.label("La détection est sur DDD. Enregistrez le document pour garder son lien.");
                spin(ui, "DDD prépare les médias. Vous pouvez fermer cette boîte.");
            }
            Stage::Done(t) => {
                ui.label(t);
                if self.dirty {
                    ui.label("Enregistrez le document pour garder son lien avec DDD.");
                }
            }
            Stage::Failed { text, code } => {
                let (text, code) = (text.clone(), code.clone());
                let envoi = s.up.as_ref().is_some_and(|u| u.envoi.is_some() && matches!(u.created, Created::Already(_)));
                self.trouble(ui, &text);
                ui.horizontal(|ui| {
                    if code == "video_non_vide" {
                        if ui.button("Créer une autre vidéo").clicked() {
                            // Sans l'envoi d'origine, le fichier est renvoyé.
                            act = Some(if envoi { App::start_double } else { |a| a.start_upload(true) });
                        }
                    } else if ui.button(if code == MEDIA_FAILED { "Relancer la préparation" } else { "Réessayer" }).clicked() {
                        act = Some(App::retry_send);
                    }
                });
            }
        }
        if close_button(ui) == Answer::Cancel {
            answer = Answer::Cancel;
        }
        if let Some(f) = act {
            f(self);
        }
        answer
    }

    /// Reprend à la dernière étape faite.
    fn retry_send(&mut self) {
        match self.ddd.send.as_ref().map(|s| (s.sent, s.video, s.project)) {
            Some((true, ..)) => self.start_media(),
            Some((_, Some(_), _)) => if let Some(s) = &mut self.ddd.send { s.stage = Stage::Ready },
            Some((_, _, Some(_))) => self.start_upload(self.doc.export_id().is_some()),
            _ => {
                self.ddd.send = None;
                if let Err(e) = self.start_send() {
                    self.say(e);
                }
            }
        }
    }

    #[cfg(test)]
    pub fn ddd_send_reset(&mut self) {
        self.ddd.send = None;
    }

    /// Nouvel essai après un échec, pour les essais.
    #[cfg(test)]
    pub fn send_again(&mut self) {
        self.retry_send();
    }

    /// Étape en cours, pour les essais.
    #[cfg(test)]
    pub fn send_stage(&self) -> String {
        match self.ddd.send.as_ref().map(|s| &s.stage) {
            None => "".into(),
            Some(Stage::Choose(p)) => format!("choix {}", p.len()),
            Some(Stage::Already { video }) => format!("deja {video}"),
            Some(Stage::Ready) => "prete".into(),
            Some(Stage::Agree(v)) => format!("accord {}", v.erase),
            Some(Stage::Done(t)) => t.clone(),
            Some(Stage::Failed { text, .. }) => format!("echec {text}"),
            Some(_) => "en cours".into(),
        }
    }

    /// L'avertissement montré avant l'envoi, pour les essais.
    #[cfg(test)]
    pub fn send_warning(&self) -> Option<String> {
        too_long(self.ddd.send.as_ref()?)
    }

    /// Le geste de la personne à l'étape en cours.
    #[cfg(test)]
    pub fn send_next(&mut self, project: u64) {
        match self.ddd.send.as_ref().map(|s| &s.stage) {
            Some(Stage::Choose(_)) => {
                self.ddd.send.as_mut().unwrap().project = Some(project);
                self.start_upload(self.doc.export_id().is_some());
            }
            Some(Stage::Already { .. }) => self.start_double(),
            Some(Stage::Ready) => self.start_preview(),
            Some(Stage::Agree(v)) => {
                let n = v.erase;
                self.start_import(n);
            }
            _ => {}
        }
    }

    #[cfg(test)]
    pub fn sent_links() -> Vec<(u64, Option<String>)> {
        links().into_iter().map(|l| (l.video, l.export)).collect()
    }
}

/// Ce que DDD fera de la détection.
fn show_preview(ui: &mut Ui, v: &Preview) {
    ui.label(format!("DDD créera : {}.", v.counts.iter().map(|(n, x)| format!("{x} {n}")).collect::<Vec<_>>().join(", ")));
    if v.reused > 0 {
        ui.label(format!("DDD reprendra {} déjà dans le projet.", rythmeo_core::count(v.reused as usize, "rôle")));
    }
    if v.removed > 0 && v.removed != v.erase {
        ui.colored_label(ui.visuals().warn_fg_color, format!("DDD supprimera {}.", rythmeo_core::count(v.removed as usize, "réplique")));
    }
    if let Some(f) = v.fps {
        let f = if f.fract() == 0.0 { format!("{f}") } else { super::decimal(f, 3) };
        ui.label(format!("Cadence : {f} i/s{}{}", if v.drop { " drop-frame" } else { "" }, if v.guessed { ", devinée" } else { "" }));
    }
    let known = |t: &Option<String>| t.clone().unwrap_or_else(|| "inconnu".into());
    if v.tc_differs {
        ui.colored_label(ui.visuals().warn_fg_color, format!("Les TC de départ diffèrent : {} dans le DetX, {} dans la vidéo.", known(&v.tc_detx), known(&v.tc_video)));
    } else if let Some(t) = &v.tc_adopted {
        ui.label(format!("La vidéo prendra le TC de départ du DetX : {t}."));
    }
    if !v.losses.is_empty() {
        let list: Vec<String> = v.losses.iter().map(|(code, n)| format!("{n} {}", loss(code))).collect();
        ui.colored_label(ui.visuals().warn_fg_color, format!("DDD laissera de côté : {}.", list.join(", ")));
    }
}

fn loss(code: &str) -> String {
    match code {
        "phrases_hors_video" => "phrase(s) hors de la vidéo".into(),
        "phrases_ouvertes" => "phrase(s) non terminée(s)".into(),
        "signes_sans_equivalent" => "signe(s) sans équivalent".into(),
        "ancres" => "ancre(s)".into(),
        "boucles_hors_video" => "boucle(s) hors de la vidéo".into(),
        "plans_hors_video" => "plan(s) hors de la vidéo".into(),
        c => c.replace('_', " "),
    }
}

/// Retire les restes d'un remux interrompu.
pub fn clean_up() {
    for e in std::fs::read_dir(ddd_cache().join("remux")).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d > Duration::from_secs(7 * 24 * 3600));
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}
