//! Ouverture, enregistrement, imports, exports, sauvegarde automatique.

use crate::app::App;
use crate::command::Cmd;
use crate::dialogs::Dialog;
use crate::settings::{autosave_dir, proxy_dir};
use rythmeo_core::{detx, det, export, subtitles, Document};
use rythmeo_media::probe::{self, MediaInfo};
use rythmeo_media::{source, subs};
use rythmeo_media::video::VideoPlayer;
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Extensions proposées dans les boîtes d'ouverture ; tout autre fichier lisible par FFmpeg convient aussi.
const VIDEO: &[&str] = &[
    "mov", "mp4", "m4v", "avi", "mkv", "webm", "mpg", "mpeg", "mpe", "m2v", "m1v", "vob", "ts", "m2ts", "mts", "tp", "wmv", "asf",
    "flv", "f4v", "3gp", "3g2", "ogv", "ogm", "dv", "dif", "mxf", "gxf", "lxf", "rm", "rmvb", "divx", "nut", "ivf", "y4m", "h264", "264",
    "avc", "hevc", "h265", "265", "av1", "obu", "gif", "apng", "qt", "mod", "tod", "wtv", "dvr-ms", "mjpg", "mjpeg", "bik", "swf",
];
const AUDIO: &[&str] = &[
    "wav", "bwf", "w64", "rf64", "aif", "aiff", "aifc", "caf", "mp3", "mp2", "mpa", "m4a", "m4b", "aac", "ac3", "eac3", "ec3", "dts",
    "thd", "flac", "alac", "ogg", "oga", "opus", "spx", "wma", "mka", "wv", "ape", "tta", "tak", "au", "snd", "amr", "ra", "voc", "dsf", "dff", "mpc",
];

/// Ouvre la boîte dans ce dossier, s'il est connu.
pub fn starting(d: FileDialog, dir: Option<PathBuf>) -> FileDialog {
    match dir {
        Some(p) => d.set_directory(p),
        None => d,
    }
}

/// Choix d'une vidéo.
pub fn pick_video(dir: Option<PathBuf>) -> Option<PathBuf> {
    starting(FileDialog::new(), dir).add_filter("Vidéos", VIDEO).add_filter("Tous les fichiers", &["*"]).pick_file()
}

const SUBTITLES: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "ttml", "dfxp", "smi", "sbv", "lrc", "stl", "ttal"];

pub const VERSION: &str = concat!("rythmeo-", env!("CARGO_PKG_VERSION"));

pub fn read_document(path: &Path) -> Result<Document, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Impossible d'ouvrir le fichier « {} » : {e}", path.display()))?;
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("det")) {
        return det::load(&bytes).map_err(|e| e.to_string());
    }
    let text = detx::decode(&bytes);
    detx::load(&text, None).map_err(|e| format!("Le fichier n'est pas valide : {e}"))
}

/// Retrouve un média : chemin exact, puis même nom à côté du DetX, puis dernier dossier vidéo.
fn locate(media: &str, dir: Option<&Path>, video_dir: Option<&Path>) -> Option<PathBuf> {
    let p = PathBuf::from(media);
    if p.is_file() {
        return Some(p);
    }
    let name = media.rsplit(['\\', '/']).next().filter(|n| !n.is_empty())?;
    [dir, video_dir].into_iter().flatten().map(|d| d.join(name)).find(|p| p.is_file())
}

/// Écrit d'abord à côté puis remplace, pour ne jamais laisser un fichier à moitié écrit.
pub(crate) fn write_atomic(path: &Path, data: &str) -> Result<(), String> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    // Sur le disque pour de bon avant de remplacer : une coupure de courant laisse l'ancien ou le nouveau, jamais un fichier vide.
    let write = || {
        let mut f = std::fs::File::create(&tmp)?;
        std::io::Write::write_all(&mut f, data.as_bytes())?;
        f.sync_all()
    };
    write().and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Impossible d'enregistrer « {} » : {e}", path.display())
    })
}

pub fn ask(text: &str) -> bool {
    MessageDialog::new().set_title("Rythmeo").set_description(text).set_buttons(MessageButtons::YesNo).show() == MessageDialogResult::Yes
}

