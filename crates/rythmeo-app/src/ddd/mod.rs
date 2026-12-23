//! Liaison facultative avec DDD. Rien ne part sans que la personne l'ait demandé.

mod account;
mod send;
mod takes;
mod works;

pub use account::AccountForm;
pub use send::clean_up;
pub use takes::Note;
#[cfg(test)]
pub use takes::Row;

use crate::app::App;
use crate::command::Cmd;
use crate::dialogs::Dialog;
use crate::settings::ddd_cache;
use eframe::egui::{self, Ui};
use rythmeo_ddd::api::Site;
use rythmeo_ddd::{vault, Error, Origin, Progress, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

/// Travail de fond. L'abandonner l'interrompt.
pub struct Task<T> {
    rx: Receiver<Result<T>>,
    pub progress: Arc<Progress>,
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.progress.stop.store(true, Relaxed);
    }
}

impl<T> Task<T> {
    fn poll(&self) -> Option<Result<T>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(Error::Invalid("Arrêt inattendu.".into()))),
        }
    }

    fn bar(&self, ui: &mut Ui) {
        bar(ui, &self.progress);
    }
}

fn bar(ui: &mut Ui, p: &Progress) {
    let bar = egui::ProgressBar::new(p.fraction()).text(p.label());
    ui.add(if p.total.load(Relaxed) > 0 { bar } else { bar.animate(true) });
    let note = p.note();
    if !note.is_empty() {
        crate::views::note(ui, note);
    }
}

/// Site ouvert, avec l'adresse et le proxy pour lesquels il l'est.
type Open = Arc<Mutex<Option<((String, String), Arc<Site>)>>>;

#[derive(Default)]
pub struct Ddd {
    site: Open,
    account: account::State,
    send: Option<send::Send>,
    works: works::State,
    takes: takes::State,
    /// Messages d'erreur auxquels répond la page des tarifs, d'après le code et les en-têtes de DDD.
    priced: std::collections::HashSet<String>,
}

impl Ddd {
    /// Vrai si l'affichage doit suivre un travail de fond.
    pub fn busy(&self) -> bool {
        self.account.busy() || self.send.as_ref().is_some_and(|s| s.busy()) || self.works.busy() || self.takes.busy()
    }

    /// Les prises affichées changent : leurs analyses en attente n'ont plus lieu d'être.
    pub fn forget_takes(&mut self) {
        self.takes = Default::default();
    }
}

fn site_of(open: &Open, address: &str, proxy: &str) -> Result<Arc<Site>> {
    let key = (address.to_string(), proxy.to_string());
    let mut g = open.lock().unwrap();
    if let Some((_, s)) = g.as_ref().filter(|s| s.0 == key) {
        return Ok(s.clone());
    }
    let origin = Origin::parse(address)?;
    // Les essais ne touchent pas au trousseau de l'ordinateur.
    let vault = if cfg!(test) { Box::new(vault::Memory::default()) } else { vault::open(&origin) };
    let mut s = Site::open(origin, &ddd_cache(), env!("CARGO_PKG_VERSION"), Some(proxy), vault)?;
    if cfg!(test) {
        s.pause = std::time::Duration::from_millis(5);
    }
    let s = Arc::new(s);
    *g = Some((key, s.clone()));
    Ok(s)
}

/// Son écouté quand le film a des pistes séparées.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Heard {
    #[default]
    Film,
    Voice,
    Background,
    Both,
}

impl Heard {
    pub const ALL: [Heard; 4] = [Heard::Film, Heard::Voice, Heard::Background, Heard::Both];
    pub fn label(self) -> &'static str {
        match self {
            Heard::Film => "Son du film",
            Heard::Voice => "Voix seules",
            Heard::Background => "Fond seul",
            Heard::Both => "Voix et fond mêlés",
        }
    }
    pub fn short(self) -> &'static str {
        match self {
            Heard::Film => "VO",
            Heard::Voice => "voix",
            Heard::Background => "fond",
            Heard::Both => "voix + fond",
        }
    }
}

/// Pistes séparées du film ouvert.
#[derive(Debug, Clone, PartialEq)]
pub struct Stems {
    pub voice: PathBuf,
    pub rest: PathBuf,
    /// Entre le début du document et celui des pistes, en secondes.
    pub offset: f64,
    /// Volumes du mélange : voix, fond.
    pub gains: [f32; 2],
}

impl App {
    fn connected(&self) -> bool {
        !self.settings.ddd_account.is_empty()
    }

