//! État de l'application, exécution des commandes, boucle principale.

use crate::command::{self, Cmd};
use crate::ddd::Heard;
use crate::typing::Editing;
use crate::dialogs::{Dialog, RoleThen};
use crate::settings::Settings;
use crate::transport::Transport;
use crate::{files, native, rythmo, updates};
use rythmeo_core::{edit::History, search::Query, Document, Line, SignKind, TRACKS};
use rythmeo_media::{audio::AudioOut, shots, source, video::VideoPlayer, wave::Wave};
use rythmeo_ddd::works::Passage;
use eframe::egui::{self, Event, Key, ViewportCommand};
use std::collections::HashSet;
use crate::monitors::{self, Monitor};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Touche maintenue : réaction en cours d'enregistrement ou vitesse temporaire.
pub struct Hold {
    key: Key,
    /// Piste et début de la réaction ; `None` pour une vitesse.
    line: Option<(u8, i64)>,
}

/// Écran comédien ouvert.
pub struct Actor {
    /// Écran visé ; `None` pour une simple fenêtre.
    pub monitor: Option<Monitor>,
    /// Images affichées depuis l'ouverture : le plein écran attend que la fenêtre soit en place.
    pub shown: u32,
}

/// Suite d'un travail fait hors de la fenêtre.
pub type Finish = Box<dyn FnOnce(&mut App) + Send>;

pub struct App {
    pub doc: Document,
    pub history: History,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub settings: Settings,
    pub video: Option<VideoPlayer>,
    pub audio: Option<AudioOut>,
    /// Dernière réouverture de la sortie audio en pleine lecture.
    sound_retry: Option<Instant>,
    /// Vrai une fois l'absence de son signalée.
    sound_said: bool,
    /// Sortie qui n'a pas répondu : quand, et le réglage d'alors. On lit sans son en attendant.
    sound_dead: Option<(Instant, Option<String>)>,
    /// Réglages de l'ordinateur, relus de temps en temps, et son mode sombre.
    system: (Instant, native::Prefs),
    system_dark: bool,
    pub speller: std::cell::RefCell<native::Speller>,
    pub voice: native::Voice,
    /// Commande choisie dans une boîte, à lancer une fois celle-ci fermée.
    pub chosen: Option<Cmd>,
    /// Dernier fichier enregistré ou exporté.
    pub last_file: Option<PathBuf>,
    /// Fichier que le dernier message propose d'ouvrir.
    pub to_open: Option<PathBuf>,
    /// Écran gardé allumé, et long travail en cours.
    awake: bool,
    working: bool,
    pub audio_file: Option<PathBuf>,
    pub audio_ref: Option<f64>,
    /// Vrai : on écoute le fichier audio associé (VI) ; faux : le son de la vidéo (VO).
    pub vi: bool,
    pub muted: bool,
    pub transport: Transport,
    pub track: u8,
    pub editing: Option<Editing>,
    pub dialog: Option<Dialog>,
    pub query: Query,
    pub replacement: String,
    pub show_text: bool,
    pub show_grid: bool,
    pub fullscreen: bool,
    pub deinterlace: bool,
    pub control_screen: bool,
    pub actor: Option<Actor>,
    /// Page web ouverte aux tablettes du réseau local.
    pub remote: Option<crate::remote::Server>,
    pub update_check: Option<updates::Check>,
    /// Demander si les mises à jour doivent être cherchées.
    pub ask_updates: bool,
    /// Nouvelle version trouvée, pas encore proposée.
    pub update_found: Option<updates::Release>,
    /// Rôle mis en avant pour le comédien.
    pub actor_role: Option<String>,
    pub shot_job: Option<shots::Job>,
    /// Copie de travail en préparation.
    pub proxy_job: Option<source::Job>,
    pub audio_track: usize,
    /// Média en cours d'examen : chemin, adoption, résultat attendu.
    pub opening_media: Option<(PathBuf, bool, std::sync::mpsc::Receiver<source::Media>)>,
    pub wave: Option<Wave>,
    /// Des phrases seront proposées quand `wave` sera complète.
    pub finding: bool,
    /// Passage lu en boucle (images).
    pub repeat: Option<(i64, i64)>,
    /// Image où une réécoute s'arrête.
    play_until: Option<i64>,
    /// Où ramener la tête à la fin d'une courte écoute.
    back_to: Option<i64>,
    /// Phrases montrées dans le script.
    pub script_filter: crate::views::ScriptFilter,
    /// Texte que les phrases montrées contiennent.
    pub script_text: String,
    /// Phrases choisies ensemble dans la liste : piste et début.
    pub picked: HashSet<(u8, i64)>,
    /// Dernière phrase choisie, d'où part Maj + clic.
    pub pick_from: Option<(u8, i64)>,
    /// Travaux menés hors de la fenêtre : ce qu'il restera à faire de leur résultat (voir `later`).
    pub waiting: Vec<std::sync::mpsc::Receiver<Finish>>,
    /// Change à chaque média demandé : une copie examinée trop tard ne remplace pas la vidéo suivante.
    pub media_turn: u64,
    pub textures: [Option<(i64, egui::TextureHandle)>; 3],
    pub last_autosave: Instant,
    /// Quand écrire les réglages changés à la molette.
    pub settings_due: Option<Instant>,
    /// Phrase copiée ou coupée, document d'où elle vient et envoi à DDD de celui-ci.
    pub clip: Option<(Line, u64, Option<String>)>,
    /// Change à chaque document ouvert.
    pub doc_number: u64,
    pub drag: Option<(usize, usize, Document)>,
    /// Phrase déplacée entière : (phrase, début d'origine, document avant).
    drag_line: Option<(usize, i64, Document)>,
    /// Fichiers récents présents, vérifiés il y a peu : (quand, liste vérifiée, présents).
    pub recent_seen: std::cell::RefCell<Option<(Instant, Vec<PathBuf>, Vec<bool>)>>,
    status: (String, Instant),
    /// Derniers messages, du plus ancien au plus récent.
    pub messages: std::collections::VecDeque<String>,
    /// Station audio suivie.
    pub chase: Option<crate::sync::Chase>,
    /// Nouveau montage en cours de comparaison.
    pub recut: Option<Recut>,
    pub(crate) keys: Vec<Event>,
    key_repeat: bool,
    last_key: Option<Key>,
    /// Maj était tenue à la dernière touche.
    shifted: bool,
    /// Touches enfoncées : egui ne calcule la répétition qu'après notre interception.
    down: HashSet<Key>,
    hold: Option<Hold>,
    pub last_role: Option<String>,
    /// Fichier à ouvrir une fois la fenêtre visible.
    pending: Option<(u8, PathBuf)>,
    /// Résultat de la recherche de FFmpeg, faite en arrière-plan.
    pub ffmpeg: Option<std::sync::mpsc::Receiver<bool>>,
    /// Diagnostic : images affichées depuis l'instant noté (`RYTHMEO_FPS`).
    fps_count: Option<(Instant, u32, u32)>,
    quitting: bool,
    title: String,
    pub rec: crate::rec::Rec,
    pub ddd: crate::ddd::Ddd,
    /// Pistes séparées du film, s'il y en a, et ce qu'on en écoute.
    pub stems: Option<crate::ddd::Stems>,
    pub heard: crate::ddd::Heard,
}

/// Le mot désigné par une faute.
pub fn word(text: &str, m: native::Miss) -> String {
    text.chars().skip(m.from).take(m.to - m.from).collect()
}

/// Comparaison de deux montages : leurs sons, puis les scènes retrouvées.
pub struct Recut {
    path: PathBuf,
    waves: Option<(Wave, Wave)>,
    found: Option<std::sync::mpsc::Receiver<Vec<rythmeo_media::conform::Scene>>>,
}

/// Fichier à ouvrir au lancement : celui qu'on donne, sinon le dernier projet si on l'a demandé et qu'il existe encore.
pub fn start_file(file: Option<PathBuf>, s: &Settings) -> Option<PathBuf> {
    file.or_else(|| s.recent.first().filter(|p| s.reopen_last && p.is_file()).cloned())
}