pub fn warn(text: &str) {
    MessageDialog::new().set_title("Rythmeo").set_level(MessageLevel::Warning).set_description(text).show();
}

impl App {
    /// Dossier du projet, sinon le dernier où un projet a été ouvert.
    pub fn project_dir(&self) -> Option<PathBuf> {
        self.path.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf).or_else(|| self.settings.last_dir.clone())
    }

    /// Dossier des images et des sons : celui de la vidéo ouverte, sinon celui du projet, sinon le dernier.
    pub fn media_dir(&self) -> Option<PathBuf> {
        let here = self.video.as_ref().map(|v| &v.source).or(self.path.as_ref()).and_then(|p| p.parent());
        here.map(Path::to_path_buf).or_else(|| self.settings.video_dir.clone()).or_else(|| self.settings.last_dir.clone())
    }

    /// Un fichier vient d'être écrit : la barre le dit, et propose de l'ouvrir.
    pub fn exported(&mut self, p: PathBuf) {
        self.say(format!("Exporté : {}", p.file_name().unwrap_or(p.as_os_str()).to_string_lossy()));
        self.last_file = Some(p.clone());
        self.to_open = Some(p);
    }

    /// Propose d'enregistrer. Faux si l'utilisateur annule.
    pub fn confirm_discard(&mut self) -> bool {
        self.leave_edit();
        if !self.dirty {
            return true;
        }
        match MessageDialog::new().set_title("Rythmeo").set_description("Enregistrer les modifications ?").set_buttons(MessageButtons::YesNoCancel).show() {
            MessageDialogResult::Yes => {
                self.save(false);
                !self.dirty
            }
            MessageDialogResult::No => true,
            _ => false,
        }
    }

    fn reset(&mut self, doc: Document, path: Option<PathBuf>) {
        self.stop();
        self.close_takes();
        self.doc = doc;
        self.doc_number += 1;
        self.path = path;
        self.history.clear();
        self.dirty = false;
        self.video = None;
        self.refresh_stems();
        self.opening_media = None;
        self.waiting.clear();
        self.actor_role = None;
        self.script_filter = Default::default();
        self.script_text.clear();
        self.unpick();
        self.finding = false;
        self.vi = false;
        self.refresh_audio();
        self.track = self.doc.header.last_track;
        self.transport.seek(self.doc.header.last_frame as f64);
        self.last_autosave = std::time::Instant::now();
        self.open_takes(None);
    }

    pub fn new_document(&mut self) {
        if self.confirm_discard() {
            self.reset(Document::new(), None);
        }
    }

    pub fn open_dialog(&mut self) {
        if !self.confirm_discard() {
            return;
        }
        let mut d = FileDialog::new().add_filter("Fichier DetX", &["detx", "det"]).add_filter("Tous les fichiers", &["*"]);
        if let Some(p) = &self.settings.last_dir {
            d = d.set_directory(p);
        }
        if let Some(p) = d.pick_file() {
            self.open_path(&p);
        }
    }

    pub fn open_backup(&mut self) {
        if !self.confirm_discard() {
            return;
        }
        let d = FileDialog::new().add_filter("Sauvegarde automatique", &["bak"]).set_directory(autosave_dir());
        if let Some(p) = d.pick_file() {
            self.open_path(&p);
        }
    }

    pub fn open_path(&mut self, path: &Path) {
        self.open_with(path, None);
    }

    /// Ouvre un projet ; `media`, déposé avec lui, remplace la vidéo qu'il connaît.
    fn open_with(&mut self, path: &Path, media: Option<&Path>) {
        let mut source = path.to_path_buf();
        if !path.extension().is_some_and(|e| e == "bak") {
            if let Some(b) = newer_backup(path) {
                if ask("Un fichier plus récent a été enregistré automatiquement lors d'une précédente session. Voulez-vous l'ouvrir ?") {
                    source = b;
                }
            }
        }
        match read_document(&source) {
            Err(e) => {
                warn(&e);
                self.settings.recent.retain(|r| r != path);
            }
            Ok(doc) => {
                let is_detx = source.extension().is_some_and(|e| e.eq_ignore_ascii_case("detx"));
                // Sauvegardes et .det s'ouvrent comme des documents sans nom.
                self.reset(doc, is_detx.then(|| source.clone()));
                self.dirty = !is_detx;
                if is_detx {
                    self.settings.add_recent(source.clone());
                    crate::native::remember(&source);
                    self.last_file = None;
                }
                self.settings.last_dir = path.parent().map(Path::to_path_buf);
                self.settings.save();
                if std::fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
                    self.say("Le fichier est protégé en écriture : enregistrez-le sous un autre nom.");
                }
                match media {
                    Some(m) => self.set_video(m, true),
                    None => self.load_linked_video(path.parent()),
                }
            }
        }
    }

    fn load_linked_video(&mut self, dir: Option<&Path>) {
        let v = self.doc.header.video.clone();
        if v.is_empty() {
            return;
        }
        match locate(&v, dir, self.settings.video_dir.as_deref()) {
            Some(p) => self.set_video(&p, false),
            None => {
                if ask(&format!("Impossible d'ouvrir la séquence « {v} » associée à ce fichier. Voulez-vous la chercher vous-même ?")) {
                    self.open_video();
                }
            }
        }
    }

    pub fn open_video(&mut self) {
        let d = starting(FileDialog::new(), self.media_dir())
            .add_filter("Vidéo et son", &[VIDEO, AUDIO].concat())
            .add_filter("Vidéo", VIDEO)
            .add_filter("Son", AUDIO)
            .add_filter("Tous les fichiers", &["*"]);
        if let Some(p) = d.pick_file() {
            self.settings.video_dir = p.parent().map(Path::to_path_buf);
            self.set_video(&p, true);
        }
    }

    /// `adopt` : l'utilisateur choisit ce média, le document est modifié en conséquence.
    /// L'examen se fait en arrière-plan ; voir `poll_media`.
    pub fn set_video(&mut self, path: &Path, adopt: bool) {
        self.stop();
        self.media_turn += 1;
        let (tx, rx) = std::sync::mpsc::channel();
        let p = path.to_path_buf();
        std::thread::spawn(move || {
            let _ = tx.send(source::examine(&p, &proxy_dir()));
        });
        self.opening_media = Some((path.to_path_buf(), adopt, rx));
    }

    /// Termine l'ouverture d'un média quand son examen est prêt.
    pub fn poll_media(&mut self) {
        let Some(media) = self.opening_media.as_ref().and_then(|m| m.2.try_recv().ok()) else { return };
        let (path, adopt, _) = self.opening_media.take().unwrap();
        match media {
            source::Media::Video { file, info } => self.show_video(&path, &file, &info, adopt),
            source::Media::Prepare { info, why } => self.prepare_video(&path, info, adopt, why),
            source::Media::Sound => self.set_audio(&path),
            source::Media::Unreadable(e) => warn(&e),
        }
    }

    /// Prépare une copie de travail, puis l'ouvre (voir la boîte « Préparation de la vidéo »).
    pub fn start_proxy(&mut self, path: &Path, adopt: bool, why: &'static str) {
        let (p, turn) = (path.to_path_buf(), self.media_turn);
        let file = p.clone();
        self.later(move || probe::probe_video(&file), move |app, info| match info {
            _ if app.media_turn != turn => {}
            Ok(info) => app.prepare_video(&p, info, adopt, why),
            Err(e) => warn(&e),
        });
    }

    fn prepare_video(&mut self, path: &Path, info: MediaInfo, adopt: bool, why: &'static str) {
        self.stop();
        match source::prepare(path, &info, &source::proxy_path(&proxy_dir(), path)) {
            Err(e) => warn(&e),
            Ok(job) => {
                self.leave_edit();
                self.proxy_job = Some(job);
                self.dialog = Some(Dialog::Preparing { path: path.to_path_buf(), adopt, why, done: 0.0, total: info.duration });
            }
        }
    }

    /// Ouvre `file` (le média ou sa copie de travail) comme image du document.
    pub fn show_video(&mut self, path: &Path, file: &Path, info: &MediaInfo, adopt: bool) {
        if file == path {
            return self.play_video(path, file, Ok(info.clone()), info, adopt);
        }
        let (path, file, info, turn) = (path.to_path_buf(), file.to_path_buf(), info.clone(), self.media_turn);
        let copy = file.clone();
        self.later(move || probe::probe_video(&copy), move |app, read| {
            if app.media_turn == turn {
                app.play_video(&path, &file, read, &info, adopt);
            }
        });
    }

    /// `read` : ce que contient `file` ; `info` : ce que contient l'original.
    fn play_video(&mut self, path: &Path, file: &Path, read: Result<MediaInfo, String>, info: &MediaInfo, adopt: bool) {
        let height = if self.settings.high_quality { 1080 } else { 540 };
        let opened = read.and_then(|mut i| {
            // La copie ne garde pas forcément le timecode ni les noms de pistes.
            i.timecode = info.timecode.clone();
            i.audio_tracks = info.audio_tracks.clone();
            VideoPlayer::with_info(file, i, height, self.deinterlace)
        });
        match opened {
            Err(e) => warn(&e),
            Ok(mut v) => {
                v.source = path.to_path_buf();
                let empty = self.doc.lines.is_empty() && self.doc.loops.is_empty() && self.doc.shots.is_empty();
                if adopt {
                    let before = self.doc.clone();
                    self.doc.header.video = path.display().to_string();
                    if empty {
                        // Le timecode inscrit dans la vidéo devient le timestamp du document.
                        self.doc.header.timestamp = v.info.start_frame(self.doc.rate);
                        self.transport.seek(self.doc.header.timestamp as f64);
                    }
                    if self.doc != before {
                        self.history.push(before);
                        self.dirty = true;
                    }
                }
                self.audio_track = 0;
                self.video = Some(v);
                self.refresh_stems();
                self.refresh_audio();
            }
        }
    }

    /// Relance le décodeur vidéo après un changement d'option.
    pub fn reload_video(&mut self) {
        if let Some(p) = self.video.as_ref().map(|v| v.source.clone()) {
            self.set_video(&p, false);
        }
    }

    pub fn open_audio(&mut self) {
        // Le son d'une vidéo convient aussi.
        let d = starting(FileDialog::new(), self.media_dir()).add_filter("Son", AUDIO).add_filter("Vidéo", VIDEO).add_filter("Tous les fichiers", &["*"]);
        if let Some(p) = d.pick_file() {
            let file = p.clone();
            self.later(move || probe::has_audio(&file), move |app, ok| {
                if ok {
                    app.set_audio(&p);
                } else {
                    warn("Impossible d'ouvrir le fichier audio associé.");
                }
            });
        }
    }

    fn set_audio(&mut self, path: &Path) {
        self.edit(|d| {
            d.header.audio = path.display().to_string();
            Ok(())
        });
        self.vi = true;
        self.refresh_audio();
        self.say(format!("Son associé : {}", path.display()));
    }

    /// Met à jour le fichier audio VI et sa référence temporelle.
    pub fn refresh_audio(&mut self) {
        let a = self.doc.header.audio.clone();
        let dir = self.path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf));
        self.audio_file = (!a.is_empty()).then(|| locate(&a, dir.as_deref(), self.settings.video_dir.as_deref())).flatten();
        self.audio_ref = self.audio_file.as_deref().and_then(rythmeo_media::bwf::time_reference);
        if !a.is_empty() && self.audio_file.is_none() {
            self.say(format!("Fichier audio introuvable : {a}"));
        }
        if self.audio_file.is_none() {
            self.vi = false;
        }
    }

    pub fn save(&mut self, save_as: bool) {
        self.leave_edit();
        let path = match self.path.clone().filter(|_| !save_as) {
            Some(p) => Some(p),
            None => self.save_dialog(""),
        };
        let Some(path) = path else { return };
        self.doc.header.last_frame = self.transport.frame();
        self.doc.header.last_track = self.track;
        match write_atomic(&path, &detx::store(&self.doc, VERSION)) {
            Ok(()) => {
                self.dirty = false;
                self.settings.add_recent(path.clone());
                crate::native::remember(&path);
                self.last_file = Some(path.clone());
                self.settings.last_dir = path.parent().map(Path::to_path_buf);
                self.settings.save();
                self.say(format!("Enregistré : {}", path.display()));
                self.path = Some(path);
                self.takes_saved();
            }
            Err(e) => warn(&e),
        }
    }

    pub fn save_copy(&mut self) {
        self.leave_edit();
        let prefix = if self.settings.prefix_copies { "Copie de " } else { "" };
        if let Some(p) = self.save_dialog(prefix) {
            match write_atomic(&p, &detx::store(&self.doc, VERSION)) {
                Ok(()) => self.say(format!("Copie enregistrée : {}", p.display())),
                Err(e) => warn(&e),
            }
        }
    }

    pub fn stem(&self) -> String {
        self.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned())
            .or_else(|| Some(self.doc.header.title.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "_")).filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "Sans titre".into())
    }

    fn save_dialog(&self, prefix: &str) -> Option<PathBuf> {
        let mut d = FileDialog::new().add_filter("Fichier DetX", &["detx"]).set_file_name(format!("{prefix}{}.detx", self.stem()));
        if let Some(p) = &self.settings.last_dir {
            d = d.set_directory(p);
        }
        d.save_file()
    }

    pub fn autosave(&mut self) {
        let due = std::time::Duration::from_secs(self.settings.autosave_minutes.max(1) as u64 * 60);
        if !self.settings.autosave || self.last_autosave.elapsed() < due || !self.unsaved() {
            return;
        }
        self.last_autosave = std::time::Instant::now();
        match self.write_backup() {
            Ok(()) => prune_backups(&autosave_dir(), &self.stem()),
            Err(e) => self.say(format!("Échec de la sauvegarde automatique : {e}")),
        }
    }

    /// Écrit une sauvegarde horodatée du document en cours.
    pub fn write_backup(&self) -> Result<(), String> {
        let now = time::OffsetDateTime::now_utc().to_offset(*CLOCK.get().unwrap_or(&time::UtcOffset::UTC));
        let stamp = now.format(time::macros::format_description!("[year]-[month]-[day] [hour]h[minute]")).unwrap_or_default();
        let dir = autosave_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut doc = self.doc.clone();
        doc.header.last_frame = self.transport.frame();
        write_atomic(&dir.join(format!("{} {stamp}.detx.bak", self.stem())), &detx::store(&doc, VERSION))
    }

    pub fn import_detection(&mut self) {
        let Some(p) = starting(FileDialog::new(), self.project_dir()).add_filter("Fichier DetX", &["detx", "det"]).pick_file() else { return };
        match read_document(&p) {
            Err(e) => warn(&e),
            Ok(o) => {
                if let Some((added, skipped)) = self.edit(|d| Ok(d.import_detection(o))) {
                    self.say(match skipped {
                        0 => format!("{added} phrases importées."),
                        n => format!("{added} phrases importées, {n} ignorées faute de piste libre."),
                    });
                }
            }
        }
    }

    /// Lit des sous-titres et ouvre la boîte d'import. Sans chemin, demande le fichier.
    pub fn import_subtitles(&mut self, path: Option<&Path>) {
        let path = match path {
            Some(p) => p.to_path_buf(),
            None => {
                let d = starting(FileDialog::new(), self.project_dir())
                    .add_filter("Sous-titres ou vidéo", &[SUBTITLES, VIDEO].concat())
                    .add_filter("Sous-titres", SUBTITLES)
                    .add_filter("Tous les fichiers", &["*"]);
                let Some(p) = d.pick_file() else { return };
                p
            }
        };
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if subs::PLAIN.contains(&ext.as_str()) {
            let bytes = std::fs::read(&path).map_err(|e| format!("Impossible d'ouvrir « {} » : {e}", path.display()));
            return self.read_cues(&path, bytes);
        }
        self.say("Lecture des sous-titres de la vidéo…");
        let file = path.clone();
        self.later(move || subs::extract(&file), move |app, bytes| app.read_cues(&path, bytes));
    }

    fn read_cues(&mut self, path: &Path, bytes: Result<Vec<u8>, String>) {
        match bytes.map(|b| subtitles::parse(&detx::decode(&b))) {
            Err(e) => warn(&e),
            Ok(cues) if cues.is_empty() => warn("Aucun sous-titre lisible dans ce fichier."),
            Ok(cues) => self.open_dialog_window(Dialog::subtitles(path, cues)),
        }
    }

    pub fn export_ttal(&mut self, lang: &str, original: &str) {
        let (t, left) = rythmeo_core::ttal::store(&self.doc, lang, original);
        if left > 0 {
            self.say(format!("Phrases sans fin ou sans texte laissées de côté : {left}."));
        }
        self.export("TTAL", "Script TTAL", "ttal", move |_| t);
    }

    pub fn export_script(&mut self, opt: &export::ScriptOptions) {
        let suffix = match (opt.script != export::ScriptKind::None, opt.crosstab) {
            (true, true) => "CROISILLE ET SCRIPT",
            (true, false) => "SCRIPT",
            (false, true) => "CROISILLE",
            _ => "ROLES",
        };
        let rtf = export::script_rtf(&self.doc, opt, &format!("Rythmeo {VERSION}"));
        self.export(suffix, "Fichier RTF", "rtf", move |_| rtf);
    }

    /// Un script par rôle qui parle, dans le dossier choisi.
    pub fn export_scripts(&mut self, opt: &export::ScriptOptions) {
        let files = self.role_scripts(opt);
        if files.is_empty() {
            return self.say("Aucune phrase n'a de rôle : pas de script à exporter.");
        }
        let start = self.settings.export_dir.clone().or(self.project_dir());
        let Some(dir) = starting(FileDialog::new(), start).pick_folder() else { return };
        let there = files.iter().filter(|f| dir.join(&f.0).exists()).count();
        if there > 0 && !ask(&format!("{} dans ce dossier. Remplacer ?", rythmeo_core::count(there, "script existant"))) {
            return;
        }
        self.settings.export_dir = Some(dir.clone());
        self.settings.save();
        for (name, rtf) in &files {
            if let Err(e) = write_atomic(&dir.join(name), rtf) {
                return warn(&e);
            }
        }
        self.say(format!("{} dans « {} ».", rythmeo_core::count(files.len(), "script exporté"), dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy()));
        self.last_file = Some(dir.join(&files[0].0));
    }

    /// Nom de fichier et contenu du script de chaque rôle qui parle.
    pub fn role_scripts(&self, opt: &export::ScriptOptions) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for r in self.doc.roles.iter().filter(|r| self.doc.lines.iter().any(|l| l.role.as_ref() == Some(&r.id))) {
            let base = format!("{} - SCRIPT - {}", self.stem(), rythmeo_media::dub::file_name(&r.name));
            // Deux rôles peuvent donner le même nom de fichier, majuscules à part.
            let name = (1..).map(|n| if n == 1 { format!("{base}.rtf") } else { format!("{base} ({n}).rtf") })
                .find(|n| out.iter().all(|o| o.0.to_lowercase() != n.to_lowercase())).unwrap();
            let opt = export::ScriptOptions { role: Some(r.id.clone()), ..opt.clone() };
            out.push((name, export::script_rtf(&self.doc, &opt, &format!("Rythmeo {VERSION}"))));
        }
        out
    }

    pub fn export_subtitles(&mut self) {
        let (txt, srt) = (export::subtitles_txt(&self.doc), export::subtitles_srt(&self.doc));
        let ass = export::subtitles_ass(&self.doc);
        self.export("SOUS-TITRE", "Sous-titres", "txt,srt,ass", move |p| match p.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
            Some("srt") => srt,
            Some("ass") => ass,
            _ => txt,
        });
    }

    pub fn save_stats(&mut self, rows: &[rythmeo_core::stats::RoleStats]) {
        // Avec BOM : sans lui, Excel lit mal les accents.
        let t = format!("\u{feff}{}", rythmeo_core::stats::table(&self.doc, rows, ';'));
        self.export("STATISTIQUES", "Tableau", "csv", move |_| t);
    }

    pub(crate) fn export(&mut self, suffix: &str, filter: &str, exts: &str, content: impl FnOnce(&Path) -> String) {
        let exts: Vec<&str> = exts.split(',').collect();
        let mut d = FileDialog::new().set_file_name(format!("{} - {suffix}.{}", self.stem(), exts[0]));
        for e in &exts {
            d = d.add_filter(format!("{filter} (*.{e})"), &[*e]);
        }
        d = starting(d, self.settings.export_dir.clone().or(self.project_dir()));
        let Some(p) = d.save_file() else { return };
        self.settings.export_dir = p.parent().map(Path::to_path_buf);
        self.settings.save();
        match write_atomic(&p, &content(&p)) {
            Err(e) => warn(&e),
            Ok(()) => self.exported(p),
        }
    }

    /// Fichiers déposés ensemble : un projet et sa vidéo s'ouvrent tous les deux.
    pub fn dropped(&mut self, paths: &[PathBuf]) {
        let ext = |p: &Path| p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let project = paths.iter().find(|p| ["detx", "det", "bak"].contains(&ext(p).as_str()));
        let media = paths.iter().find(|p| VIDEO.contains(&ext(p).as_str())).or_else(|| paths.iter().find(|p| AUDIO.contains(&ext(p).as_str())));
        let taken = match (project, media) {
            (Some(p), Some(m)) => {
                if self.confirm_discard() {
                    self.open_with(p, Some(m));
                }
                2
            }
            _ => {
                if let Some(p) = project.or(media).or(paths.first()) {
                    self.dropped_one(p);
                }
                1
            }
        };
        if paths.len() > taken {
            self.say("Un projet et une vidéo à la fois : les autres fichiers déposés sont laissés de côté.");
        }
    }

    fn dropped_one(&mut self, path: &Path) {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        match ext.as_str() {
            e if SUBTITLES.contains(&e) => self.import_subtitles(Some(path)),
            "detx" | "det" | "bak" => {
                if self.confirm_discard() {
                    self.open_path(path);
                }
            }
            _ => self.set_video(path, true),
        }
    }

    pub fn recent_menu(&self, ui: &mut eframe::egui::Ui, out: &mut Vec<Cmd>) {
        if self.settings.recent.is_empty() {
            crate::views::note(ui, "Aucun");
        }
        for (p, here) in self.settings.recent.iter().zip(self.recent_present()) {
            let (name, folder) = recent_label(p);
            let mut t = eframe::egui::text::LayoutJob::default();
            let style = ui.style();
            t.append(&name, 0.0, eframe::egui::TextFormat { color: style.visuals.text_color(), ..Default::default() });
            let small = eframe::egui::FontId::proportional(11.0);
            t.append(&shorter(&folder, 44), 10.0, eframe::egui::TextFormat { font_id: small, color: crate::views::note_color(style.visuals.dark_mode), ..Default::default() });
            // Un fichier déplacé ou effacé reste dans la liste, grisé.
            let b = ui.add_enabled(here, eframe::egui::Button::new(t));
            let b = if here { b.on_hover_text(p.display().to_string()) } else { b.on_disabled_hover_text(format!("Introuvable : {}", p.display())) };
            if b.clicked() {
                out.push(Cmd::OpenPath(p.clone()));
                ui.close_menu();
            }
        }
    }
}