    /// Lance un travail de fond sur le site.
    fn task<T: std::marker::Send + 'static>(&self, f: impl FnOnce(&Site, &Progress) -> Result<T> + std::marker::Send + 'static) -> Task<T> {
        let (tx, rx) = channel();
        let progress = Arc::new(Progress::default());
        let (p, open) = (progress.clone(), self.ddd.site.clone());
        let (address, proxy) = (self.settings.ddd_site().to_string(), self.settings.ddd_proxy.clone());
        std::thread::spawn(move || {
            let _ = tx.send(site_of(&open, &address, &proxy).and_then(|s| f(&s, &p)));
        });
        Task { rx, progress }
    }

    /// Texte d'une erreur. Une session finie est oubliée ici aussi.
    fn ddd_error(&mut self, e: &Error) -> String {
        if matches!(e, Error::Disconnected) {
            self.settings.ddd_account.clear();
            self.settings.save();
            return "La session DDD est finie. Connectez-vous de nouveau.".into();
        }
        let text = e.advice();
        if e.wants_plan() {
            self.ddd.priced.insert(text.clone());
        }
        text
    }

    pub fn ddd_tick(&mut self, ctx: &egui::Context) {
        self.account_tick();
        self.send_tick();
        self.works_tick();
        self.takes_tick(ctx);
    }

    pub fn ddd_dialog_closed(&mut self, d: &Dialog) {
        match d {
            Dialog::DddAccount(_) => self.account_closed(),
            Dialog::DddSend => self.send_closed(),
            _ => {}
        }
    }

    /// Travaux en cours, dans la barre d'état.
    pub fn ddd_badge(&self, ui: &mut Ui, cmds: &mut Vec<Cmd>) {
        let mut badge = |p: &Progress, cmd: Cmd| {
            let percent = if p.total.load(Relaxed) > 0 { format!(" {} %", (p.fraction() * 100.0) as u32) } else { String::new() };
            if ui.small_button(format!("DDD : {}{percent}", p.label())).clicked() {
                cmds.push(cmd);
            }
        };
        if let Some(p) = self.ddd.send.as_ref().and_then(|s| s.progress()) {
            badge(p, Cmd::DddSend);
        }
        if let Some(p) = self.ddd.works.progress() {
            badge(p, Cmd::DddWorks);
        }
    }

    // ---- Écoute des pistes séparées ------------------------------------------

    pub fn heard_now(&self) -> Heard {
        if self.stems.is_some() { self.heard } else { Heard::Film }
    }

    pub fn hear(&mut self, h: Heard) {
        self.heard = h;
        self.vi = false;
        let rate = self.transport.rate;
        if rate != 0.0 {
            self.play(rate);
        }
    }

    /// Sons du film à lire ensemble à partir de l'instant `t`.
    pub fn film_inputs(&self, film: Option<(PathBuf, usize, f64)>, t: f64) -> Vec<rythmeo_media::audio::Input> {
        let Some((path, track, offset)) = film else { return Vec::new() };
        let input = |path, track, gain| rythmeo_media::audio::Input { path, track, start: t + offset, gain };
        match &self.stems {
            Some(s) if self.heard == Heard::Both && path == s.voice => vec![input(path, track, s.gains[0]), input(s.rest.clone(), 0, s.gains[1])],
            _ => vec![input(path, track, 1.0)],
        }
    }

    /// Cherche les résultats déjà reçus pour le film ouvert.
    pub fn refresh_stems(&mut self) {
        let found = self.found_results().unwrap_or_default();
        let offset = |origin: f64| self.film_trim().map_or(0.0, |t| t - origin);
        let stems = found.stems.clone().map(|(voice, rest, origin)| Stems { voice, rest, offset: offset(origin), gains: [1.0, 1.0] });
        if stems.as_ref().map(|s| &s.voice) != self.stems.as_ref().map(|s| &s.voice) {
            self.heard = Heard::Film;
            self.stems = stems;
        }
        self.ddd.works.found = found;
    }

    /// Retard de l'image sur le son du fichier lu, pour un film lu tel quel ; une copie de travail est déjà rognée.
    fn film_trim(&self) -> Option<f64> {
        self.video.as_ref().filter(|v| v.source == v.path).map(|v| v.info.video_start)
    }

    fn found_results(&self) -> Option<rythmeo_ddd::works::Found> {
        let v = self.video.as_ref()?;
        let origin = Origin::parse(self.settings.ddd_site()).ok()?;
        let cache = ddd_cache();
        let dir = rythmeo_ddd::works::folder(&cache.join(origin.file_name()), &cache, &v.source, self.audio_track)?;
        Some(rythmeo_ddd::works::Found::read(&dir))
    }
}

fn media_error(e: String, p: &Progress) -> Error {
    match p.check() {
        Err(e) => e,
        Ok(()) => Error::Invalid(e),
    }
}

/// Suivi d'une conversion FFmpeg.
fn step(p: &Progress, total: f64) -> impl Fn(f64) -> bool + '_ {
    p.total.store((total * 1000.0) as u64, Relaxed);
    move |s| {
        p.done.store((s * 1000.0) as u64, Relaxed);
        p.check().is_ok()
    }
}

fn decimal(x: f64, digits: usize) -> String {
    format!("{x:.digits$}").replace('.', ",")
}

fn file_label(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}
