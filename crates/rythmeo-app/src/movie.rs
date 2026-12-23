//! Export du film : réglages, boîte et préparation.

use crate::app::App;
use crate::dialogs::{buttons, Answer, Dialog};
use crate::files::warn;
use crate::rythmo;
use eframe::egui::{self, Color32, FontId, TextureHandle, Ui};
use rfd::FileDialog;
use rythmeo_core::{export, overlay};
use rythmeo_media::dub::file_name;
use rythmeo_media::movie::{self, Bed, Fonts, Movie, Picture, Quality, Sound};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

/// Réglages gardés d'un export à l'autre.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Pistes de son : doublage, son d'origine, voix seules.
    pub mix: bool,
    pub original: bool,
    pub voices: bool,
    pub bed: Under,
    /// Volume du film sous les voix, en décibels.
    pub bed_db: i32,
    pub subtitles: Subtitles,
    pub names: bool,
    pub band: BandAt,
    pub timecode: bool,
    pub shape: Shape,
    /// Décompte avant le film, en secondes.
    pub countdown: u32,
    /// Hauteur de l'image ; 0 : celle du film.
    pub height: u32,
    /// 0 légère, 1 bonne, 2 très bonne, 3 ProRes.
    pub quality: u8,
}

impl Default for Options {
    fn default() -> Self {
        Options { mix: true, original: true, voices: false, bed: Under::Vi, bed_db: 0, subtitles: Subtitles::Track, names: false, band: BandAt::None, timecode: false, shape: Shape::Film, countdown: 0, height: 0, quality: 1 }
    }
}

/// Son du film sous les voix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Under {
    Vi,
    Background,
    Vo,
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Subtitles {
    None,
    Track,
    Burned,
    File,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BandAt {
    None,
    Below,
    Over,
}

/// Format de l'image exportée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    Film,
    /// 9:16, pour un téléphone.
    Tall,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Film,
    Loop,
    Passage,
}

pub struct Form {
    pub opt: Options,
    pub part: Part,
    pub from: String,
    pub to: String,
    /// Ce FFmpeg sait écrire dans l'image.
    draws: bool,
    /// Pour mesurer les textes de la bande.
    ctx: egui::Context,
    pub preview: Preview,
}

/// Image de l'export à la tête de lecture, refaite quand un réglage change.
#[derive(Default)]
pub struct Preview {
    /// Réglages de la dernière image demandée.
    asked: Option<Options>,
    coming: Option<Receiver<Result<(usize, usize, Vec<u8>), String>>>,
    pub seen: Option<Result<TextureHandle, String>>,
}

impl Preview {
    /// Vrai si l'image montrée est celle de ces réglages.
    #[cfg(test)]
    pub fn settled(&self, o: &Options) -> bool {
        self.coming.is_none() && self.asked.as_ref().is_some_and(|a| a.shape == o.shape && a.band == o.band)
    }
}

/// Place de l'aperçu dans la boîte.
const ROOM: (u32, u32) = (300, 420);

impl Options {
    /// Vrai si l'image doit être réencodée.
    fn redraws(&self) -> bool {
        self.band != BandAt::None || self.subtitles == Subtitles::Burned || self.timecode || self.shape != Shape::Film || self.countdown > 0 || self.height > 0 || self.quality == 3
    }
}

fn even(x: f64) -> u32 {
    ((x / 2.0).round() as u32 * 2).max(2)
}

impl App {
    pub fn export_movie(&mut self, ctx: &egui::Context) {
        if self.video.is_none() {
            return self.say("Aucune vidéo à exporter.");
        }
        if self.rec.job.is_some() {
            return self.say("Un export est déjà en cours.");
        }
        self.leave_edit();
        self.stop();
        let mut opt = self.settings.movie.clone();
        // Le son gardé de la dernière fois n'existe pas toujours dans ce projet.
        if self.bed(opt.bed).is_none() && opt.bed != Under::Nothing {
            opt.bed = [Under::Vi, Under::Background, Under::Vo].into_iter().find(|b| self.bed(*b).is_some()).unwrap_or(Under::Nothing);
        }
        let draws = movie::can_draw();
        if !draws {
            // Réglages gardés d'un FFmpeg plus complet.
            (opt.band, opt.timecode, opt.countdown) = (BandAt::None, false, 0);
            if opt.subtitles == Subtitles::Burned {
                opt.subtitles = Subtitles::Track;
            }
        }
        let end = self.doc.header.timestamp + (self.film().duration * self.fps()).round() as i64;
        let (from, to) = (self.doc.rate.format(self.transport.frame().max(self.doc.header.timestamp)), self.doc.rate.format(end));
        self.open_dialog_window(Dialog::Movie(Box::new(Form { opt, part: Part::Film, from, to, draws, ctx: ctx.clone(), preview: Preview::default() })));
    }