impl App {
    /// Présence des fichiers récents. Vérifiée au plus toutes les cinq secondes, pas à chaque image : un lecteur
    /// réseau hors ligne mettrait des secondes à répondre. Un chemin réseau (\\serveur) n'est pas interrogé.
    pub fn recent_present(&self) -> Vec<bool> {
        let mut seen = self.recent_seen.borrow_mut();
        let fresh = seen.as_ref().is_some_and(|(t, list, _)| t.elapsed() < Duration::from_secs(5) && *list == self.settings.recent);
        if !fresh {
            let here = self.settings.recent.iter().map(|p| {
                let s = p.to_string_lossy();
                s.starts_with(r"\\") || s.starts_with("//") || p.exists()
            }).collect();
            *seen = Some((Instant::now(), self.settings.recent.clone(), here));
        }
        seen.as_ref().unwrap().2.clone()
    }
}

/// Nom d'un fichier récent, puis son dossier.
fn recent_label(p: &Path) -> (String, String) {
    let name = p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
    (name, p.parent().map(|d| d.display().to_string()).unwrap_or_default())
}

/// Fin d'un chemin trop long : ses derniers dossiers disent mieux où l'on est que les premiers.
fn shorter(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max { s.into() } else { format!("…{}", s.chars().skip(n + 1 - max).collect::<String>()) }
}