impl App {
    pub fn new(cc: &eframe::CreationContext, file: Option<PathBuf>) -> Self {
        let settings = Settings::load();
        command::use_keys(&settings.keys);
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        #[cfg(target_os = "macos")]
        crate::mac::attach(&cc.egui_ctx);
        let mut app = App {
            doc: Document::new(),
            history: History::default(),
            path: None,
            dirty: false,
            video: None,
            audio: None,
            sound_retry: None,
            sound_said: false,
            sound_dead: None,
            system: (Instant::now(), native::prefs()),
            system_dark: settings.dark,
            speller: Default::default(),
            voice: Default::default(),
            chosen: None,
            last_file: None,
            to_open: None,
            script_text: String::new(),
            picked: Default::default(),
            pick_from: None,
            awake: false,
            working: false,
            audio_file: None,
            audio_ref: None,
            vi: false,
            muted: false,
            transport: Transport::new(),
            track: 0,
            editing: None,
            dialog: None,
            query: Query::default(),
            replacement: String::new(),
            show_text: true,
            show_grid: true,
            fullscreen: false,
            deinterlace: false,
            control_screen: settings.control_screen_at_start,
            // Écran débranché : rien ne s'ouvre, plutôt que de couvrir l'écran principal.
            actor: settings.actor_at_start.and_then(|n| monitors::list().get(n).copied()).map(|m| Actor { monitor: Some(m), shown: 0 }),
            actor_role: None,
            remote: None,
            update_check: None,
            update_found: None,
            ask_updates: false,
            shot_job: None,
            proxy_job: None,
            audio_track: 0,
            opening_media: None,
            wave: None,
            finding: false,
            repeat: None,
            play_until: None,
            back_to: None,
            script_filter: Default::default(),
            waiting: Vec::new(),
            media_turn: 0,
            textures: [None, None, None],
            last_autosave: Instant::now(),
            settings_due: None,
            clip: None,
            doc_number: 0,
            drag: None,
            drag_line: None,
            recent_seen: Default::default(),
            status: (String::new(), Instant::now()),
            messages: Default::default(),
            chase: None,
            recut: None,
            keys: Vec::new(),
            key_repeat: false,
            last_key: None,
            shifted: false,
            down: HashSet::new(),
            hold: None,
            last_role: None,
            pending: start_file(file, &settings).map(|f| (0, f)),
            ffmpeg: None,
            fps_count: std::env::var_os("RYTHMEO_FPS").map(|_| (Instant::now(), 0, 0)),
            quitting: false,
            title: String::new(),
            rec: crate::rec::Rec::new(),
            ddd: Default::default(),
            stems: None,
            heard: Default::default(),
            settings,
        };
        // La sortie son s'ouvre à la première lecture, pas au lancement : sur Mac, une carte son
        // qui a aussi une entrée fait demander l'accès au micro, et bloquerait le démarrage.
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(rythmeo_media::available());
            ctx.request_repaint();
        });
        app.ffmpeg = Some(rx);
        source::clean_cache(&crate::settings::proxy_dir(), Duration::from_secs(60 * 24 * 3600));
        updates::clean_up();
        crate::ddd::clean_up();
        // Les essais n'interrogent jamais le réseau.
        let quiet = cfg!(test) || std::env::var_os("RYTHMEO_DATA").is_some();
        let quiet = quiet || crate::package::from_store();
        app.ask_updates = !quiet && !app.settings.updates_asked;
        if app.settings.check_updates && app.settings.updates_asked && !quiet && updates::due(app.settings.last_update_check, updates::now()) {
            app.search_update(&cc.egui_ctx, false);
        }
        app
    }

    pub fn opening(&self) -> bool {
        self.pending.is_some() || self.opening_media.is_some() || !self.waiting.is_empty()
    }

    /// Fait `work` hors de la fenêtre, puis `then` avec son résultat : lire un média peut prendre du temps.
    pub fn later<T: Send + 'static>(&mut self, work: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut App, T) + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel::<Finish>();
        std::thread::spawn(move || {
            let r = work();
            let _ = tx.send(Box::new(move |app| then(app, r)));
        });
        self.waiting.push(rx);
    }

    /// Un résultat à la fois, et jamais par-dessus une boîte ouverte ni pendant une prise.
    fn poll_waiting(&mut self) {
        use std::sync::mpsc::TryRecvError::*;
        if self.dialog.is_some() || self.rec.busy() {
            return;
        }
        for i in 0..self.waiting.len() {
            match self.waiting[i].try_recv() {
                Err(Empty) => {}
                Err(Disconnected) => {
                    self.waiting.remove(i);
                    return;
                }
                Ok(then) => {
                    self.waiting.remove(i);
                    return then(self);
                }
            }
        }
    }

    pub fn say(&mut self, s: impl Into<String>) {
        self.status = (s.into(), Instant::now());
        self.to_open = None;
        if self.messages.back() != Some(&self.status.0) {
            self.messages.push_back(self.status.0.clone());
        }
        if self.messages.len() > 30 {
            self.messages.pop_front();
        }
    }
    pub fn status(&self) -> &str {
        &self.status.0
    }
    /// Un message lu, ou resté six secondes, s'efface au geste suivant : jamais sans que personne l'ait vu.
    fn clear_status(&mut self, ctx: &egui::Context) {
        let gesture = !self.keys.is_empty() || ctx.input(|i| i.pointer.any_pressed());
        if gesture && self.status.1.elapsed() >= Duration::from_secs(6) {
            self.status.0.clear();
        }
    }
    #[cfg(test)]
    pub fn age_status(&mut self, by: Duration) {
        self.status.1 -= by;
    }

    fn pick_recut(&mut self) {
        if self.doc.lines.is_empty() || self.video.is_none() {
            return self.say("Ouvrez d'abord le projet et sa vidéo actuelle.");
        }
        if let Some(p) = files::pick_video(self.media_dir()) {
            self.start_recut(&p);
        }
    }

    /// Compare le son de la vidéo actuelle à celui de `path`.
    pub fn start_recut(&mut self, path: &std::path::Path) {
        let Some(old) = self.video.as_ref().map(|v| v.path.clone()) else { return };
        match Wave::start(&old, 0).and_then(|a| Ok((a, Wave::start(path, 0)?))) {
            Ok(waves) => {
                self.say("Comparaison des deux montages…");
                self.recut = Some(Recut { path: path.to_path_buf(), waves: Some(waves), found: None });
            }
            Err(e) => self.say(e),
        }
    }

    fn poll_recut(&mut self) {
        let Some(mut r) = self.recut.take() else { return };
        if r.waves.as_ref().is_some_and(|(a, b)| a.done() && b.done()) {
            let (a, b) = r.waves.take().map(|(a, b)| (a.peaks(), b.peaks())).unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(rythmeo_media::conform::scenes(&a, &b));
            });
            r.found = Some(rx);
        }
        match r.found.as_ref().and_then(|rx| rx.try_recv().ok()) {
            None => self.recut = Some(r),
            Some(s) if s.is_empty() => self.say("Aucune scène commune n'a été trouvée : les deux vidéos ont-elles le même son ?"),
            Some(s) => {
                let at = |t: f64| self.doc.header.timestamp + (t * self.doc.rate.real_fps()).round() as i64;
                let scenes: Vec<(i64, i64, i64)> = s.iter().map(|s| (at(s.from), at(s.to), at(s.at))).collect();
                let (gone, check) = self.doc.clone().conform(&scenes);
                self.status.0.clear();
                self.open_dialog_window(Dialog::Conform { path: r.path, scenes, gone, check });
            }
        }
    }

    /// Ce qu'un lecteur d'écran dit de la bande.
    pub fn band_speech(&self) -> String {
        let mut t = format!("Bande, piste {}, {}. ", self.track + 1, self.doc.rate.format(self.transport.frame()));
        let Some(l) = self.current_line().map(|i| &self.doc.lines[i]) else { return t + "Aucune phrase ici." };
        t += &format!("{} : {}", self.doc.role_of(l).map_or("Sans rôle", |r| &r.name), if l.text.is_empty() { "sans texte" } else { &l.text }).replace('\n', " ");
        for (what, s) in [("VO", &l.vo), ("Note", &l.note)] {
            if !s.is_empty() {
                t += &format!(". {what} : {s}");
            }
        }
        if l.is_open() {
            t += ". Phrase sans fin";
        }
        t
    }

    /// Première et dernière image du film, ou du travail s'il va plus loin.
    pub fn film_range(&self) -> (i64, i64) {
        let from = self.doc.header.timestamp;
        let video = self.video.as_ref().map_or(0, |v| self.doc.rate.from_video_index(v.info.frames, v.info.fps()));
        let sound = self.wave.as_ref().map_or(0.0, |w| w.len() as f64 / rythmeo_media::wave::RATE as f64 * self.doc.rate.real_fps());
        let to = (from + video.max(sound as i64)).max(self.doc.end()).max(from + 10 * self.doc.rate.fps as i64);
        (from, to)
    }

    /// Rien d'ouvert ni de commencé : l'accueil prend la place de l'image.
    pub fn blank(&self) -> bool {
        self.video.is_none() && self.audio_file.is_none() && self.path.is_none() && !self.opening() && !self.rec.busy() && self.rec.takes.is_empty()
            && self.doc.lines.is_empty() && self.doc.loops.is_empty() && self.doc.shots.is_empty()
    }

    /// Modifie le document avec historique ; en cas d'erreur, rien ne change.
    pub fn edit<T>(&mut self, f: impl FnOnce(&mut Document) -> Result<T, String>) -> Option<T> {
        self.leave_edit();
        let before = self.doc.clone();
        match f(&mut self.doc) {
            Ok(v) => {
                if self.doc != before {
                    self.follow_lines(&before);
                    self.history.push(before);
                    self.dirty = true;
                }
                Some(v)
            }
            Err(e) => {
                self.doc = before;
                self.say(e);
                None
            }
        }
    }

    // ---- Lecture -----------------------------------------------------------

    pub fn fps(&self) -> f64 {
        self.doc.rate.real_fps()
    }

    /// Sombre ou clair, tel qu'affiché.
    pub fn dark(&self) -> bool {
        if self.settings.dark_auto { self.system_dark } else { self.settings.dark }
    }

    /// Contraste renforcé, par le réglage de Rythmeo ou celui de l'ordinateur.
    pub fn contrast(&self) -> bool {
        self.settings.contrast || (self.settings.follow_system && self.system.1.contrast)
    }

    /// Allure de la bande ; le contraste renforcé garde le fond prévu pour lui.
    pub fn band_style(&self) -> rythmo::Style {
        let s = self.settings.band.safe();
        if self.contrast() { rythmo::Style { back: None, ..s } } else { s }
    }

    /// Animations réduites sur l'ordinateur.
    pub fn still(&self) -> bool {
        self.settings.follow_system && self.system.1.still
    }

    /// Met l'apparence à jour d'après les réglages de Rythmeo et de l'ordinateur.
    fn dress(&mut self, ctx: &egui::Context) {
        if self.system.0.elapsed() > Duration::from_secs(2) {
            self.system = (Instant::now(), native::prefs());
        }
        let known = self.system.1.dark.or(ctx.system_theme().map(|t| t == egui::Theme::Dark));
        self.system_dark = known.unwrap_or(self.settings.dark);
        let mut v = crate::views::visuals(self.dark(), self.contrast());
        let still = self.still();
        v.text_cursor.blink = !still;
        ctx.set_visuals(v);
        let time = if still { 0.0 } else { egui::Style::default().animation_time };
        if ctx.style().animation_time != time {
            ctx.all_styles_mut(|s| {
                s.animation_time = time;
                s.scroll_animation = if still { egui::style::ScrollAnimation::none() } else { Default::default() };
            });
        }
        let text = if self.settings.follow_system { self.system.1.text } else { 1.0 };
        let zoom = (self.settings.ui_scale * text).clamp(1.0, 2.5);
        if ctx.zoom_factor() != zoom {
            ctx.set_zoom_factor(zoom);
        }
    }

    /// Écran allumé pendant la lecture, et signe de la barre des tâches à la fin d'un long travail.
    fn attend(&mut self, ctx: &egui::Context) {
        let awake = self.transport.playing() || self.rec.busy() || self.chase.is_some();
        if awake != self.awake {
            self.awake = awake;
            native::awake(awake);
        }
        let working = self.shot_job.is_some() || self.proxy_job.is_some() || self.recut.is_some() || self.rec.job.is_some();
        if self.working && !working && ctx.input(|i| i.viewport().focused == Some(false)) {
            ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
        self.working = working;
        if let Some(e) = self.voice.error() {
            self.say(e);
        }
    }

    /// Mots de la phrase inconnus du correcteur ; les noms des rôles sont admis.
    pub fn misses(&self, line: usize) -> Vec<native::Miss> {
        let Some(l) = self.doc.lines.get(line).filter(|l| self.settings.spell && !l.reac && !l.text.trim().is_empty()) else { return Vec::new() };
        let mut s = self.speller.borrow_mut();
        s.set_lang(&self.settings.ttal_lang);
        let Some(found) = s.check(&l.text.replace('\n', " ")) else { return Vec::new() };
        found.iter().filter(|m| {
            let w = word(&l.text, **m).to_lowercase();
            !self.doc.roles.iter().any(|r| r.name.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|n| n == w))
        }).copied().collect()
    }

    /// Mots inconnus de tout le document, pour la vérification.
    fn spelling(&mut self) -> Vec<rythmeo_core::verify::Problem> {
        if !self.settings.spell {
            return Vec::new();
        }
        let texts: Vec<String> = self.doc.lines.iter().filter(|l| !l.reac).map(|l| l.text.replace('\n', " ")).collect();
        let s = self.speller.get_mut();
        s.set_lang(&self.settings.ttal_lang);
        let (all, missing) = (s.wait(&texts, Duration::from_millis(1500)), s.missing);
        if !all && !missing {
            self.say("Orthographe encore en cours de lecture : relancez la vérification dans un instant.");
        }
        self.doc.lines.iter().enumerate().flat_map(|(i, l)| self.misses(i).into_iter().map(move |m| rythmeo_core::verify::Problem {
            line: Some(i), frame: l.start(), kind: rythmeo_core::verify::Kind::Unknown(word(&l.text, m)),
        })).collect()
    }

    /// Lit un texte à voix haute, ou se tait s'il est déjà en train d'être lu.
    fn speak(&mut self, vo: bool) {
        let Some(l) = self.current_line().map(|i| &self.doc.lines[i]) else { return self.say("Aucune phrase à cet endroit.") };
        let (text, lang) = if vo { (rythmeo_core::clean(&l.vo), &self.settings.ttal_original) } else { (l.clean_text(), &self.settings.ttal_lang) };
        if text.is_empty() {
            return self.say(if vo { "Cette phrase n'a pas de texte VO." } else { "Cette phrase n'a pas de texte." });
        }
        let lang = lang.clone();
        if self.transport.playing() {
            self.stop();
        }
        let output = self.settings.output_name.clone();
        self.voice.say(&text, &lang, output.as_deref());
    }

    /// Rouvre la sortie audio si elle s'est arrêtée, ou si l'ordinateur en a changé.
    pub fn check_sound(&mut self) {
        let before = self.audio.is_some();
        if self.audio.as_ref().is_some_and(|a| !a.lost() && !a.moved(self.settings.output_name.as_deref())) {
            return;
        }
        self.audio = None;
        if self.sound_dead.as_ref().is_some_and(|(t, n)| t.elapsed() < Duration::from_secs(30) && *n == self.settings.output_name) {
            return;
        }
        self.sound_dead = None;
        match AudioOut::open(self.settings.output_name.as_deref()) {
            Ok(a) => {
                self.audio = Some(a);
                self.apply_volume();
            }
            // Sans carte son depuis le début : dit une seule fois.
            Err(e) if before || !self.sound_said => {
                self.sound_said = true;
                self.say(format!("Son indisponible : {e}"));
            }
            Err(_) => {}
        }
    }

    fn start_audio(&mut self, rate: f64) -> bool {
        self.check_sound();
        let Some(out) = &self.audio else { return false };
        out.stop();
        if rate <= 0.0 || rate > 4.0 {
            return false;
        }
        let (film, voices) = self.sound_plan(rate);
        if film.is_none() && voices.is_none() {
            return false;
        }
        let t = self.film_time(self.transport.pos);
        out.set_volume(if self.muted { 0.0 } else { self.settings.volume });
        let inputs = self.film_inputs(film, t);
        match out.play(&inputs, voices.map(|v| (v, t)), rate) {
            Ok(()) => true,
            Err(e) => {
                self.say(e);
                false
            }
        }
    }

    /// Son écouté : fichier, piste, et décalage en secondes entre le début du document et celui du fichier.
    pub fn audio_source(&self) -> Option<(PathBuf, usize, f64)> {
        self.film_sound(self.vi)
    }

    pub fn film_sound(&self, vi: bool) -> Option<(PathBuf, usize, f64)> {
        if vi {
            let path = self.audio_file.clone()?;
            // Une référence temporelle sans rapport avec le document est ignorée.
            let offset = self.audio_ref.map_or(0.0, |r| r - self.doc.header.timestamp as f64 / self.fps());
            return Some((path, 0, if offset.abs() < 600.0 { -offset } else { 0.0 }));
        }
        if let Some(s) = &self.stems {
            match self.heard {
                Heard::Film => {}
                Heard::Background => return Some((s.rest.clone(), 0, s.offset)),
                Heard::Voice | Heard::Both => return Some((s.voice.clone(), 0, s.offset)),
            }
        }
        self.vo_sound()
    }

    /// Son d'origine de la vidéo.
    pub fn vo_sound(&self) -> Option<(PathBuf, usize, f64)> {
        // Le son de la vidéo part du début du fichier, l'image peut commencer un peu après.
        let v = self.video.as_ref().filter(|v| v.info.has_audio)?;
        Some((v.path.clone(), self.audio_track, v.info.video_start))
    }

    /// Calcule la forme d'onde du son écouté, une fois par piste.
    fn update_wave(&mut self) {
        if !self.settings.waveform && !self.finding {
            self.wave = None;
            return;
        }
        let Some((path, track, _)) = self.audio_source() else {
            self.wave = None;
            return;
        };
        if self.wave.as_ref().is_none_or(|w| w.path != path || w.track != track) {
            self.wave = Wave::start(&path, track).ok();
        }
    }

    /// Ouvre les phrases proposées dès que tout le son est analysé.
    fn find_lines(&mut self) {
        if !self.finding || self.dialog.is_some() || self.drag.is_some() || self.drag_line.is_some() || self.rec.busy() {
            return;
        }
        let Some((w, (_, _, offset))) = self.wave.as_ref().zip(self.audio_source()) else {
            self.finding = false;
            return self.say("Le son n'a pas pu être lu.");
        };
        if !w.done() {
            return self.say("Recherche des phrases dans le son…");
        }
        let taken: Vec<_> = self.doc.lines.iter().map(|l| (self.film_time(l.start() as f64) + offset, self.film_time(l.last_frame() as f64) + offset)).collect();
        let found: Vec<_> = w.speech(&taken).into_iter().filter(|p| p.1 > offset)
            .map(|(a, b)| (true, Passage { from: (a - offset).max(0.0), to: b - offset, text: String::new(), reaction: false })).collect();
        self.finding = false;
        if found.is_empty() {
            return self.say("Aucune nouvelle phrase trouvée dans ce son.");
        }
        self.open_dialog_window(Dialog::Proposals(found));
    }

    fn wave_growing(&self) -> bool {
        self.wave.as_ref().is_some_and(|w| !w.done())
    }

    pub fn play(&mut self, rate: f64) {
        self.voice.hush();
        self.transport.pause();
        let audio = self.start_audio(rate);
        self.transport.play(rate, audio);
    }

    /// Lit une fois la phrase courante, avec l'élan d'enregistrement avant et une demi-seconde après.
    fn replay_line(&mut self) {
        let frame = self.transport.frame();
        let Some(l) = self.doc.line_at(self.track, frame).map(|i| &self.doc.lines[i]).filter(|l| !l.is_open()) else {
            return self.say("Aucune phrase terminée à cet endroit.");
        };
        let from = (l.start() - (self.settings.rec_preroll as f64 * self.fps()).round() as i64).max(0);
        let to = l.last_frame() + self.doc.rate.fps as i64 / 2;
        self.stop();
        self.transport.seek(from as f64);
        self.play(1.0);
        self.play_until = Some(to);
    }

    /// Lit en boucle la phrase courante, sinon la boucle courante, avec une demi-seconde d'élan.
    fn play_loop(&mut self) {
        if self.repeat.is_some() {
            return self.stop();
        }
        let frame = self.transport.frame();
        let margin = self.doc.rate.fps as i64 / 2;
        let line = self.doc.line_at(self.track, frame).map(|i| &self.doc.lines[i]).filter(|l| !l.is_open());
        let range = line.map(|l| (l.start() - margin, l.last_frame() + margin)).or_else(|| {
            let i = self.doc.loops.iter().rposition(|l| l.frame <= frame)?;
            Some((self.doc.loops[i].frame, self.doc.loop_end(i)?))
        });
        match range {
            Some((from, to)) if to > from => {
                let from = from.max(0);
                self.stop();
                self.transport.seek(from as f64);
                self.play(1.0);
                self.repeat = Some((from, to));
            }
            _ => self.say("Aucune phrase terminée ni boucle à cet endroit."),
        }
    }

    pub fn stop(&mut self) {
        self.repeat = None;
        self.play_until = None;
        self.back_to = None;
        if let Some(a) = &self.audio {
            a.stop();
        }
        self.transport.pause();
    }

    pub fn goto(&mut self, frame: i64) {
        self.stop();
        self.transport.seek(frame as f64);
    }

    pub fn search_update(&mut self, ctx: &egui::Context, asked: bool) {
        let ctx = ctx.clone();
        self.update_check = Some(updates::Check::start(asked, move || ctx.request_repaint()));
    }

    fn poll_update(&mut self) {
        if let Some((r, asked)) = self.update_check.as_ref().and_then(|c| c.poll().map(|r| (r, c.asked))) {
            self.update_check = None;
            if r.is_ok() {
                self.settings.last_update_check = updates::now();
                self.settings.save();
            }
            match r {
                Ok(Some(v)) if asked || self.settings.skip_version.as_ref() != Some(&v.version) => self.update_found = Some(v),
                Ok(_) if asked => self.say(format!("Rythmeo {} est la dernière version.", updates::CURRENT)),
                Err(e) if asked => self.say(e),
                // Sans réseau, une recherche automatique n'a rien à dire.
                _ => {}
            }
        }
        // Jamais au milieu d'un travail : ni lecture, ni saisie, ni autre boîte de dialogue.
        let busy = self.dialog.is_some() || self.editing.is_some() || self.transport.playing() || self.opening() || self.drag.is_some() || self.drag_line.is_some() || self.proxy_job.is_some() || self.rec.busy();
        if !busy && std::mem::take(&mut self.ask_updates) {
            self.open_dialog_window(Dialog::AskUpdates);
        } else if !busy {
            if let Some(release) = self.update_found.take() {
                self.open_dialog_window(Dialog::Update { release, download: None, error: String::new() });
            }
        }
    }

    /// Ferme l'application au profit de l'installateur, après avoir proposé d'enregistrer.
    pub fn install_update(&mut self, path: &std::path::Path, asset: &updates::Asset) -> Result<(), String> {
        if !self.confirm_discard() {
            return Err("Mise à jour reportée.".into());
        }
        updates::install(path, asset)?;
        self.quitting = true;
        Ok(())
    }

    /// Envoie l'état aux tablettes.
    fn publish(&mut self) {
        let Some(mut remote) = self.remote.take() else { return };
        let (pos, rate) = (self.transport.pos, self.transport.rate);
        let speed = if self.transport.started() { rate * self.fps() } else { 0.0 };
        let picture = self.video.as_ref().filter(|_| remote.viewers() > 0).and_then(|v| {
            // En lecture, les images partent en avance ; celles qui ne sont pas encore décodées attendront.
            let ahead = if speed > 0.0 { speed * crate::remote::LEAD } else { 0.0 };
            let (now, goal) = (self.video_index(pos), self.video_index(pos + ahead));
            let (n, f) = (now..=goal).rev().find_map(|n| v.get(n).map(|f| (n, f)))
                .or_else(|| v.nearest(now, if rate != 0.0 { 12 } else { 0 }))?;
            Some((self.doc.header.timestamp + self.doc.rate.from_video_index(n, v.info.fps()), f))
        });
        remote.publish(&self.doc, pos, speed, self.video.is_some(), picture);
        self.remote = Some(remote);
    }

    /// Touches tapées dans une fenêtre secondaire, que `raw_input_hook` ne voit pas.
    pub fn forward_keys(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some() {
            return;
        }
        let keys: Vec<Event> = ctx.input(|i| i.events.iter().filter(|e| command::is_keyboard(e)).cloned().collect());
        if !keys.is_empty() {
            self.keys.extend(keys);
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    /// Image de la vidéo correspondant à une position du document.
    pub fn video_index(&self, pos: f64) -> i64 {
        let fps = self.video.as_ref().map_or(self.fps(), |v| v.info.fps());
        self.doc.rate.video_index(pos - self.doc.header.timestamp as f64, fps)
    }

    /// Décalage de l'écran principal, actif seulement en lecture.
    pub fn main_pos(&self) -> f64 {
        if self.control_screen && self.transport.playing() {
            (self.transport.pos + self.settings.main_delay_ms as f64 / 1000.0 * self.fps() * self.transport.rate).max(0.0)
        } else {
            self.transport.pos
        }
    }

    fn tick(&mut self) {
        if !self.transport.playing() {
            return;
        }
        if let Some(a) = &self.audio {
            a.set_extra_latency(self.settings.audio_latency_ms);
        }
        // Elle n'a jamais vraiment démarré : l'image n'attend pas, et on le dit.
        if let Some(name) = self.audio.as_ref().filter(|a| !self.rec.busy() && a.stalled()).map(|a| a.device().to_string()) {
            self.audio = None;
            self.sound_dead = Some((Instant::now(), self.settings.output_name.clone()));
            self.transport.go_silent();
            self.say(format!("La sortie son « {name} » ne répond pas : lecture sans le son. Relancez-la, ou choisissez-en une autre dans Édition, Préférences."));
        }
        // Perdue en pleine lecture : rouverte une fois, sans toucher à une prise en cours.
        if !self.rec.busy() && self.audio.as_ref().is_some_and(AudioOut::lost) && self.sound_retry.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
            self.sound_retry = Some(Instant::now());
            let (rate, repeat) = (self.transport.rate, self.repeat);
            self.play(rate);
            self.repeat = repeat;
        }
        let audio = self.audio.as_ref().and_then(AudioOut::elapsed);
        self.transport.tick(self.fps(), audio);
        if let Some((from, to)) = self.repeat.filter(|r| self.transport.frame() >= r.1) {
            self.transport.seek(from as f64);
            self.play(1.0);
            self.repeat = Some((from, to));
            return;
        }
        if self.play_until.is_some_and(|u| self.transport.frame() >= u) {
            let back = self.back_to;
            self.stop();
            if let Some(f) = back {
                self.transport.seek(f as f64);
            }
            return;
        }
        let at_start = self.transport.rate < 0.0 && self.transport.pos <= 0.0;
        let at_end = self.transport.rate > 0.0 && self.video.as_ref().is_some_and(|v| {
            v.frames().is_some_and(|n| n > 0 && self.video_index(self.transport.pos) >= n)
        });
        if at_start || at_end {
            self.stop();
            if at_end {
                let v = self.video.as_ref().unwrap();
                let last = self.doc.header.timestamp + self.doc.rate.from_video_index(v.frames().unwrap_or(0), v.info.fps()) - 1;
                self.transport.seek(last as f64);
            }
        }
    }

    // ---- Édition de texte --------------------------------------------------

    pub fn current_line(&self) -> Option<usize> {
        match &self.editing {
            Some(e) => Some(e.line),
            None => self.doc.line_at(self.track, self.transport.frame()),
        }
    }

    /// Phrase courante, ou la seule sous la tête de lecture : la piste choisie la suit.
    fn line_here(&mut self) -> Option<usize> {
        let frame = self.transport.frame();
        let mut here = (0..self.doc.lines.len()).filter(|&i| self.doc.lines[i].contains(frame));
        let only = here.next().filter(|_| here.next().is_none());
        let i = self.current_line().or(only)?;
        self.track = self.doc.lines[i].track;
        Some(i)
    }

    // ---- Clavier -----------------------------------------------------------

    fn handle_keys(&mut self, ctx: &egui::Context) {
        for ev in std::mem::take(&mut self.keys) {
            match ev {
                Event::Key { key, pressed: true, repeat, modifiers, .. } => {
                    self.key_repeat = repeat;
                    self.last_key = Some(key);
                    self.shifted = modifiers.shift;
                    if self.edit_key(key, modifiers) {
                        continue;
                    }
                    let Some((key, modifiers)) = command::remap(&self.settings.keys, key, modifiers) else { continue };
                    if let Some(c) = command::shortcut(key, modifiers, self.editing.is_some()) {
                        self.last_key = None;
                        // Maintenir une touche ne répète que les déplacements.
                        let repeatable = matches!(c, Cmd::Step(_) | Cmd::Seconds(_) | Cmd::Sign1(_) | Cmd::Line(_) | Cmd::MoveSign(_) | Cmd::Attach(_) | Cmd::Volume(_) | Cmd::Undo | Cmd::Redo | Cmd::RoleLine(_) | Cmd::LoopStep(_));
                        if !repeat || repeatable {
                            self.run(c, ctx);
                        }
                    }
                }
                Event::Key { key, pressed: false, .. } => {
                    if self.hold.as_ref().is_some_and(|h| h.key == key) {
                        self.release_hold();
                    }
                }
                Event::Text(t) => {
                    if self.editing.is_some() {
                        match t.as_str() {
                            "²" => self.attach_caret(-1),
                            // Même touche, sur un clavier Apple.
                            "@" if cfg!(target_os = "macos") => self.attach_caret(-1),
                            "&" => self.attach_caret(1),
                            _ => self.type_text(&t),
                        }
                    } else if !self.key_repeat {
                        for c in t.chars() {
                            // Avec Verr. Maj, K reste K.
                            let c = match c {
                                'k' | 'K' => if self.shifted { 'K' } else { 'k' },
                                c => c,
                            };
                            if let Some(cmd) = command::detection_char(c) {
                                let shuttle = matches!(cmd, Cmd::Play(_));
                                self.run(cmd, ctx);
                                // Une vitesse ne dure que le temps de l'appui.
                                if let (true, true, Some(key)) = (shuttle, self.transport.playing(), self.last_key.take()) {
                                    self.hold = Some(Hold { key, line: None });
                                }
                            }
                        }
                    }
                }
                Event::Copy => self.run(Cmd::Copy, ctx),
                Event::Cut => self.run(Cmd::Cut, ctx),
                Event::Paste(t) => {
                    if ctx.input(|i| i.modifiers.shift && i.modifiers.command) {
                        self.run(Cmd::OpenVideo, ctx);
                    } else if self.editing.is_some() {
                        self.type_text(&t);
                    } else {
                        self.run(Cmd::Paste, ctx);
                    }
                }
                _ => {}
            }
        }
    }

    /// Renseigne `repeat` et tient à jour les touches enfoncées.
    pub(crate) fn track_repeats(&mut self, events: &mut [Event]) {
        for e in events {
            match e {
                Event::Key { key, pressed: true, repeat, .. } => {
                    if *repeat | !self.down.insert(*key) {
                        *repeat = true;
                    }
                }
                Event::Key { key, pressed: false, .. } => {
                    self.down.remove(key);
                }
                Event::WindowFocused(false) => self.down.clear(),
                _ => {}
            }
        }
    }

    /// Dans une boîte, une touche encore enfoncée depuis avant son ouverture ne doit rien valider.
    /// Seuls l'effacement et les flèches y répètent utilement.
    fn drop_held(&self, events: &mut Vec<Event>) {
        let mut skip = false;
        events.retain(|e| match e {
            Event::Key { key, pressed: true, repeat, .. } => {
                skip = *repeat && !matches!(key, Key::Backspace | Key::Delete | Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown);
                !skip
            }
            Event::Text(_) => !skip,
            _ => true,
        });
    }

    // ---- Commandes ---------------------------------------------------------

    pub fn run(&mut self, cmd: Cmd, ctx: &egui::Context) {
        use Cmd::*;
        // Une touche pendant un glisser (Ctrl + Z, Ctrl tenu) le termine d'abord : l'historique reste dans l'ordre.
        if self.drag.is_some() || self.drag_line.is_some() {
            self.rythmo_action(rythmo::Action::Drop);
        }
        let (track, frame) = (self.track, self.transport.frame());
        if self.rec.busy() {
            match cmd {
                Record | Cancel | Stop | PlayPause => return self.stop_record(),
                Volume(_) | Mute | VoicePanel | Fullscreen | Zoom(_) | ActorZoom(_) => {}
                _ => return self.say("Enregistrement en cours : Échap pour l'arrêter."),
            }
        }
        match cmd {
            VoicePanel => self.toggle_voice_panel(),
            Record => self.toggle_record(),
            RecordFree => {
                self.rec.what = crate::rec::What::Free;
                self.toggle_record();
            }
            HearTakes => {
                self.settings.hear_takes = !self.settings.hear_takes;
                self.settings.save();
                let rate = self.transport.rate;
                if rate != 0.0 {
                    self.play(rate);
                }
            }
            ExportVoices => self.export_voices(),
            ExportMovie => self.export_movie(ctx),
            ExportCrosstab => {
                // Avec BOM : sans lui, Excel lit mal les accents.
                let t = format!("\u{feff}{}", rythmeo_core::export::crosstab_table(&self.doc, ';'));
                self.export("CROISILLE", "Tableau", "csv", move |_| t);
            }
            NextMute => self.next_mute(),
            SessionPlan => self.save_session_plan(),
            SessionSheet => {
                let t = self.session_sheet();
                self.export("PLAN DE SEANCE", "Tableau", "csv", move |_| t);
            }
            ExportTtal => self.open_dialog_window(Dialog::Ttal { lang: self.settings.ttal_lang.clone(), original: self.settings.ttal_original.clone() }),
            Conform => self.pick_recut(),
            Sync => if self.chase.take().is_some() {
                self.stop();
                self.say("Rythmeo ne suit plus la station.");
            } else {
                self.open_dialog_window(Dialog::Sync(Box::new(self.settings.clone()), None));
            },
            Rehearse => self.rehearse(),
            Relisten => self.relisten(),
            ImportTakes => self.import_takes(),
            DddAccount => self.open_ddd_account(),
            DddSend => self.open_ddd_send(),
            DddWorks => self.open_ddd_works(),
            Hear(h) => self.hear(h),
            New => self.new_document(),
            Open => self.open_dialog(),
            OpenBackup => self.open_backup(),
            OpenPath(p) => {
                if self.confirm_discard() {
                    self.open_path(&p);
                }
            }
            Save => self.save(false),
            SaveAs => self.save(true),
            SaveCopy => self.save_copy(),
            ImportDetection => self.import_detection(),
            ImportSubtitles => self.import_subtitles(None),
            ImportRoles => self.dialog = Dialog::import_roles(self.project_dir()),
            ExportScript => self.open_dialog_window(Dialog::export()),
            ExportSubtitles => {
                self.leave_edit();
                self.export_subtitles();
            }
            OpenVideo => self.open_video(),
            OpenAudio => self.open_audio(),
            Properties => {
                let d = Dialog::properties(&self.doc);
                self.open_dialog_window(d);
            }
            Quit => ctx.send_viewport_cmd(ViewportCommand::Close),

            Undo | Redo => {
                // Pendant la saisie : mot par mot, puis le reste du travail.
                if self.undo_typing(cmd == Redo) {
                    return;
                }
                self.leave_edit();
                let before = self.doc.clone();
                let ok = if cmd == Undo { self.history.undo(&mut self.doc) } else { self.history.redo(&mut self.doc) };
                if ok {
                    self.unpick();
                    self.follow_lines(&before);
                    self.dirty = true;
                    self.refresh_audio();
                }
            }
            Copy | Cut => match self.selected_text() {
                Some(t) => {
                    ctx.copy_text(t);
                    if cmd == Cut {
                        self.type_text("");
                    }
                }
                None if self.editing.is_some() => {}
                None => match self.current_line() {
                    Some(i) => {
                        let mut l = self.doc.lines[i].clone();
                        if cmd == Copy {
                            // Une copie est une autre phrase.
                            l.ddd = None;
                        }
                        // Le presse-papiers système doit être non vide pour que « coller » arrive.
                        ctx.copy_text(if l.text.is_empty() { " ".into() } else { l.text.clone() });
                        self.clip = Some((l, self.doc_number, self.doc.export_id().map(str::to_string)));
                        if cmd == Cut {
                            self.edit(|d| {
                                d.lines.remove(i);
                                Ok(())
                            });
                        }
                    }
                    None => self.say("Aucune phrase à cet endroit."),
                },
            },
            Paste => match self.clip.clone() {
                Some((l, from, export)) => {
                    let here = from == self.doc_number;
                    self.edit(|d| if here { d.paste_line(&l, track, frame) } else { d.paste_foreign(&l, export.as_deref(), track, frame) });
                }
                None => self.say("Aucune phrase copiée."),
            },
            SelectAll => {
                if let Some(e) = &mut self.editing {
                    e.sel = 0;
                    e.caret = self.doc.lines[e.line].char_len();
                } else {
                    self.picked = (0..self.doc.lines.len()).filter(|&i| self.script_shows(i)).map(|i| self.place_of(i)).collect();
                }
            }
            Find => self.open_dialog_window(Dialog::Find { replace: false }),
            Replace => self.open_dialog_window(Dialog::Find { replace: true }),

            TrackStep(n) => {
                self.leave_edit();
                self.track = (track as i8 + n).rem_euclid(TRACKS as i8) as u8;
            }
            Track(t) => {
                self.leave_edit();
                self.track = t;
            }
            Sign(k) => {
                if k.is_in() {
                    self.stop();
                }
                let done = self.edit(|d| d.add_sign(track, frame, k));
                if let Some(i) = done.filter(|_| k.is_in()) {
                    self.ask_role(i, false);
                }
            }
            Loop => {
                self.edit(|d| d.add_loop(frame));
            }
            Shot => {
                self.edit(|d| d.add_shot(frame));
            }
            MoveSign(n) => match self.doc.sign_at(track, frame) {
                Some((i, j)) => {
                    if let Some((_, f)) = self.edit(|d| d.move_sign(i, j, frame + n)) {
                        self.goto(f);
                    }
                }
                None => self.say("Aucun signe à cette image."),
            },
            Delete if !self.picked_lines().is_empty() => self.run(DeleteLine, ctx),
            Delete => {
                // Ordre de l'original : boucle, plan, puis signe (le début emporte la phrase).
                if self.doc.loops.iter().any(|l| l.frame == frame) {
                    self.edit(|d| {
                        d.loops.retain(|l| l.frame != frame);
                        d.renumber_loops();
                        Ok(())
                    });
                } else if self.doc.shots.contains(&frame) {
                    self.edit(|d| {
                        d.shots.retain(|s| *s != frame);
                        Ok(())
                    });
                } else {
                    self.run(DeleteSign, ctx);
                }
            }
            DeleteSign => match self.doc.sign_at(track, frame) {
                Some((_, 0)) => self.run(DeleteLine, ctx),
                Some((i, j)) => {
                    self.edit(|d| {
                        d.remove_sign(i, j);
                        Ok(())
                    });
                }
                None => self.say("Aucun signe à cette image."),
            },
            Attach(n) => match self.doc.sign_at(track, frame) {
                Some((i, j)) => {
                    self.edit(|d| d.nudge_anchor(i, j, n));
                }
                None => self.say("Aucun signe à cette image."),
            },
            Detach => match self.doc.sign_at(track, frame) {
                Some((i, j)) if !self.doc.lines[i].signs[j].kind.is_bound() => {
                    self.edit(|d| {
                        d.lines[i].signs[j].anchor = None;
                        Ok(())
                    });
                }
                _ => self.say("Aucun signe à décrocher à cette image."),
            },
            DetachAll => {
                if let Some(i) = self.current_line() {
                    self.edit(|d| {
                        d.detach_all(i);
                        Ok(())
                    });
                }
            }
            ChangeKind(k) => match self.doc.sign_at(track, frame) {
                Some((i, j)) => {
                    let old = self.doc.lines[i].signs[j].kind;
                    if old.is_in() != k.is_in() || old.is_out() != k.is_out() {
                        self.say("Un signe de début ou de fin ne peut changer que de bouche ouverte à fermée.");
                    } else {
                        self.edit(|d| {
                            d.lines[i].signs[j].kind = k;
                            Ok(())
                        });
                    }
                }
                None => self.say("Aucun signe à cette image."),
            },
            ToggleEdit => {
                if let Some(i) = self.editing.as_ref().map(|e| e.line) {
                    // Valider une phrase ouverte la termine ici, si la tête de lecture a avancé.
                    let l = &self.doc.lines[i];
                    let (t, close) = (l.track, l.is_open() && frame > l.last_frame());
                    self.leave_edit();
                    if close {
                        self.edit(|d| d.add_sign(t, frame, SignKind::OutOpen));
                    }
                } else if let Some(i) = self.current_line() {
                    self.enter_edit(i);
                } else {
                    self.stop();
                    if let Some(i) = self.edit(|d| d.add_sign(track, frame, SignKind::InOpen)) {
                        self.ask_role(i, true);
                    }
                }
            }
            Cancel => {
                if self.editing.is_some() {
                    self.cancel_edit();
                } else if !self.picked_lines().is_empty() {
                    self.unpick();
                } else if let Some(i) = self.doc.open_line(track).filter(|_| !self.fullscreen) {
                    // Annule la phrase en cours de création.
                    self.edit(|d| {
                        d.lines.remove(i);
                        Ok(())
                    });
                } else if self.fullscreen {
                    self.run(Fullscreen, ctx);
                }
            }
            DeleteLine => {
                let lines = self.picked_now();
                if !lines.is_empty() {
                    let n = lines.len();
                    self.edit(|d| {
                        lines.iter().rev().for_each(|&i| {
                            d.lines.remove(i);
                        });
                        Ok(())
                    });
                    self.unpick();
                    self.say(format!("{} {}.", rythmeo_core::count(n, "phrase supprimée"), command::key_label("Ctrl+Z") + if n > 1 { " les rend" } else { " la rend" }));
                } else if let Some(i) = self.current_line() {
                    self.edit(|d| {
                        d.lines.remove(i);
                        Ok(())
                    });
                    self.say(format!("Phrase supprimée. {} la rend.", command::key_label("Ctrl+Z")));
                }
            }
            Split => match self.line_here() {
                Some(i) => {
                    let at = self.editing.as_ref().map(|e| e.caret);
                    if self.edit(|d| d.split_line(i, frame, at)).is_some() {
                        self.say(format!("Phrase scindée. {} la rétablit.", command::key_label("Ctrl+Z")));
                    }
                }
                None => self.say("Placez la tête de lecture dans la phrase à scinder."),
            },
            Join => match self.line_here() {
                Some(i) => {
                    if self.edit(|d| d.join_line(i)).is_some() {
                        self.say("Phrases réunies.");
                    }
                }
                None => self.say("Placez la tête de lecture dans la première des deux phrases."),
            },
            MoveTrack(t) => {
                let lines = self.picked_now();
                if !lines.is_empty() {
                    if let Some(places) = self.edit(|d| d.move_lines(&lines, Some(t), 0)) {
                        self.picked = places.into_iter().collect();
                        self.track = t;
                    }
                } else if let Some(i) = self.current_line() {
                    if self.edit(|d| d.set_track(i, t)).is_some() {
                        self.track = t;
                    }
                }
            }
            Off => {
                let lines = self.picked_now();
                if !lines.is_empty() {
                    self.edit(|d| {
                        // Mélangées, elles passent toutes en voix off.
                        let off = !lines.iter().all(|&i| d.lines[i].off);
                        lines.iter().for_each(|&i| d.lines[i].off = off);
                        Ok(())
                    });
                } else if let Some(i) = self.current_line() {
                    self.edit(|d| {
                        d.lines[i].off = !d.lines[i].off;
                        Ok(())
                    });
                }
            }
            SetRole(r) => {
                let lines = self.picked_now();
                if !lines.is_empty() {
                    self.edit(|d| {
                        lines.iter().for_each(|&i| d.lines[i].role = r.clone());
                        Ok(())
                    });
                } else if let Some(i) = self.current_line() {
                    self.edit(|d| {
                        d.lines[i].role = r;
                        Ok(())
                    });
                }
            }
            Roles => {
                let sel = self.current_line().and_then(|i| self.doc.lines[i].role.clone());
                let target = self.current_line();
                self.open_dialog_window(Dialog::Roles { sel, then: RoleThen { target, required: false, edit: false } });
            }
            DetectShots => {
                if self.video.is_some() {
                    self.open_dialog_window(Dialog::shots());
                } else {
                    self.say("Ouvrez d'abord une vidéo.");
                }
            }
            DetectLines => {
                self.finding = self.audio_source().is_some();
                if !self.finding {
                    self.say("Ouvrez d'abord une vidéo ou un son.");
                }
            }
            Stats => {
                self.leave_edit();
                let rows = rythmeo_core::stats::stats(&self.doc);
                self.open_dialog_window(Dialog::Stats(rows));
            }
            Verify => {
                self.leave_edit();
                let mut p = rythmeo_core::verify::verify(&self.doc);
                p.extend(self.spelling());
                p.sort_by_key(|p| (!p.is_error(), p.line.is_none(), p.frame));
                if p.is_empty() {
                    self.say("Aucune erreur ni avertissement.");
                }
                self.dialog = (!p.is_empty()).then_some(Dialog::Verify(p));
            }
            Shift => {
                self.leave_edit();
                let d = Dialog::shift(&self.doc, Vec::new());
                self.open_dialog_window(d);
            }
            ShiftPicked => {
                let lines = self.picked_now();
                if !lines.is_empty() {
                    let d = Dialog::shift(&self.doc, lines);
                    self.open_dialog_window(d);
                }
            }
            Prefs => {
                let d = Dialog::Prefs(Box::new(self.settings.clone()));
                self.open_dialog_window(d);
            }

            PlayLoop => self.play_loop(),
            ReplayLine => self.replay_line(),
            ListenAround(side) => {
                // Pendant une écoute, l'autre côté se prend depuis le même endroit.
                let at = self.back_to.unwrap_or(frame);
                let half = self.doc.rate.fps as i64 / 2;
                self.stop();
                self.transport.seek(if side < 0 { (at - half).max(0) } else { at } as f64);
                self.play(1.0);
                self.play_until = Some(if side < 0 { at } else { at + half });
                self.back_to = Some(at);
            }
            EditNext => {
                let Some(i) = self.editing.as_ref().map(|e| e.line).or_else(|| self.current_line()) else { return };
                if self.editing.is_some() {
                    self.run(ToggleEdit, ctx);
                }
                if let Some(l) = self.doc.lines.get(i + 1) {
                    self.goto(l.start());
                    self.enter_edit(i + 1);
                } else {
                    self.say("C'était la dernière phrase.");
                }
            }
            LineNotes => match self.current_line() {
                Some(line) => {
                    let l = &self.doc.lines[line];
                    self.open_dialog_window(Dialog::LineNotes { line, note: l.note.clone(), vo: l.vo.clone() });
                }
                None => self.say("Aucune phrase à cet endroit."),
            },
            PlayPause => if self.transport.playing() { self.stop() } else { self.play(1.0) },
            Play(r) => if self.transport.rate == r { self.stop() } else { self.play(r) },
            Stop => self.stop(),
            Step(n) => {
                self.stop();
                self.goto((self.transport.frame() + n).max(0));
            }
            // À la cadence du film : 24, 25, 30 images…
            Seconds(n) => self.run(Step(n * self.doc.rate.fps as i64), ctx),
            Sign1(n) => {
                let m = if n > 0 { self.doc.next_mark(frame) } else { self.doc.prev_mark(frame) };
                if let Some((f, t)) = m {
                    self.track = t.unwrap_or(self.track);
                    self.goto(f);
                }
            }
            Line(n) | RoleLine(n) => {
                let role = if let RoleLine(_) = cmd {
                    let r = self.current_line().and_then(|i| self.doc.lines[i].role.clone());
                    if r.is_none() {
                        self.say("La phrase courante n'a pas de rôle.");
                        return;
                    }
                    r
                } else {
                    None
                };
                self.leave_edit();
                let i = if n > 0 { self.doc.next_line(frame, role.as_deref()) } else { self.doc.prev_line(frame, role.as_deref()) };
                if let Some(i) = i {
                    self.goto_line(i);
                }
            }
            LoopStep(n) => {
                self.leave_edit();
                let f = if n > 0 {
                    self.doc.loops.iter().map(|l| l.frame).find(|f| *f > frame)
                } else {
                    self.doc.loops.iter().rev().map(|l| l.frame).find(|f| *f < frame)
                };
                if let Some(f) = f {
                    self.goto(f);
                }
            }
            Timestamp => {
                let ts = self.doc.header.timestamp;
                let tc = if ts == 0 { "01:00:00:00".into() } else { self.doc.rate.format(ts) };
                self.open_dialog_window(Dialog::Timestamp(tc));
            }
            Goto => {
                let tc = self.doc.rate.format(frame);
                self.open_dialog_window(Dialog::Goto(tc));
            }
            GotoFrame(f) => {
                self.leave_edit();
                self.goto(f);
            }
            Mark => match self.doc.bookmarks.iter().find(|b| b.frame == frame) {
                Some(b) => {
                    let m = format!("Cette position a déjà été mémorisée sous le nom « {} ».", b.label);
                    self.say(m);
                }
                None if self.doc.bookmarks.len() >= 100 => self.say("100 positions au maximum."),
                None => {
                    let d = Dialog::Mark(format!("Position {}", self.doc.bookmarks.len() + 1));
                    self.open_dialog_window(d);
                }
            },
            DeleteMark => self.open_dialog_window(Dialog::Bookmarks),

            ToggleText => self.show_text = !self.show_text,
            ToggleGrid => self.show_grid = !self.show_grid,
            ToggleWave => {
                self.settings.waveform = !self.settings.waveform;
                self.settings.save();
            }
            ToggleOverview => {
                self.settings.overview = !self.settings.overview;
                self.settings.save();
            }
            ToggleSignBar => {
                self.settings.sign_bar = !self.settings.sign_bar;
                self.settings.save();
            }
            Fullscreen => {
                self.fullscreen = !self.fullscreen;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
            }
            Zoom(k) => self.zoom_by(k),
            Deinterlace => {
                self.deinterlace = !self.deinterlace;
                self.reload_video();
            }
            HighQuality => {
                self.settings.high_quality = !self.settings.high_quality;
                self.settings.save();
                self.reload_video();
            }
            ControlScreen => self.control_screen = !self.control_screen,
            ActorScreen(n) => {
                let monitor = n.and_then(|n| monitors::list().get(n).copied());
                self.actor = Some(Actor { monitor, shown: 0 });
                self.say("Écran comédien : Échap ou double-clic dans la fenêtre pour en sortir.");
            }
            Tablets => self.open_dialog_window(Dialog::Tablets { address: 0, error: String::new() }),
            ActorOff => self.actor = None,
            ActorAtStart => {
                // Retient l'écran où il se trouve maintenant.
                let here = self.actor.as_ref().and_then(|a| monitors::list().iter().position(|m| a.monitor == Some(*m)));
                self.settings.actor_at_start = if self.settings.actor_at_start.is_some() { None } else { here };
                self.settings.save();
            }
            ActorNext => {
                self.settings.actor_next = !self.settings.actor_next;
                self.settings.save();
            }
            ActorImage => {
                self.settings.actor_image = !self.settings.actor_image;
                self.settings.save();
            }
            ActorZoom(k) => {
                self.settings.actor_zoom = (self.settings.actor_zoom * k).clamp(0.5, 6.0);
                self.settings.save();
            }
            ActorRole(r) => self.actor_role = r,
            AudioTrack(n) => {
                self.audio_track = n;
                self.vi = false;
                self.refresh_stems();
                let rate = self.transport.rate;
                if rate != 0.0 {
                    self.play(rate);
                }
            }
            OptimizeVideo => {
                if let Some(v) = self.video.as_ref().map(|v| v.source.clone()) {
                    self.start_proxy(&v, false, "vous l'avez demandé");
                }
            }
            ClearCache => {
                if files::ask("Supprimer les copies de travail des vidéos ? Elles seront refaites au besoin.") {
                    let freed = source::clean_cache(&crate::settings::proxy_dir(), Duration::ZERO);
                    self.say(format!("{} Mo libérés.", freed / 1_000_000));
                }
            }
            SwapAudio => {
                if self.audio_file.is_some() {
                    self.vi = !self.vi;
                    let rate = self.transport.rate;
                    if rate != 0.0 {
                        self.play(rate);
                    }
                    self.say(if self.vi { "Version internationale (VI)" } else { "Version originale (VO)" });
                } else {
                    self.say("Aucune VI associée (Fichier > Associer une VI).");
                }
            }
            Volume(d) => {
                self.set_volume(self.settings.volume + d);
                self.say(format!("Volume {} %", (self.settings.volume * 100.0).round()));
            }
            Mute => {
                self.muted = !self.muted;
                self.apply_volume();
                self.say(if self.muted { "Son coupé" } else { "Son rétabli" });
            }
            Shortcuts => self.open_dialog_window(Dialog::Shortcuts { capture: None, error: String::new() }),
            Palette => self.open_dialog_window(Dialog::Palette { query: String::new(), sel: 0, all: Vec::new() }),
            Speak => self.speak(false),
            SpeakVo => self.speak(true),
            Reveal => match self.last_file.clone().or_else(|| self.path.clone()) {
                Some(p) => native::reveal(&p),
                None => self.say("Rien n'a encore été enregistré ni exporté."),
            },
            Respell { line, from, to, text } => {
                self.edit(|d| {
                    d.replace_text(line, from..to, &text);
                    Ok(())
                });
            }
            Learn(w) => {
                self.speller.get_mut().learn(&w);
                self.say(format!("« {w} » est ajouté au dictionnaire de l'ordinateur."));
            }
            About => self.open_dialog_window(Dialog::About),
            Notes => self.open_dialog_window(Dialog::Notes),
            Website => {
                let _ = open::that(env!("CARGO_PKG_REPOSITORY"));
            }
            CheckUpdates => {
                if crate::package::from_store() {
                    self.say("Rythmeo vient du Microsoft Store, qui le met à jour.");
                } else {
                    self.say("Recherche d'une mise à jour…");
                    self.search_update(ctx, true);
                }
            }
            Updates => {
                let _ = open::that(concat!(env!("CARGO_PKG_REPOSITORY"), "/releases"));
            }
            FindNext => {
                if self.query.text.is_empty() && self.query.role.is_none() {
                    self.run(Find, ctx);
                } else {
                    self.find_next();
                }
            }
            Reaction(c) => {
                let text = rythmeo_core::reactions::find(c).unwrap_or_default();
                let close = self.settings.auto_close_reactions.then_some(10);
                let key = self.last_key.take();
                let n = self.doc.lines.len();
                if let Some(i) = self.edit(|d| d.toggle_reaction(track, frame, text, close)) {
                    if self.doc.lines.len() > n {
                        match key {
                            Some(key) => self.hold = Some(Hold { key, line: Some((track, frame)) }),
                            None => self.ask_role(i, false),
                        }
                    }
                }
            }
        }
    }

    /// Volume par pas de 10 %, gardé dans les réglages.
    pub fn set_volume(&mut self, v: f32) {
        self.settings.volume = (v.clamp(0.0, 1.0) * 10.0).round() / 10.0;
        self.save_soon();
        self.muted = false;
        self.apply_volume();
    }

    /// Écrit les réglages une fois la molette ou la touche au repos, pas à chaque cran.
    fn save_soon(&mut self) {
        self.settings_due = Some(Instant::now() + Duration::from_secs(1));
    }

    fn apply_volume(&self) {
        if let Some(a) = &self.audio {
            a.set_volume(if self.muted { 0.0 } else { self.settings.volume });
        }
    }

    /// Remplace dans la phrase courante si elle correspond, puis passe à la suivante.
    pub fn replace_next(&mut self) {
        if self.query.text.is_empty() {
            return self.say("Indiquez le texte à rechercher.");
        }
        let (q, with) = (self.query.clone(), self.replacement.clone());
        if let Some(i) = self.doc.line_at(self.track, self.transport.frame()) {
            self.edit(|d| Ok(d.replace_in_line(i, &q, &with)));
        }
        self.find_next();
    }

    pub fn replace_all(&mut self) {
        if self.query.text.is_empty() {
            return self.say("Indiquez le texte à rechercher.");
        }
        let (q, with) = (self.query.clone(), self.replacement.clone());
        if let Some((n, lines)) = self.edit(|d| Ok(d.replace_all(&q, &with))) {
            self.say(match n {
                0 => "Aucune occurrence trouvée.".to_string(),
                1 => "1 remplacement.".to_string(),
                _ => format!("{n} remplacements dans {lines} phrase{}.", if lines > 1 { "s" } else { "" }),
            });
        }
    }

    pub fn find_next(&mut self) {
        let frame = self.transport.frame();
        let from = self.doc.line_at(self.track, frame).or_else(|| self.doc.lines.iter().rposition(|l| l.start() <= frame));
        match self.query.next(&self.doc, from) {
            Some(i) => self.goto_line(i),
            None => self.say("Aucune phrase trouvée."),
        }
    }

    /// Demande le rôle d'une nouvelle phrase ; `edit` ouvre ensuite la saisie du texte.
    pub fn ask_role(&mut self, line: usize, edit: bool) {
        if self.settings.ask_role {
            let sel = self.last_role.clone().filter(|r| self.doc.role(r).is_some());
            self.open_dialog_window(Dialog::Roles { sel, then: RoleThen { target: Some(line), required: true, edit } });
        } else if edit {
            self.enter_edit(line);
        }
    }

    fn held_line(&self) -> Option<usize> {
        let (t, f) = self.hold.as_ref()?.line?;
        self.doc.lines.iter().position(|l| l.track == t && l.start() == f)
    }

    /// Relâcher une vitesse met en pause ; relâcher une réaction la termine et demande le rôle.
    fn release_hold(&mut self) {
        let line = self.held_line();
        self.stop();
        self.hold = None;
        if let Some(i) = line {
            let (frame, l) = (self.transport.frame(), &self.doc.lines[i]);
            let (track, start, open) = (l.track, l.start(), l.is_open());
            if frame > start + 1 {
                self.doc.extend_reaction(i, frame);
                if open {
                    if let Err(e) = self.doc.add_sign(track, frame, SignKind::OutOpen) {
                        self.say(e);
                    }
                }
            }
            self.ask_role(i, false);
        }
    }

    pub fn goto_line(&mut self, i: usize) {
        let l = &self.doc.lines[i];
        let (t, f) = (l.track, l.start());
        self.track = t;
        self.goto(f);
    }

    pub fn open_dialog_window(&mut self, d: Dialog) {
        self.leave_edit();
        self.stop();
        self.dialog = Some(d);
    }

    // ---- Phrases choisies ensemble ------------------------------------------

    pub fn place_of(&self, i: usize) -> (u8, i64) {
        (self.doc.lines[i].track, self.doc.lines[i].start())
    }

    pub fn unpick(&mut self) {
        self.picked.clear();
        self.pick_from = None;
    }

    /// Phrases choisies et visibles dans la liste : une action commune ne touche rien qu'on ne voie pas.
    pub fn picked_lines(&self) -> Vec<usize> {
        if self.picked.is_empty() || self.fullscreen {
            return Vec::new();
        }
        (0..self.doc.lines.len()).filter(|&i| self.picked.contains(&self.place_of(i)) && self.script_shows(i)).collect()
    }

    /// Les mêmes, une fois la saisie en cours rangée : elle peut retirer une phrase vide.
    fn picked_now(&mut self) -> Vec<usize> {
        self.leave_edit();
        self.picked_lines()
    }

    // ---- Rythmo ------------------------------------------------------------

    pub fn rythmo_action(&mut self, a: rythmo::Action) {
        use rythmo::Action::*;
        // Un geste sur la bande vise ce qu'il touche : le choix fait dans la liste s'arrête là.
        if matches!(a, Edit(..) | GrabSign(..) | GrabEnd(..) | GrabLine(_) | Context(..) | Track(_)) {
            self.unpick();
        }
        match a {
            Seek(p) => {
                self.stop();
                self.transport.seek(p.max(0.0));
            }
            Track(t) => {
                if t != self.track {
                    self.leave_edit();
                }
                self.track = t;
            }
            Edit(i, at) => {
                self.enter_edit(i);
                self.place_caret(at, false);
            }
            Caret(at, extend) => self.place_caret(at, extend),
            Word(at) => self.select_word(at),
            GrabSign(i, j) => {
                self.leave_edit();
                self.stop();
                self.drag = Some((i, j, self.doc.clone()));
            }
            GrabEnd(i, f) => {
                self.leave_edit();
                self.stop();
                let before = self.doc.clone();
                match self.doc.add_sign(before.lines[i].track, f, SignKind::OutOpen) {
                    Ok(i) => self.drag = Some((i, self.doc.lines[i].signs.len() - 1, before)),
                    Err(e) => self.say(e),
                }
            }
            DragSign(f, free) => {
                let f = if free { f } else { self.doc.snap(f, self.snap_tolerance()) };
                if let Some((i, j, _)) = self.drag {
                    match self.doc.move_sign(i, j, f) {
                        Ok((ni, _)) => self.drag.as_mut().unwrap().0 = ni,
                        Err(e) => self.say(e),
                    }
                }
            }
            GrabLine(i) => {
                self.leave_edit();
                self.stop();
                self.drag_line = Some((i, self.doc.lines[i].start(), self.doc.clone()));
            }
            DragLine(delta, free) => {
                if let Some((i, from)) = self.drag_line.as_ref().map(|d| (d.0, d.1)).filter(|d| d.0 < self.doc.lines.len()) {
                    let l = &self.doc.lines[i];
                    let (len, mut to) = (l.last_frame() - l.start(), from + delta);
                    if !free {
                        // Début ou fin, celui qui est le plus près d'un plan ; à égalité, le début.
                        let tol = self.snap_tolerance();
                        let (a, b) = (self.doc.snap(to, tol), self.doc.snap(to + len, tol) - len);
                        let placed = self.doc.shots.iter().any(|s| *s == to || *s == to + len);
                        to = [a, b].into_iter().filter(|x| !placed && *x != to).min_by_key(|x| (x - to).abs()).unwrap_or(to);
                    }
                    // Bloquée contre une voisine : elle y reste, sans message à chaque image.
                    if let Ok((ni, _)) = self.doc.move_line(i, to) {
                        self.drag_line.as_mut().unwrap().0 = ni;
                    }
                }
            }
            Drop => {
                // Un glisser de la bande se termine sur une image entière.
                self.transport.seek(self.transport.pos.round());
                if let Some((_, _, before)) = self.drag_line.take() {
                    if before != self.doc {
                        self.follow_lines(&before);
                        self.history.push(before);
                        self.dirty = true;
                    }
                }
                if let Some((_, _, before)) = self.drag.take() {
                    if before != self.doc {
                        self.follow_lines(&before);
                        self.history.push(before);
                        self.dirty = true;
                    }
                }
            }
            Step(n) => {
                self.stop();
                self.goto((self.transport.frame() + n).max(0));
            }
            Context(t, f) => {
                self.leave_edit();
                self.track = t;
                self.goto(f);
            }
            Scroll(n) => self.transport.seek((self.transport.pos + n).max(0.0)),
            Zoom(k) => self.zoom_by(k),
        }
    }

    /// Aimant des plans : 8 pixels, en images au zoom courant.
    fn snap_tolerance(&self) -> i64 {
        (8.0 / self.settings.zoom).ceil() as i64
    }

    /// Zoom de la bande, gardé dans les réglages.
    pub fn zoom_by(&mut self, k: f32) {
        self.settings.zoom = (self.settings.zoom * k).clamp(1.0, 40.0);
        self.save_soon();
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.track_repeats(&mut raw.events);
        // Hors boîte de dialogue, le clavier appartient à l'application : egui ne doit pas
        // déplacer le focus avec Tab ou les flèches.
        if self.dialog.is_some() || ctx.wants_keyboard_input() {
            self.drop_held(&mut raw.events);
            return;
        }
        let (keys, rest) = std::mem::take(&mut raw.events).into_iter().partition(command::is_keyboard);
        raw.events = rest;
        self.keys.extend::<Vec<Event>>(keys);
    }

    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.dress(ctx);
        self.clear_status(ctx);
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if self.confirm_discard() {
                self.quitting = true;
            } else {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            self.dropped(&dropped);
        }
        #[cfg(target_os = "macos")]
        {
            let files = crate::mac::take_files();
            if !files.is_empty() {
                self.dropped(&files);
            }
            crate::mac::set_unsaved(self.dirty || self.editing.is_some());
            if crate::mac::take_quit() {
                self.run(Cmd::Quit, ctx);
            }
        }
        // La fenêtre s'affiche d'abord : ouvrir une vidéo peut prendre un moment.
        if let Some((n, f)) = self.pending.take() {
            if n < 2 {
                self.pending = Some((n + 1, f));
                ctx.request_repaint();
            } else {
                self.open_path(&f);
            }
        }
        if let Some(Ok(ok)) = self.ffmpeg.as_ref().map(|r| r.try_recv()) {
            self.ffmpeg = None;
            if !ok {
                self.say("FFmpeg est introuvable : la vidéo et le son ne fonctionneront pas.");
            }
        }
        self.poll_media();
        self.poll_waiting();
        self.poll_recut();
        self.chase_tick();
        if self.chase.is_some() || self.recut.is_some() {
            ctx.request_repaint_after(Duration::from_millis(15));
        }
        self.ddd_tick(ctx);
        self.update_wave();
        self.find_lines();
        self.tick();
        self.rec_tick();
        if let Some(i) = self.held_line() {
            let f = self.transport.frame();
            self.doc.extend_reaction(i, f);
        }
        if self.hold.is_some() && ctx.input(|i| !i.raw.focused) {
            self.release_hold();
        }
        self.handle_keys(ctx);
        self.publish();
        self.poll_update();
        self.autosave();
        if self.settings_due.is_some_and(|t| t <= Instant::now()) {
            self.settings_due = None;
            self.settings.save();
        }
        if let Some(e) = crate::settings::take_error() {
            self.say(format!("Les réglages n'ont pas pu être enregistrés. {e}"));
        }

        if let Some((t, n, last)) = &mut self.fps_count {
            *n += 1;
            if t.elapsed() >= Duration::from_secs(1) {
                (*t, *last, *n) = (Instant::now(), *n, 0);
            }
        }
        let fps = self.fps_count.map(|f| format!(" [{} i/s]", f.2)).unwrap_or_default();
        let title = format!("{}{} - Rythmeo{fps}", if self.unsaved() { "*" } else { "" }, self.stem());
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        self.main_window(ctx);
        self.control_window(ctx);
        self.actor_window(ctx);
        self.show_dialog(ctx);
        self.attend(ctx);

        if self.transport.playing() || self.drag.is_some() || self.drag_line.is_some() {
            ctx.request_repaint();
        } else if self.editing.is_some() || self.video_pending() || self.shot_job.is_some() || self.proxy_job.is_some() || self.opening_media.is_some() || !self.waiting.is_empty() || self.wave_growing() || self.rec.alive() {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if self.speller.get_mut().waiting > 0 {
            ctx.request_repaint_after(Duration::from_millis(50));
        } else if self.ddd.busy() {
            ctx.request_repaint_after(Duration::from_millis(200));
        } else {
            // Sauvegarde automatique et effacement des messages.
            ctx.request_repaint_after(Duration::from_secs(2));
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.close_takes();
        self.settings.save();
    }
}

impl Drop for App {
    /// En cas de plantage, le travail en cours devient une sauvegarde automatique.
    fn drop(&mut self) {
        if std::thread::panicking() && self.unsaved() {
            let _ = self.write_backup();
        }
    }
}