    fn bed(&self, b: Under) -> Option<Bed> {
        match b {
            Under::Vi => self.film_sound(true),
            Under::Background => self.stems.as_ref().map(|s| (s.rest.clone(), 0, s.offset)),
            Under::Vo => self.vo_sound().and_then(|(_, track, offset)| Some((self.video.as_ref()?.source.clone(), track, offset))),
            Under::Nothing => None,
        }
    }

    /// Le compteur incrusté suit les images de la vidéo : il faut la cadence du document.
    fn same_rate(&self) -> bool {
        self.video.as_ref().is_some_and(|v| (v.info.fps() - self.fps()).abs() < 0.005)
    }

    /// Passage à exporter, en images du document. `None` : tout le film.
    fn part(&self, f: &Form) -> Result<Option<(i64, i64)>, String> {
        let start = self.doc.header.timestamp;
        let end = start + (self.film().duration * self.fps()).round() as i64;
        let (a, b) = match f.part {
            Part::Film => return Ok(None),
            Part::Loop => {
                let i = self.doc.loops.iter().rposition(|l| l.frame <= self.transport.frame()).ok_or("Placez-vous d'abord dans une boucle.")?;
                (self.doc.loops[i].frame, self.doc.loop_end(i).unwrap_or(end))
            }
            Part::Passage => {
                let read = |s: &str| self.doc.rate.parse(s).ok_or(format!("« {s} » n'est pas un timecode."));
                (read(&f.from)?, read(&f.to)?)
            }
        };
        let (a, b) = (a.max(start), b.min(end));
        if b <= a { Err("Ce passage est vide ou hors du film.".into()) } else { Ok(Some((a, b))) }
    }