/// Sauvegardes d'un document, de la plus ancienne à la plus récente.
fn backups(dir: &Path, stem: &str) -> Vec<(SystemTime, PathBuf)> {
    let prefix = format!("{stem} ");
    let mut v: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        // « nom AAAA-MM-JJ HHhMM.detx.bak » : la suite du nom doit être exactement l'horodatage.
        let rest = name.strip_prefix(&prefix)?.strip_suffix(".detx.bak")?;
        (rest.chars().count() == 16 && rest.starts_with(|c: char| c.is_ascii_digit())).then_some(())?;
        Some((e.metadata().ok()?.modified().ok()?, e.path()))
    }).collect();
    v.sort();
    v
}

/// Garde les 30 dernières sauvegardes d'un document.
fn prune_backups(dir: &Path, stem: &str) {
    let v = backups(dir, stem);
    for (_, p) in &v[..v.len().saturating_sub(30)] {
        let _ = std::fs::remove_file(p);
    }
}

/// Sauvegarde automatique plus récente que le fichier.
fn newer_backup(path: &Path) -> Option<PathBuf> {
    let saved = std::fs::metadata(path).ok()?.modified().ok()?;
    backups(&autosave_dir(), &path.file_stem()?.to_string_lossy()).pop().filter(|b| b.0 > saved).map(|b| b.1)
}