    pub fn movie_dialog(&mut self, ui: &mut Ui, f: &mut Form) -> Answer {
        let mut a = Answer::None;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| a = self.movie_options(ui, f));
            ui.separator();
            ui.vertical(|ui| self.movie_preview(ui, f));
        });
        a
    }

    fn movie_preview(&self, ui: &mut Ui, f: &mut Form) {
        let p = &mut f.preview;
        if let Some(r) = p.coming.as_ref().and_then(|c| c.try_recv().ok()) {
            p.coming = None;
            p.seen = Some(r.map(|(w, h, px)| ui.ctx().load_texture("apercu-export", egui::ColorImage::from_rgba_unmultiplied([w, h], &px), Default::default())));
        }
        // Une image à la fois ; ce qui ne change pas l'image ne la refait pas.
        let o = Options { mix: false, original: false, voices: false, bed: Under::Nothing, bed_db: 0, countdown: 0, quality: 0, ..f.opt.clone() };
        if let Some(v) = self.video.as_ref().filter(|_| p.coming.is_none() && p.asked.as_ref() != Some(&o)) {
            let at = self.film_time(self.transport.frame() as f64).clamp(0.0, (self.film().duration - 0.1).max(0.0));
            let first = self.transport.frame().max(self.doc.header.timestamp);
            let (picture, fonts) = self.picture(&o, (at, at + 1.0), first, &f.ctx);
            let (file, at) = (v.source.clone(), at + v.info.video_start);
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(movie::preview(&file, at, &picture, &fonts, ROOM));
                ctx.request_repaint();
            });
            (p.asked, p.coming) = (Some(o), Some(rx));
        }
        ui.set_width(ROOM.0 as f32);
        ui.strong("Aperçu, à la tête de lecture");
        match &p.seen {
            Some(Ok(t)) => {
                let r = ui.image(t);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, "Aperçu de l'image exportée"));
            }
            Some(Err(e)) => {
                crate::views::note(ui, e);
            }
            None => {
                crate::views::note(ui, "Préparation…");
            }
        }
    }

    fn movie_options(&mut self, ui: &mut Ui, f: &mut Form) -> Answer {
        ui.set_width(500.0);
        let kept = self.rec.kept().len();
        let has_sound = self.vo_sound().is_some();
        let (o, mut off) = (&mut f.opt, false);
        ui.strong("Pistes de son");
        ui.add_enabled_ui(kept > 0, |ui| {
            ui.checkbox(if kept > 0 { &mut o.mix } else { &mut off }, "Doublage : le film et les voix enregistrées");
        });
        if o.mix && kept > 0 {
            ui.indent("sous-les-voix", |ui| {
                ui.horizontal(|ui| {
                    ui.label("Sous les voix :");
                    for (b, t) in [(Under::Vi, "VI"), (Under::Background, "fond seul (DDD)"), (Under::Vo, "VO"), (Under::Nothing, "rien")] {
                        if b == Under::Nothing || self.bed(b).is_some() {
                            ui.selectable_value(&mut o.bed, b, t);
                        }
                    }
                });
                if o.bed != Under::Nothing {
                    ui.horizontal(|ui| {
                        let l = ui.label("Volume du film :");
                        ui.add(egui::Slider::new(&mut o.bed_db, -30..=0).suffix(" dB")).labelled_by(l.id);
                    });
                }
            });
        }
        ui.add_enabled_ui(has_sound, |ui| ui.checkbox(if has_sound { &mut o.original } else { &mut off }, "Son d'origine de la vidéo"));
        ui.add_enabled_ui(kept > 0, |ui| ui.checkbox(if kept > 0 { &mut o.voices } else { &mut off }, "Voix enregistrées seules"));
        if kept == 0 {
            crate::views::note(ui, "Pour exporter des voix, enregistrez et gardez au moins une prise.");
        }
        if kept > 0 && (o.mix || o.voices) && ui.checkbox(&mut self.settings.rec_level, "Niveler les voix").on_hover_text("Amène chaque prise à -16 LUFS.").changed() {
            self.settings.save();
        }
        let tracks = [(o.mix && kept > 0), (o.original && has_sound), (o.voices && kept > 0)].iter().filter(|x| **x).count();
        crate::views::note(ui, match tracks {
            0 => "La vidéo sera muette.",
            1 => "Le fichier aura une seule piste.",
            _ => "Une piste par case cochée : la première s'entend d'abord, les autres se choisissent dans le lecteur.",
        });

        ui.add_space(8.0);
        ui.strong("Sous-titres de la bande rythmo");
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut o.subtitles, Subtitles::None, "aucun");
            ui.selectable_value(&mut o.subtitles, Subtitles::Track, "à activer dans le lecteur");
            ui.add_enabled_ui(f.draws, |ui| ui.selectable_value(&mut o.subtitles, Subtitles::Burned, "dans l'image"));
            ui.selectable_value(&mut o.subtitles, Subtitles::File, "fichier SRT à côté");
        });
        if o.subtitles != Subtitles::None {
            ui.checkbox(&mut o.names, "Avec le nom des rôles");
        }

        ui.add_space(8.0);
        ui.strong("Image");
        ui.add_enabled_ui(f.draws, |ui| {
            ui.horizontal(|ui| {
                ui.label("Bande rythmo :");
                for (b, t) in [(BandAt::None, "sans"), (BandAt::Below, "sous l'image"), (BandAt::Over, "sur l'image")] {
                    ui.selectable_value(&mut o.band, b, t);
                }
            });
            ui.horizontal(|ui| {
                ui.label("Décompte avant le film :");
                for (n, t) in [(0, "sans"), (3, "3 s"), (5, "5 s")] {
                    ui.selectable_value(&mut o.countdown, n, t);
                }
            });
            ui.add_enabled_ui(self.same_rate(), |ui| ui.checkbox(&mut o.timecode, "Timecode dans l'image").on_disabled_hover_text("La vidéo et le document n'ont pas la même cadence."));
        });
        if !f.draws {
            crate::views::note(ui, "Ce FFmpeg ne sait pas écrire dans l'image : ni bande, ni décompte, ni timecode, ni sous-titres incrustés.");
        }
        ui.horizontal(|ui| {
            ui.label("Format :");
            for (s, t) in [(Shape::Film, "celui du film"), (Shape::Tall, "vertical 9:16"), (Shape::Square, "carré")] {
                ui.selectable_value(&mut o.shape, s, t);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Taille :");
            let own = self.video.as_ref().map_or(0, |v| v.info.height);
            ui.selectable_value(&mut o.height, 0, "d'origine");
            for h in [1080, 720, 480] {
                ui.add_enabled_ui(own > h, |ui| ui.selectable_value(&mut o.height, h, format!("{h}p")));
            }
        });
        ui.horizontal(|ui| {
            ui.label("Qualité :");
            for (q, t) in [(0, "légère"), (1, "bonne"), (2, "très bonne"), (3, "ProRes, pour le montage")] {
                ui.selectable_value(&mut o.quality, q, t);
            }
        });

        ui.add_space(8.0);
        ui.strong("Passage");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut f.part, Part::Film, "tout le film");
            ui.selectable_value(&mut f.part, Part::Loop, "la boucle en cours");
            ui.selectable_value(&mut f.part, Part::Passage, "de… à…");
            if f.part == Part::Passage {
                for (t, name) in [(&mut f.from, "Début du passage"), (&mut f.to, "Fin du passage")] {
                    ui.add(egui::TextEdit::singleline(t).desired_width(88.0)).widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, name));
                }
            }
        });
        let part = self.part(f);
        match &part {
            Err(e) => {
                ui.colored_label(ui.visuals().warn_fg_color, e);
            }
            Ok(None) if !f.opt.redraws() => {
                crate::views::note(ui, "L'image est copiée telle quelle : export rapide, qualité intacte.");
            }
            Ok(_) => {
                crate::views::note(ui, "L'image est réencodée : l'export est plus long, selon la durée et l'ordinateur.");
            }
        }
        buttons(ui, "Exporter…", part.is_ok())
    }

    /// Demande où écrire, puis lance. Vrai si l'export est parti.
    pub fn movie_chosen(&mut self, f: &Form) -> bool {
        let Ok(part) = self.part(f) else { return false };
        self.settings.movie = f.opt.clone();
        self.settings.save();
        let mov = f.opt.quality == 3;
        let mut d = FileDialog::new().set_file_name(format!("{} - EXPORT.{}", file_name(&self.stem()), if mov { "mov" } else { "mp4" }));
        if !mov {
            d = d.add_filter("MP4", &["mp4"]).add_filter("Matroska", &["mkv"]);
        }
        d = d.add_filter("QuickTime", &["mov"]);
        d = crate::files::starting(d, self.settings.export_dir.clone().or(self.project_dir()));
        let Some(out) = d.save_file() else { return false };
        let used = [self.video.as_ref().map(|v| v.source.clone()), self.video.as_ref().map(|v| v.path.clone()), self.audio_file.clone()];
        if used.contains(&Some(out.clone())) {
            warn("Choisissez un autre nom : l'export ne peut pas remplacer un fichier du projet.");
            return false;
        }
        let srt = out.with_extension("srt");
        if f.opt.subtitles == Subtitles::File && srt.exists() && !crate::files::ask(&format!("« {} » existe déjà. Le remplacer ?", srt.file_name().unwrap_or_default().to_string_lossy())) {
            return false;
        }
        self.settings.export_dir = out.parent().map(Path::to_path_buf);
        self.settings.save();
        self.start_movie(out, &f.opt, part, &f.ctx);
        true
    }

    /// Image à dessiner pour le passage `seen`, en secondes de film, dont `first` est la première image.
    fn picture(&self, o: &Options, seen: (f64, f64), first: i64, ctx: &egui::Context) -> (Picture, Fonts) {
        let Some(info) = self.video.as_ref().map(|v| &v.info) else { unreachable!("pas d'export sans vidéo") };
        let high = if o.height > 0 { o.height.min(info.height) } else { info.height };
        let (iw, ih) = (info.width as f64, info.height.max(1) as f64);
        let short = high.min(info.width) as f64;
        // Unité des textes et de la bande : la hauteur du film, ou la largeur d'une image plus haute que lui.
        let (unit, wide, tall) = match o.shape {
            Shape::Film => (high as f64, iw * high as f64 / ih, None),
            Shape::Tall => (short, short, Some(short * 16.0 / 9.0)),
            Shape::Square => (short, short, Some(short)),
        };
        // Quatre pistes prennent un tiers de l'image ; moins de pistes, moins de place.
        let (rows, track_h) = (overlay::tracks(&self.doc) as f64, unit * 0.085);
        let band_h = even(track_h * rows);
        let below = if o.band == BandAt::Below { band_h } else { 0 };
        let canvas = (even(wide), tall.map_or(even(high as f64) + below, even));
        // Le film tient entier dans la place que laisse la bande, et le tout est centré.
        let room = (canvas.0 as f64, (canvas.1 - below) as f64);
        let k = (room.0 / iw).min(room.1 / ih);
        let (w, h) = if o.shape == Shape::Film { (canvas.0, canvas.1 - below) } else { (even(iw * k).min(canvas.0), even(ih * k).min(canvas.1 - below)) };
        let at = ((canvas.0 - w) / 4 * 2, (canvas.1 - below - h) / 4 * 2);
        let foot = at.1 + h;

        let style = self.band_style();
        // Sans fond choisi, la bande exportée est sombre.
        let dark = style.dark(true);
        let (one, two) = style.colors(true);
        let points = track_h * 4.0 / 290.0;
        let band = (o.band != BandAt::None).then(|| overlay::Band {
            top: (foot + below - band_h) as f64, track_h: band_h as f64 / rows, over: o.band == BandAt::Over,
            // La vitesse de l'écran comédien, dont la bande de quatre pistes fait 290 points de haut.
            speed: (self.settings.zoom * self.settings.actor_zoom) as f64 * points * self.fps(),
            colors: [one, two].map(|c| [c.r(), c.g(), c.b()]),
            bar: (style.bar, (style.width as f64 * points).max(2.0), style.sync as f64),
        });
        let bottom = (canvas.1 - foot) as f64 + if o.band == BandAt::Over { band_h as f64 } else { 0.0 } + unit * 0.04;
        let subtitles = (o.subtitles == Subtitles::Burned).then_some((o.names, unit * 0.05, bottom));
        let drawn = (band.is_some() || subtitles.is_some() || o.countdown > 0).then(|| {
            let measure = |t: &str| ctx.fonts(|f| f.layout_no_wrap(t.into(), FontId::proportional(200.0), Color32::WHITE).size().x / 200.0);
            let color = |l: &rythmeo_core::Line| self.doc.role_of(l).map_or(if dark { [235; 3] } else { [20; 3] }, |r| {
                let c = rythmo::role_color(r.color, dark);
                [c.r(), c.g(), c.b()]
            });
            overlay::ass(&self.doc, &overlay::Look { size: canvas, range: seen, lead: o.countdown, count_y: at.1 as f64 + h as f64 / 2.0, band, subtitles, measure: &measure, color: &color })
        });
        let own = egui::FontDefinitions::default();
        let fonts = [("Ubuntu-Light", "Ubuntu-Light.ttf"), ("Hack", "Hack-Regular.ttf")].into_iter().filter_map(|(k, n)| Some((n, own.font_data.get(k)?.font.to_vec()))).collect();
        let timecode = (o.timecode && self.same_rate()).then(|| (self.doc.rate.format(first - (o.countdown * self.doc.rate.fps) as i64), info.fps_num, info.fps_den));
        (Picture { size: (w, h), canvas, at, lead: o.countdown, deinterlace: self.deinterlace, overlay: drawn, timecode }, fonts)
    }

    pub fn start_movie(&mut self, out: PathBuf, o: &Options, part: Option<(i64, i64)>, ctx: &egui::Context) {
        let Some(v) = &self.video else { return };
        let (info, film_file, film) = (v.info.clone(), v.source.clone(), self.film());
        let range = part.map(|(a, b)| (self.film_time(a as f64), self.film_time(b as f64)));
        let seen = range.unwrap_or((0.0, film.duration));
        let voices = self.rec.source().map(|s| (s, self.rec.kept())).filter(|v| !v.1.is_empty());

        let mut sounds = Vec::new();
        if o.mix && voices.is_some() {
            sounds.push(("Doublage", Sound::Mix(self.bed(o.bed).map(|b| (b, 10f32.powf(o.bed_db as f32 / 20.0))))));
        }
        if let Some(b) = self.bed(Under::Vo).filter(|_| o.original) {
            sounds.push(("Son d'origine", Sound::Plain(b)));
        }
        if o.voices && voices.is_some() {
            sounds.push(("Voix seules", Sound::Mix(None)));
        }

        let first = part.map_or(self.doc.header.timestamp, |p| p.0);
        let lead = o.countdown as f64;
        let tc = self.same_rate().then(|| self.doc.rate.format(first - (lead * self.doc.rate.fps as f64) as i64));
        let (picture, fonts) = if o.redraws() {
            let (p, f) = self.picture(o, seen, first, ctx);
            (Some(p), f)
        } else {
            (None, Vec::new())
        };
        let srt = matches!(o.subtitles, Subtitles::Track | Subtitles::File).then(|| export::srt(&self.doc, o.names, seen, lead)).filter(|t| !t.is_empty());
        if let Some(t) = srt.as_ref().filter(|_| o.subtitles == Subtitles::File) {
            if let Err(e) = std::fs::write(out.with_extension("srt"), t) {
                return self.say(format!("Les sous-titres n'ont pas pu être écrits : {e}"));
            }
        }
        self.rec.job = Some(movie::export(Movie {
            out, film_file, film, picture, size: (info.width, info.height), sounds, range, timecode: tc, fonts,
            quality: match o.quality { 0 => Quality::Light, 1 => Quality::Good, 2 => Quality::Best, _ => Quality::ProRes },
            voices: voices.map(|(s, t)| (s, t, self.settings.rec_level)),
            subtitles: srt.filter(|_| o.subtitles == Subtitles::Track),
        }));
    }
}