/// Date et heure locales : AAAA-MM-JJ, HH:MM:SS.
pub fn today() -> (String, String) {
    let now = time::OffsetDateTime::now_utc().to_offset(*CLOCK.get().unwrap_or(&time::UtcOffset::UTC));
    (now.format(time::macros::format_description!("[year]-[month]-[day]")).unwrap_or_default(), now.format(time::macros::format_description!("[hour]:[minute]:[second]")).unwrap_or_default())
}

static CLOCK: std::sync::OnceLock<time::UtcOffset> = std::sync::OnceLock::new();

/// Retient l'heure locale : hors de Windows, elle ne se lit sûrement qu'avec un seul fil.
pub fn init_clock() {
    let _ = CLOCK.set(time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_backups_are_pruned_and_others_kept() {
        let d = std::env::temp_dir().join(format!("rythmeo-bak-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for i in 0..40 {
            std::fs::write(d.join(format!("film 2026-01-01 10h{i:02}.detx.bak")), "x").unwrap();
        }
        for n in ["film long 2026-01-01 10h00.detx.bak", "film perso.detx.bak", "film.detx"] {
            std::fs::write(d.join(n), "x").unwrap();
        }
        prune_backups(&d, "film");
        assert_eq!(backups(&d, "film").len(), 30);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 33);
        std::fs::remove_dir_all(d).unwrap();
    }
}

#[cfg(test)]
mod recent_tests {
    use super::*;

    #[test]
    fn a_recent_file_shows_its_name_first() {
        assert_eq!(recent_label(Path::new("C:/a/b/Film.detx")), ("Film.detx".to_string(), "C:/a/b".to_string()));
        assert_eq!((shorter("C:/a/b", 6).as_str(), shorter("C:/été/projets", 8).as_str()), ("C:/a/b", "…projets"));
        assert_eq!(recent_label(Path::new("Film.detx")), ("Film.detx".to_string(), String::new()));
    }
}
