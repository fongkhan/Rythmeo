//! Boîtes de dialogue.

use crate::app::App;
use crate::command::{CUSTOM, HELP};
use crate::{files, updates};
use crate::settings::Settings;
use base64::Engine;
use rythmeo_core::export::{RoleList, ScriptKind, ScriptOptions};
use rythmeo_core::subtitles::{self, Cue};
use rythmeo_core::stats::{self, RoleStats};
use rythmeo_core::{verify::Problem, Bookmark, Document, Gender, Header, Role, PALETTE};
use rythmeo_media::{probe, shots, source};
use std::path::PathBuf;
use eframe::egui::{self, Color32, Event, Key, Rect, Sense, Ui, Vec2};

/// Suite à donner au choix d'un rôle.
#[derive(Clone, Copy)]
pub struct RoleThen {
    pub target: Option<usize>,
    /// Nouvelle phrase : annuler la supprime.
    pub required: bool,
    /// Passer ensuite en saisie.
    pub edit: bool,
}

pub enum Dialog {
    /// Recherche d'une commande ; `all` : tous les menus, relevés à l'ouverture.
    Palette { query: String, sel: usize, all: Vec<crate::views::Entry> },
    Ttal { lang: String, original: String },
    Sync(Box<Settings>, Option<(Vec<String>, Vec<String>)>),
    /// Scènes en images, phrases qui s'en vont, phrases à vérifier.
    Conform { path: std::path::PathBuf, scenes: Vec<(i64, i64, i64)>, gone: usize, check: usize },
    LineNotes { line: usize, note: String, vo: String },
    Goto(String),
    Timestamp(String),
    Mark(String),
    Bookmarks,
    Find { replace: bool },
    Roles { sel: Option<String>, then: RoleThen },
    EditRole { role: Box<Role>, new: bool, then: RoleThen, error: String },
    Photo { role: Box<Role>, new: bool, then: RoleThen, from: Option<egui::Pos2>, to: Option<egui::Pos2> },
    ImportRoles { roles: Vec<(bool, Role)> },
    Subtitles { name: String, cues: Vec<Cue>, tc: String, earlier: bool, opt: subtitles::Options, vo: bool },
    Properties { tab: usize, header: Box<Header>, first_loop: i32 },
    /// `each` : un fichier par rôle.
    Export { opt: ScriptOptions, each: bool },
    /// Export du film.
    Movie(Box<crate::movie::Form>),
    Shots { done: i64, count: usize, found: Vec<i64>, message: String },
    /// `only` : phrases à décaler, toute la rythmo si vide.
    Shift { tc: String, left: bool, error: String, before: Box<Document>, only: Vec<usize> },
    Prefs(Box<Settings>),
    Verify(Vec<Problem>),
    Stats(Vec<RoleStats>),
    /// Copie de travail en cours pour une vidéo difficile.
    Preparing { path: PathBuf, adopt: bool, why: &'static str, done: f64, total: f64 },
    /// `capture` : raccourci (ligne de `CUSTOM`) qui attend sa nouvelle combinaison.
    Shortcuts { capture: Option<usize>, error: String },
    Notes,
    About,
    /// Première question sur la recherche de mises à jour.
    AskUpdates,
    /// Nouvelle version proposée.
    Update { release: updates::Release, download: Option<updates::Download>, error: String },
    /// Page pour les tablettes : adresse choisie.
    Tablets { address: usize, error: String },
    /// Connexion à DDD, ou compte connecté.
    DddAccount(crate::ddd::AccountForm),
    DddSend,
    DddWorks,
    /// Phrases proposées par un traitement, à cocher.
    Proposals(Vec<(bool, rythmeo_ddd::works::Passage)>),
    /// Accord d'un comédien avant sa première analyse ; `known` : son nom ne se change pas.
    DddConsent { take: Option<String>, name: String, known: bool },
    /// Qui enregistre ; `record` : la prise suit.
    DddActor { name: String, record: bool },
}

impl Dialog {
    pub fn export() -> Self {
        Dialog::Export {
            opt: ScriptOptions { front_page: true, crosstab: true, roles: RoleList::Loops, script: ScriptKind::Classic, tc_out: false, role: None },
            each: false,
        }
    }
    pub fn subtitles(path: &std::path::Path, cues: Vec<Cue>) -> Self {
        Dialog::Subtitles {
            name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            opt: subtitles::Options { offset: 0, roles: cues.iter().any(|c| c.role.is_some()), strip_sdh: false },
            cues,
            tc: "00:00:00:00".into(),
            earlier: false,
            vo: false,
        }
    }
    pub fn properties(d: &Document) -> Self {
        Dialog::Properties { tab: 0, header: Box::new(d.header.clone()), first_loop: d.first_loop }
    }
    pub fn shots() -> Self {
        Dialog::Shots { done: 0, count: 0, found: Vec::new(), message: "Cliquez sur « Démarrer » pour lancer la détection.".into() }
    }
    pub fn shift(d: &Document, only: Vec<usize>) -> Self {
        Dialog::Shift { tc: "00:00:00:00".into(), left: false, error: String::new(), before: Box::new(d.clone()), only }
    }
    pub fn import_roles(dir: Option<PathBuf>) -> Option<Self> {
        let p = files::starting(rfd::FileDialog::new(), dir).add_filter("Fichier DetX", &["detx", "det"]).pick_file()?;
        match files::read_document(&p) {
            Ok(d) => Some(Dialog::ImportRoles { roles: d.roles.into_iter().map(|r| (true, r)).collect() }),
            Err(e) => {
                files::warn(&e);
                None
            }
        }
    }

    fn title(&self) -> &'static str {
        match self {
            Dialog::Goto(_) => "Aller au timecode",
            Dialog::Palette { .. } => "Rechercher une commande",
            Dialog::LineNotes { .. } => "Note et texte VO",
            Dialog::Ttal { .. } => "Exporter en TTAL",
            Dialog::Sync(..) => "Suivre un timecode externe",
            Dialog::Conform { .. } => "Suivre un nouveau montage",
            Dialog::Timestamp(_) => "Timecode de départ",
            Dialog::Mark(_) => "Marquer cette position",
            Dialog::Bookmarks => "Positions",
            Dialog::Find { replace: false } => "Rechercher",
            Dialog::Find { replace: true } => "Rechercher et remplacer",
            Dialog::Roles { .. } => "Rôles",
            Dialog::EditRole { .. } => "Édition d'un rôle",
            Dialog::Photo { .. } => "Prendre une photo",
            Dialog::ImportRoles { .. } => "Importer les rôles",
            Dialog::Subtitles { .. } => "Importer des sous-titres",
            Dialog::Properties { .. } => "Propriétés",
            Dialog::Export { .. } => "Formatage du document",
            Dialog::Movie(_) => "Exporter la vidéo",
            Dialog::Shots { .. } => "Détection de plans automatique",
            Dialog::Shift { .. } => "Décalage de la rythmo",
            Dialog::Prefs(_) => "Préférences",
            Dialog::Verify(_) => "Vérification",
            Dialog::Stats(_) => "Statistiques par rôle",
            Dialog::Preparing { .. } => "Préparation de la vidéo",
            Dialog::Shortcuts { .. } => "Raccourcis clavier",
            Dialog::Notes => "Notes de version",
            Dialog::About => "À propos de Rythmeo",
            Dialog::Tablets { .. } => "Tablettes",
            Dialog::AskUpdates | Dialog::Update { .. } => "Mise à jour",
            Dialog::DddAccount(_) => "Compte DDD",
            Dialog::DddSend => "Envoyer vers DDD",
            Dialog::DddWorks => "Traitements DDD",
            Dialog::Proposals(_) => "Phrases proposées",
            Dialog::DddConsent { .. } => "Analyse des prises",
            Dialog::DddActor { .. } => "Qui enregistre ?",
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
pub enum Answer {
    None,
    Ok,
    Cancel,
}

/// Entrée pressée, hors répétition d'une touche maintenue.
fn fresh_enter(ui: &Ui) -> bool {
    ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, repeat: false, .. })))
}

/// Taille minimale des boutons qui ferment une boîte.
const BUTTON: Vec2 = Vec2::new(96.0, 30.0);

pub fn buttons(ui: &mut Ui, ok: &str, enter: bool) -> Answer {
    let mut a = Answer::None;
    ui.add_space(8.0);
    ui.separator();
    ui.horizontal(|ui| {
        ui.spacing_mut().button_padding = Vec2::new(18.0, 6.0);
        if ui.add(crate::views::primary(ok).min_size(BUTTON)).clicked() || (enter && fresh_enter(ui)) {
            a = Answer::Ok;
        }
        if ui.add(egui::Button::new("Annuler").min_size(BUTTON)).clicked() {
            a = Answer::Cancel;
        }
    });
    a
}

fn host(url: &str) -> &str {
    url.trim_start_matches("http://").split(['/', ':']).next().unwrap_or(url)
}

/// Code QR noir sur blanc, marge comprise.
fn qr(ui: &mut Ui, text: &str, size: f32) {
    let Ok(code) = qrcode::QrCode::new(text) else { return };
    let w = code.width();
    // Modules d'un nombre entier de pixels : des bords flous gêneraient la lecture.
    let k = ui.ctx().pixels_per_point();
    let m = (size * k / (w + 8) as f32).floor().max(1.0) / k;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(m * (w + 8) as f32), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, Color32::WHITE);
    let min = rect.center() - Vec2::splat(m * w as f32 / 2.0);
    let min = egui::Pos2::new((min.x * k).round() / k, (min.y * k).round() / k);
    for (i, _) in code.to_colors().into_iter().enumerate().filter(|c| c.1 == qrcode::Color::Dark) {
        let at = min + Vec2::new((i % w) as f32 * m, (i / w) as f32 * m);
        p.rect_filled(Rect::from_min_size(at, Vec2::splat(m)), 0.0, Color32::BLACK);
    }
}

pub fn close_button(ui: &mut Ui) -> Answer {
    ui.add_space(8.0);
    ui.separator();
    if ui.horizontal(|ui| ui.add(egui::Button::new("Fermer").min_size(BUTTON))).inner.clicked() { Answer::Cancel } else { Answer::None }
}

/// Champ texte qui prend le focus à l'ouverture.
fn focused(ui: &mut Ui, s: &mut String, width: f32) {
    let r = ui.add(egui::TextEdit::singleline(s).desired_width(width));
    let id = r.id.with("focused");
    if !ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
        r.request_focus();
        ui.data_mut(|d| d.insert_temp(id, true));
    }
}

fn field(ui: &mut Ui, label: &str, s: &mut String) {
    ui.label(label);
    ui.add(egui::TextEdit::singleline(s).desired_width(240.0));
    ui.end_row();
}

fn photo(ui: &mut Ui, role: &Role, size: f32) {
    let Some(b64) = &role.image else { return };
    let id = egui::Id::new(("photo", &role.id, b64.len(), &b64[..b64.len().min(64)]));
    let tex = ui.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)).unwrap_or_else(|| {
        let clean: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
        let t = base64::engine::general_purpose::STANDARD.decode(clean).ok()
            .and_then(|b| image::load_from_memory(&b).ok())
            .map(|i| {
                let i = i.to_rgba8();
                let img = egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i);
                ui.ctx().load_texture("photo", img, Default::default())
            });
        ui.data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    match tex {
        Some(t) => {
            ui.add(egui::Image::new(&t).max_size(Vec2::splat(size)));
        }
        None => {
            crate::views::note(ui, "Photo illisible (conservée)");
        }
    }
}

impl App {
    pub fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialog.take() else { return };
        // Les dialogues qui laissent voir la bande se placent en haut, les autres au centre.
        let side = matches!(d, Dialog::Find { .. } | Dialog::Verify(_) | Dialog::Shift { .. });
        let anchor = if side { (egui::Align2::CENTER_TOP, [0.0, 40.0]) } else { (egui::Align2::CENTER_CENTER, [0.0, 0.0]) };
        if !side {
            // Bloque les clics derrière la boîte.
            egui::Area::new("shade".into()).order(egui::Order::Middle).fixed_pos(egui::Pos2::ZERO).show(ctx, |ui| {
                let r = ctx.screen_rect();
                ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(110));
                ui.allocate_rect(r, Sense::click_and_drag());
            });
        }
        let mut next: Option<Dialog> = None;
        let mut open = true;
        let mut answer = Answer::None;
        egui::Window::new(d.title()).order(egui::Order::Foreground).collapsible(false).resizable(false).open(&mut open)
            .anchor(anchor.0, anchor.1).show(ctx, |ui| answer = self.dialog_body(ui, &mut d, &mut next));
        if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
            answer = Answer::Cancel;
        }
        match answer {
            Answer::None => self.dialog = next.or(Some(d)),
            Answer::Cancel => {
                self.shot_job = None;
                self.proxy_job = None;
                self.ddd_dialog_closed(&d);
                // Annuler la fiche d'un rôle revient à la liste, annuler une photo à la fiche.
                self.dialog = match d {
                    Dialog::EditRole { role, new, then, .. } => Some(Dialog::Roles { sel: (!new).then_some(role.id), then }),
                    Dialog::Photo { role, new, then, .. } => Some(Dialog::EditRole { role, new, then, error: String::new() }),
                    Dialog::Roles { then: RoleThen { target: Some(i), required: true, .. }, .. } => {
                        self.edit(|d| {
                            if i < d.lines.len() {
                                d.lines.remove(i);
                            }
                            Ok(())
                        });
                        None
                    }
                    Dialog::Shift { before, only, .. } => {
                        self.doc = *before;
                        self.picked = only.iter().map(|&i| self.place_of(i)).collect();
                        None
                    }
                    _ => None,
                };
            }
            Answer::Ok => self.dialog = self.accept(d),
        }
        if let Some(c) = self.chosen.take() {
            self.run(c, ctx);
        }
    }

    /// Valide une boîte ; renvoie la boîte à afficher ensuite (elle-même si la saisie est refusée).
    pub fn accept(&mut self, d: Dialog) -> Option<Dialog> {
        match d {
            Dialog::Goto(s) => match self.doc.rate.parse(&s) {
                Some(f) => {
                    self.goto(f);
                    None
                }
                None => {
                    self.say("Timecode invalide.");
                    Some(Dialog::Goto(s))
                }
            },
            Dialog::Timestamp(s) => match self.doc.rate.parse(&s) {
                // Seule la vidéo est recalée, la rythmo garde ses timecodes ; on reste sur la même image.
                Some(f) => {
                    let delta = f - self.doc.header.timestamp;
                    self.edit(|d| {
                        d.header.timestamp = f;
                        Ok(())
                    });
                    self.goto((self.transport.frame() + delta).max(0));
                    None
                }
                None => {
                    self.say("Timecode invalide.");
                    Some(Dialog::Timestamp(s))
                }
            },
            Dialog::Mark(label) => {
                let frame = self.transport.frame();
                self.edit(|d| {
                    d.bookmarks.push(Bookmark { frame, label });
                    d.sort();
                    Ok(())
                });
                None
            }
            Dialog::Find { replace } => {
                self.find_next();
                Some(Dialog::Find { replace })
            }
            Dialog::Roles { sel, then } => {
                if sel.is_none() && then.required {
                    self.say("Vous devez sélectionner un rôle.");
                    return Some(Dialog::Roles { sel, then });
                }
                if let (Some(i), Some(r)) = (then.target, sel) {
                    self.last_role = Some(r.clone());
                    self.edit(|d| {
                        if let Some(l) = d.lines.get_mut(i) {
                            l.role = Some(r);
                        }
                        Ok(())
                    });
                    if then.edit && i < self.doc.lines.len() {
                        self.enter_edit(i);
                    }
                }
                None
            }
            Dialog::EditRole { mut role, new, then, .. } => {
                let name = rythmeo_core::clean(&role.name);
                let clash = self.doc.role_by_name(&name).is_some_and(|r| new || r.id != role.id);
                let error = if name.is_empty() {
                    "Le nom est obligatoire."
                } else if clash {
                    "Un rôle portant ce nom existe déjà."
                } else {
                    ""
                };
                if !error.is_empty() {
                    return Some(Dialog::EditRole { role, new, then, error: error.into() });
                }
                role.name = name;
                if new {
                    role.id = self.doc.make_role_id(&role.name);
                }
                let id = role.id.clone();
                self.edit(|d| {
                    d.roles.retain(|r| r.id != role.id);
                    d.roles.push(*role);
                    d.sort_roles();
                    Ok(())
                });
                Some(Dialog::Roles { sel: Some(id), then })
            }
            Dialog::Photo { mut role, new, then, from, to } => {
                match from.zip(to) {
                    Some((a, b)) if (a - b).x.abs() > 0.01 && (a - b).y.abs() > 0.01 => {
                        role.image = self.crop(Rect::from_two_pos(a, b)).or(role.image);
                        Some(Dialog::EditRole { role, new, then, error: String::new() })
                    }
                    _ => {
                        self.say("Il faut sélectionner une portion de la photo.");
                        Some(Dialog::Photo { role, new, then, from, to })
                    }
                }
            }
            Dialog::ImportRoles { roles } => {
                let v: Vec<Role> = roles.into_iter().filter(|r| r.0).map(|r| r.1).collect();
                if let Some(n) = self.edit(|d| Ok(d.import_roles(&v))) {
                    self.say(format!("{n} rôles importés."));
                }
                None
            }
            Dialog::Ttal { lang, original } => {
                (self.settings.ttal_lang, self.settings.ttal_original) = (lang.trim().into(), original.trim().into());
                self.settings.save();
                self.export_ttal(lang.trim(), original.trim());
                None
            }
            Dialog::Sync(s, _) => {
                self.settings = *s;
                self.settings.save();
                self.follow();
                None
            }
            Dialog::Conform { path, scenes, .. } => {
                if let Some((gone, check)) = self.edit(|d| Ok(d.conform(&scenes))) {
                    self.say(format!("Nouveau montage suivi. Phrases retirées : {gone}. À vérifier : {check}."));
                    self.set_video(&path, false);
                }
                None
            }
            Dialog::LineNotes { line, note, vo } => {
                self.edit(|d| {
                    let l = d.lines.get_mut(line).ok_or("Cette phrase n'existe plus.")?;
                    (l.note, l.vo) = (note.trim().into(), vo.trim().into());
                    Ok(())
                });
                None
            }
            Dialog::Subtitles { name, cues, tc, earlier, mut opt, vo } => {
                let Some(n) = self.doc.rate.parse(&tc) else {
                    self.say("Décalage incorrect.");
                    return Some(Dialog::Subtitles { name, cues, tc, earlier, opt, vo });
                };
                opt.offset = if earlier { -n } else { n };
                if vo {
                    if let Some((n, lost)) = self.edit(|d| Ok(d.import_vo(&cues, opt))) {
                        self.say(format!("Texte VO : {} en face d'une phrase, {lost} sans phrase.", rythmeo_core::count(n, "réplique")));
                    }
                    return None;
                }
                if let Some(r) = self.edit(|d| Ok(d.import_subtitles(&cues, opt))) {
                    let mut m = format!("{} phrases ajoutées", r.added);
                    if r.roles > 0 {
                        m += &format!(", {} rôles créés", r.roles);
                    }
                    if r.skipped > 0 {
                        m += &format!(", {} ignorées faute de piste libre", r.skipped);
                    }
                    self.say(m + ".");
                }
                None
            }
            Dialog::Properties { header, first_loop, .. } => {
                let (video, audio) = (self.doc.header.video.clone(), self.doc.header.audio.clone());
                self.edit(|d| {
                    d.header = *header;
                    d.first_loop = first_loop.max(1);
                    d.renumber_loops();
                    Ok(())
                });
                if self.doc.header.audio != audio {
                    self.refresh_audio();
                }
                let v = self.doc.header.video.clone();
                if v != video {
                    if v.is_empty() {
                        self.video = None;
                    } else {
                        self.set_video(std::path::Path::new(&v), false);
                    }
                }
                None
            }
            Dialog::Export { opt, each } => {
                if each && opt.script != ScriptKind::None { self.export_scripts(&opt) } else { self.export_script(&opt) }
                None
            }
            // Choix du fichier abandonné : les réglages restent à l'écran.
            Dialog::Movie(f) => (!self.movie_chosen(&f)).then_some(Dialog::Movie(f)),
            Dialog::Shots { found, .. } => {
                self.shot_job = None;
                let ts = self.doc.header.timestamp;
                let fps = self.video.as_ref().map_or(self.fps(), |v| v.info.fps());
                self.edit(|d| {
                    let rate = d.rate;
                    d.shots.extend(found.iter().map(|f| rate.from_video_index(*f, fps) + ts));
                    d.sort();
                    Ok(())
                });
                self.say(format!("{} changements de plan ajoutés.", found.len()));
                None
            }
            Dialog::Preparing { path, adopt, .. } => {
                self.proxy_job = None;
                let proxy = source::proxy_path(&crate::settings::proxy_dir(), &path);
                let (file, turn) = (path.clone(), self.media_turn);
                self.later(move || probe::probe_video(&file), move |app, info| match info {
                    _ if app.media_turn != turn => {}
                    Ok(i) => app.show_video(&path, &proxy, &i, adopt),
                    Err(e) => files::warn(&e),
                });
                None
            }
            Dialog::Shift { tc, left, error, before, only } => {
                if !error.is_empty() {
                    return Some(Dialog::Shift { tc, left, error, before, only });
                }
                // Le décalage est déjà appliqué en direct.
                if self.doc != *before {
                    self.follow_lines(&before);
                    self.history.push(*before);
                    self.dirty = true;
                }
                None
            }
            Dialog::Prefs(s) => {
                self.settings = *s;
                self.settings.save();
                None
            }
            Dialog::Palette { .. } | Dialog::Bookmarks | Dialog::Verify(_) | Dialog::Stats(_) | Dialog::Shortcuts { .. } | Dialog::Notes | Dialog::About | Dialog::Tablets { .. } | Dialog::AskUpdates | Dialog::Update { .. } => None,
            Dialog::DddAccount(_) | Dialog::DddSend | Dialog::DddWorks | Dialog::DddConsent { .. } | Dialog::DddActor { .. } => None,
            Dialog::Proposals(list) => {
                self.add_proposals(list);
                None
            }
        }
    }

    /// Découpe l'image affichée (coordonnées 0..1) en JPEG base64.
    fn crop(&self, r: Rect) -> Option<String> {
        let f = self.video.as_ref()?.get(self.video_index(self.transport.pos))?;
        let img = image::RgbaImage::from_raw(f.width as u32, f.height as u32, f.rgba.clone())?;
        let px = |v: f32, n: usize| (v.clamp(0.0, 1.0) * n as f32) as u32;
        let (x0, y0) = (px(r.min.x, f.width), px(r.min.y, f.height));
        let (w, h) = (px(r.max.x, f.width) - x0, px(r.max.y, f.height) - y0);
        let c = image::DynamicImage::ImageRgba8(image::imageops::crop_imm(&img, x0, y0, w.max(1), h.max(1)).to_image()).thumbnail(320, 320).to_rgb8();
        let mut out = std::io::Cursor::new(Vec::new());
        c.write_to(&mut out, image::ImageFormat::Jpeg).ok()?;
        Some(base64::engine::general_purpose::STANDARD.encode(out.into_inner()))
    }

    fn dialog_body(&mut self, ui: &mut Ui, d: &mut Dialog, next: &mut Option<Dialog>) -> Answer {
        match d {
            Dialog::Goto(s) => {
                focused(ui, s, 140.0);
                buttons(ui, "OK", true)
            }
            Dialog::Ttal { lang, original } => {
                ui.set_width(420.0);
                egui::Grid::new("ttal").num_columns(2).show(ui, |ui| {
                    ui.label("Langue du texte :");
                    ui.add(egui::TextEdit::singleline(lang).desired_width(80.0));
                    ui.end_row();
                    ui.label("Langue originale :");
                    ui.add(egui::TextEdit::singleline(original).desired_width(80.0));
                    ui.end_row();
                });
                crate::views::note(ui, "Codes de langue : fr, en, es, pt-BR… Le fichier contient le texte, les rôles, la VO et vos notes. Il est compatible avec les fichiers publiés par Netflix ; leur outil de validation n'a pas été essayé.");
                buttons(ui, "Exporter…", !lang.trim().is_empty())
            }
            Dialog::Sync(s, seen) => {
                ui.set_width(440.0);
                let (inputs, ports) = seen.get_or_insert_with(|| (rythmeo_media::mic::list(), rythmeo_media::sync::midi_ports()));
                ui.radio_value(&mut s.sync_midi, false, "LTC : un son, par une entrée audio");
                ui.radio_value(&mut s.sync_midi, true, "MTC : par un port MIDI");
                ui.add_space(6.0);
                if s.sync_midi {
                    if ports.is_empty() {
                        ui.colored_label(ui.visuals().warn_fg_color, "Aucun port MIDI. Entre deux logiciels du même ordinateur, il faut un port MIDI virtuel.");
                    }
                    egui::ComboBox::from_id_salt("sync-midi").width(320.0).selected_text(s.sync_port.as_deref().unwrap_or("Choisissez…")).show_ui(ui, |ui| {
                        for p in ports.iter() {
                            ui.selectable_value(&mut s.sync_port, Some(p.clone()), p);
                        }
                    });
                } else {
                    egui::ComboBox::from_id_salt("sync-son").width(320.0).selected_text(s.sync_input.as_deref().unwrap_or("Entrée du système")).show_ui(ui, |ui| {
                        ui.selectable_value(&mut s.sync_input, None, "Entrée du système");
                        for p in inputs.iter() {
                            ui.selectable_value(&mut s.sync_input, Some(p.clone()), p);
                        }
                    });
                    let mut n = s.sync_channel + 1;
                    ui.horizontal(|ui| {
                        ui.label("Voie :");
                        ui.add(egui::DragValue::new(&mut n).range(1..=64));
                    });
                    s.sync_channel = n - 1;
                }
                ui.add_space(6.0);
                crate::views::note(ui, "Rythmeo lit, s'arrête et se place avec la station. Coupez le son d'un des deux pour ne pas l'entendre en double. Une prise lancée dans Rythmeo garde la main jusqu'à sa fin.");
                buttons(ui, "Suivre", !s.sync_midi || s.sync_port.is_some())
            }
            Dialog::Conform { scenes, gone, check, .. } => {
                ui.set_width(460.0);
                ui.label(format!("{} dans le nouveau montage :", rythmeo_core::count(scenes.len(), "scène retrouvée")));
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    egui::Grid::new("scenes").num_columns(3).striped(true).show(ui, |ui| {
                        for (a, b, n) in scenes.iter() {
                            ui.monospace(self.doc.rate.format(*a));
                            ui.monospace(self.doc.rate.format(*b));
                            let d = n - a;
                            let secs = self.doc.rate.seconds(d.abs());
                            ui.label(match d.signum() {
                                0 => "à la même place".into(),
                                1 => format!("{secs:.2} s plus tard"),
                                _ => format!("{secs:.2} s plus tôt"),
                            }.replace('.', ","));
                            ui.end_row();
                        }
                    });
                });
                ui.add_space(6.0);
                if *gone > 0 {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("Phrases retirées, leur scène n'y est plus : {gone}."));
                }
                if *check > 0 {
                    ui.label(format!("Phrases à cheval sur une coupe, marquées d'une note : {check}."));
                }
                crate::views::note(ui, "Ctrl + Z annule le tout. Enregistrez ensuite sous un nouveau nom pour garder l'ancien montage.");
                buttons(ui, "Suivre ce montage", true)
            }
            Dialog::LineNotes { line, note, vo } => {
                ui.set_width(440.0);
                if let Some(l) = self.doc.lines.get(*line) {
                    ui.strong(l.clean_text());
                }
                ui.label("Texte VO :");
                ui.add(egui::TextEdit::multiline(vo).desired_rows(2).desired_width(430.0));
                ui.label("Note :");
                ui.add(egui::TextEdit::multiline(note).desired_rows(3).desired_width(430.0));
                crate::views::note(ui, "Gardés dans le projet, jamais envoyés à DDD. Visibles sur la bande de travail, pas sur l'écran comédien.");
                buttons(ui, "OK", false)
            }
            Dialog::Timestamp(s) => {
                ui.label("Timecode de la première image de la vidéo. La rythmo ne bouge pas.");
                focused(ui, s, 140.0);
                buttons(ui, "OK", true)
            }
            Dialog::Mark(s) => {
                ui.horizontal(|ui| {
                    ui.label("Libellé :");
                    focused(ui, s, 220.0);
                });
                buttons(ui, "OK", true)
            }
            Dialog::Bookmarks => {
                let mut del = None;
                egui::ScrollArea::vertical().max_height(300.0).min_scrolled_height(300.0).show(ui, |ui| {
                    if self.doc.bookmarks.is_empty() {
                        crate::views::note(ui, "Aucune position marquée.");
                    }
                    for (i, b) in self.doc.bookmarks.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.button("Supprimer").clicked() {
                                del = Some(i);
                            }
                            ui.monospace(self.doc.rate.format(b.frame));
                            ui.label(&b.label);
                        });
                    }
                });
                if let Some(i) = del {
                    self.edit(|d| {
                        d.bookmarks.remove(i);
                        Ok(())
                    });
                }
                close_button(ui)
            }
            Dialog::Find { replace } => {
                ui.horizontal(|ui| {
                    ui.label("Rechercher :");
                    focused(ui, &mut self.query.text, 240.0);
                });
                if *replace {
                    ui.horizontal(|ui| {
                        ui.label("Remplacer par :");
                        ui.add(egui::TextEdit::singleline(&mut self.replacement).desired_width(222.0));
                    });
                }
                ui.horizontal(|ui| {
                    ui.label("Pour :");
                    role_combo(ui, "find_role", &self.doc, &mut self.query.role);
                });
                ui.checkbox(&mut self.query.case, "Respecter la casse");
                ui.checkbox(&mut self.query.whole_word, "Mot entier");
                if !*replace {
                    return buttons(ui, "Suivant", true);
                }
                ui.add_space(8.0);
                ui.separator();
                let mut answer = Answer::None;
                ui.horizontal(|ui| {
                    if ui.button("Suivant").clicked() || fresh_enter(ui) {
                        answer = Answer::Ok;
                    }
                    if ui.button("Remplacer").on_hover_text("Dans la phrase courante, puis passe à la suivante").clicked() {
                        self.replace_next();
                    }
                    if ui.button("Tout remplacer").clicked() {
                        self.replace_all();
                    }
                    if ui.button("Fermer").clicked() {
                        answer = Answer::Cancel;
                    }
                });
                answer
            }
            Dialog::Roles { sel, then } => {
                // Flèches et initiale pour choisir sans souris ; un chiffre choisit et valide.
                let names: Vec<(String, String)> = self.doc.roles.iter().map(|r| (r.id.clone(), r.name.to_lowercase())).collect();
                let at = sel.as_ref().and_then(|s| names.iter().position(|n| n.0 == *s));
                let mut chosen = false;
                ui.input(|i| {
                    for e in &i.events {
                        let digit = match e {
                            egui::Event::Text(t) => t.parse::<usize>().ok().filter(|d| (1..=9).contains(d) && *d <= names.len()),
                            _ => None,
                        };
                        if let Some(d) = digit {
                            *sel = Some(names[d - 1].0.clone());
                            chosen = true;
                            continue;
                        }
                        let pick = match e {
                            egui::Event::Key { key: Key::ArrowDown, pressed: true, .. } => Some(at.map_or(0, |a| a + 1)),
                            egui::Event::Key { key: Key::ArrowUp, pressed: true, .. } => Some(at.map_or(0, |a| a.saturating_sub(1))),
                            egui::Event::Text(t) => {
                                let start = at.map_or(0, |a| a + 1);
                                (0..names.len()).map(|k| (start + k) % names.len()).find(|k| names[*k].1.starts_with(&t.to_lowercase()))
                            }
                            _ => None,
                        };
                        if let Some(n) = pick.and_then(|p| names.get(p)) {
                            *sel = Some(n.0.clone());
                        }
                    }
                });
                let mut answer = if chosen { Answer::Ok } else { Answer::None };
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(260.0);
                        egui::ScrollArea::vertical().max_height(320.0).min_scrolled_height(320.0).show(ui, |ui| {
                            if self.doc.roles.is_empty() {
                                crate::views::note(ui, "Aucun rôle. Cliquez sur « Nouveau ».");
                            }
                            for (k, r) in self.doc.roles.iter().enumerate() {
                                let n = if k < 9 { format!("{}   ", k + 1) } else { "     ".into() };
                                let t = egui::RichText::new(format!("{n}{}  ({})", r.name, self.doc.lines_of(&r.id))).color(crate::rythmo::role_color(r.color, self.dark()));
                                let resp = ui.selectable_label(sel.as_deref() == Some(&r.id), t);
                                if resp.clicked() {
                                    *sel = Some(r.id.clone());
                                }
                                if resp.double_clicked() {
                                    answer = Answer::Ok;
                                }
                            }
                        });
                    });
                    ui.vertical(|ui| {
                        ui.set_width(150.0);
                        let cur = sel.as_deref().and_then(|s| self.doc.role(s)).cloned();
                        if let Some(r) = &cur {
                            photo(ui, r, 130.0);
                        }
                        if ui.button("Nouveau").clicked() {
                            let color = PALETTE.into_iter().min_by_key(|c| self.doc.roles.iter().filter(|r| r.color == *c).count()).unwrap();
                            let role = Role { id: String::new(), name: String::new(), gender: Gender::Neutral, color, description: String::new(), image: None };
                            *next = Some(Dialog::EditRole { role: Box::new(role), new: true, then: *then, error: String::new() });
                        }
                        if ui.add_enabled(cur.is_some(), egui::Button::new("Modifier")).clicked() {
                            *next = Some(Dialog::EditRole { role: Box::new(cur.clone().unwrap()), new: false, then: *then, error: String::new() });
                        }
                        if ui.add_enabled(cur.is_some(), egui::Button::new("Supprimer")).clicked() {
                            let r = cur.unwrap();
                            if self.doc.lines_of(&r.id) > 0 {
                                files::warn(&self.doc.clone().remove_role(&r.id).unwrap_err());
                            } else if files::ask(&format!("Voulez-vous vraiment supprimer le rôle « {} » ?", r.name)) {
                                self.edit(|d| d.remove_role(&r.id));
                                *sel = None;
                            }
                        }
                    });
                });
                if next.is_some() {
                    return Answer::None;
                }
                let label = if then.target.is_some() && sel.is_some() { "Attribuer à la phrase" } else { "OK" };
                match buttons(ui, label, true) {
                    Answer::None => answer,
                    a => a,
                }
            }
            Dialog::EditRole { role, new, then, error } => {
                egui::Grid::new("role").num_columns(2).show(ui, |ui| {
                    ui.label("Nom :");
                    focused(ui, &mut role.name, 220.0);
                    ui.end_row();
                    ui.label("Sexe :");
                    ui.horizontal(|ui| {
                        for (g, l) in [(Gender::Male, "Homme"), (Gender::Female, "Femme"), (Gender::Neutral, "Non précisé")] {
                            ui.radio_value(&mut role.gender, g, l);
                        }
                    });
                    ui.end_row();
                    ui.label("Couleur :");
                    ui.horizontal(|ui| {
                        ui.color_edit_button_srgb(&mut role.color);
                        for c in PALETTE {
                            let (r, resp) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::click());
                            ui.painter().rect_filled(r, 2.0, Color32::from_rgb(c[0], c[1], c[2]));
                            if resp.clicked() {
                                role.color = c;
                            }
                        }
                    });
                    ui.end_row();
                    ui.label("Description :");
                    ui.add(egui::TextEdit::multiline(&mut role.description).desired_rows(3).desired_width(320.0));
                    ui.end_row();
                });
                photo(ui, role, 130.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(self.video.is_some(), egui::Button::new("Prendre une photo…")).clicked() {
                        *next = Some(Dialog::Photo { role: role.clone(), new: *new, then: *then, from: None, to: None });
                    }
                    if role.image.is_some() && ui.button("Retirer la photo").clicked() {
                        role.image = None;
                    }
                });
                if !error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                }
                if next.is_some() {
                    return Answer::None;
                }
                buttons(ui, "OK", false)
            }
            Dialog::Photo { from, to, .. } => {
                ui.label("Tracez un rectangle autour du visage.");
                let Some((_, t)) = &self.textures[0] else {
                    crate::views::note(ui, "Image en cours de chargement…");
                    return buttons(ui, "OK", false);
                };
                let s = t.size_vec2();
                let size = s * (560.0 / s.x).min(360.0 / s.y);
                let resp = ui.add(egui::Image::new((t.id(), size)).sense(Sense::drag()));
                let norm = |p: egui::Pos2| egui::pos2((p.x - resp.rect.left()) / size.x, (p.y - resp.rect.top()) / size.y);
                if resp.drag_started() {
                    *from = ui.input(|i| i.pointer.press_origin()).map(norm);
                }
                if resp.dragged() {
                    *to = resp.interact_pointer_pos().map(norm);
                }
                if let (Some(a), Some(b)) = (*from, *to) {
                    let abs = |p: egui::Pos2| resp.rect.min + Vec2::new(p.x.clamp(0.0, 1.0) * size.x, p.y.clamp(0.0, 1.0) * size.y);
                    ui.painter().rect_stroke(Rect::from_two_pos(abs(a), abs(b)), 0.0, egui::Stroke::new(2.0_f32, Color32::YELLOW), egui::StrokeKind::Middle);
                }
                buttons(ui, "OK", false)
            }
            Dialog::ImportRoles { roles } => {
                ui.horizontal(|ui| {
                    if ui.button("Tous").clicked() {
                        roles.iter_mut().for_each(|r| r.0 = true);
                    }
                    if ui.button("Aucun").clicked() {
                        roles.iter_mut().for_each(|r| r.0 = false);
                    }
                });
                egui::ScrollArea::vertical().max_height(320.0).min_scrolled_height(320.0).show(ui, |ui| {
                    ui.set_min_width(280.0);
                    for (on, r) in roles.iter_mut() {
                        let exists = self.doc.role_by_name(&r.name).is_some();
                        ui.add_enabled_ui(!exists, |ui| ui.checkbox(on, if exists { format!("{} (existe déjà)", r.name) } else { r.name.clone() }));
                    }
                });
                buttons(ui, "Importer", true)
            }
            Dialog::Subtitles { name, cues, tc, earlier, opt, vo } => {
                ui.set_min_width(440.0);
                ui.strong(name.as_str());
                let roles: std::collections::BTreeSet<&str> = cues.iter().filter_map(|c| c.role.as_deref()).collect();
                ui.label(match roles.len() {
                    0 => format!("{} sous-titres, sans nom de personnage.", cues.len()),
                    n => format!("{} sous-titres, {n} personnages.", cues.len()),
                });
                ui.add_space(6.0);
                // Le minutage des sous-titres part du début de la vidéo.
                let base = self.doc.header.timestamp + match (self.doc.rate.parse(tc).unwrap_or(0), *earlier) {
                    (n, true) => -n,
                    (n, false) => n,
                };
                egui::Grid::new("apercu").num_columns(2).striped(true).show(ui, |ui| {
                    for c in cues.iter().take(4) {
                        let f = base + (c.start * self.doc.rate.real_fps()).round() as i64;
                        ui.monospace(if f < 0 { "avant 00:00:00:00".to_string() } else { self.doc.rate.format(f) });
                        let who = c.role.as_deref().map(|r| format!("{r} : ")).unwrap_or_default();
                        ui.add(egui::Label::new(format!("{who}{}", c.text)).truncate());
                        ui.end_row();
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Décaler de");
                    ui.add(egui::TextEdit::singleline(tc).desired_width(100.0));
                    ui.radio_value(earlier, false, "plus tard");
                    ui.radio_value(earlier, true, "plus tôt");
                });
                if !self.doc.lines.is_empty() {
                    ui.radio_value(vo, false, "Ajouter des phrases");
                    ui.radio_value(vo, true, "Remplir le texte VO des phrases déjà posées");
                }
                ui.add_enabled(!roles.is_empty() && !*vo, egui::Checkbox::new(&mut opt.roles, "Créer les rôles et les attribuer"));
                ui.checkbox(&mut opt.strip_sdh, "Retirer les indications [musique], (rires), ♪");
                if !self.doc.lines.is_empty() && !*vo {
                    crate::views::note(ui, "Les phrases existantes sont gardées ; une réplique qui en chevauche une va sur une piste libre.");
                }
                buttons(ui, "Importer", true)
            }
            Dialog::Properties { tab, header: h, first_loop } => {
                ui.horizontal(|ui| {
                    for (i, t) in ["Programme", "Production", "Description", "Fichiers"].into_iter().enumerate() {
                        ui.selectable_value(tab, i, t);
                    }
                });
                ui.separator();
                ui.set_min_width(460.0);
                match tab {
                    0 => {
                        egui::Grid::new("p0").num_columns(2).show(ui, |ui| {
                            field(ui, "Titre VO :", &mut h.title);
                            field(ui, "Titre VF :", &mut h.title2);
                            field(ui, "Saison :", &mut h.season);
                            field(ui, "Épisode :", &mut h.episode);
                            field(ui, "Titre de l'épisode VO :", &mut h.episode_title);
                            field(ui, "Titre de l'épisode VF :", &mut h.episode_title2);
                            ui.label("Numéro de la première boucle :");
                            ui.add(egui::DragValue::new(first_loop).range(1..=9999));
                            ui.end_row();
                            for (l, p) in [("Détecteur", &mut h.detector), ("Premier auteur", &mut h.author1), ("Second auteur", &mut h.author2)] {
                                ui.label(format!("{l} (prénom, nom) :"));
                                ui.horizontal(|ui| {
                                    ui.add(egui::TextEdit::singleline(&mut p.firstname).desired_width(110.0));
                                    ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(122.0));
                                });
                                ui.end_row();
                            }
                        });
                    }
                    1 => {
                        egui::Grid::new("p1").num_columns(2).show(ui, |ui| {
                            field(ui, "Producteur :", &mut h.producer);
                            field(ui, "Année de production :", &mut h.year);
                            field(ui, "Distributeur :", &mut h.distributor);
                            field(ui, "Diffuseur :", &mut h.diffuser);
                            field(ui, "Réalisateur :", &mut h.director);
                            field(ui, "Acteurs principaux :", &mut h.actors);
                            field(ui, "Pays d'origine :", &mut h.country);
                        });
                    }
                    2 => {
                        ui.label("Notes :");
                        ui.add(egui::TextEdit::multiline(&mut h.notes).desired_rows(5).desired_width(f32::INFINITY));
                        ui.label("Résumé :");
                        ui.add(egui::TextEdit::multiline(&mut h.summary).desired_rows(5).desired_width(f32::INFINITY));
                    }
                    _ => {
                        egui::Grid::new("p3").num_columns(3).show(ui, |ui| {
                            for (l, s) in [("Image :", &mut h.video), ("Son (VI) :", &mut h.audio)] {
                                ui.label(l);
                                ui.add(egui::TextEdit::singleline(s).desired_width(300.0));
                                if ui.button("Parcourir…").clicked() {
                                    if let Some(p) = files::starting(rfd::FileDialog::new(), self.media_dir()).pick_file() {
                                        *s = p.display().to_string();
                                    }
                                }
                                ui.end_row();
                            }
                        });
                        crate::views::note(ui, format!("Cadence : {}   Timecode de départ : {}", self.doc.rate, self.doc.rate.format(h.timestamp)));
                    }
                }
                buttons(ui, "OK", false)
            }
            Dialog::Export { opt, each } => {
                ui.strong("Présentation");
                ui.checkbox(&mut opt.front_page, "Page de garde");
                ui.checkbox(&mut opt.crosstab, "Croisillé");
                ui.add_space(6.0);
                ui.strong("Liste des rôles");
                ui.radio_value(&mut opt.roles, RoleList::None, "Pas de liste des rôles");
                ui.radio_value(&mut opt.roles, RoleList::Loops, "Avec boucles");
                ui.radio_value(&mut opt.roles, RoleList::FirstTc, "Avec premier timecode");
                ui.add_space(6.0);
                ui.strong("Script");
                ui.radio_value(&mut opt.script, ScriptKind::None, "Pas de script");
                ui.radio_value(&mut opt.script, ScriptKind::Classic, "Script classique");
                ui.radio_value(&mut opt.script, ScriptKind::Documentary, "Script documentaire");
                ui.checkbox(&mut opt.tc_out, "TC Out");
                ui.add_enabled_ui(opt.script != ScriptKind::None, |ui| {
                    ui.checkbox(each, "Un fichier par rôle, avec ses seules répliques");
                    ui.add_enabled_ui(!*each, |ui| ui.horizontal(|ui| {
                        ui.label("Rôle :");
                        role_combo(ui, "export_role", &self.doc, &mut opt.role);
                    }));
                });
                buttons(ui, "Exporter…", true)
            }
            Dialog::Shots { done, count, found, message } => {
                self.poll_shots(done, count, found, message);
                let running = self.shot_job.is_some();
                ui.add_enabled_ui(!running, |ui| {
                    let g = &mut self.settings.shot_gap_ms;
                    ui.label("Intervalle minimum entre deux plans :");
                    if ui.radio(*g == 200, "Live (200 ms)").clicked() {
                        *g = 200;
                    }
                    if ui.radio(*g == 400, "Dessin animé (400 ms)").clicked() {
                        *g = 400;
                    }
                    ui.horizontal(|ui| {
                        ui.label("Personnalisé :");
                        ui.add(egui::DragValue::new(g).range(40..=10000).suffix(" ms"));
                    });
                });
                let total = self.video.as_ref().map_or(1, |v| v.info.frames.max(1));
                ui.add(egui::ProgressBar::new(*done as f32 / total as f32).desired_width(360.0).show_percentage());
                ui.label(message.as_str());
                let finished = !running && *done > 0;
                let mut a = Answer::None;
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if running {
                        if ui.button("Arrêter").clicked() {
                            self.shot_job = None;
                            *message = format!("Arrêté : {} plans détectés.", found.len());
                        }
                    } else if ui.button("Démarrer").clicked() {
                        (*done, *count) = (0, 0);
                        found.clear();
                        if let Some(v) = &self.video {
                            match shots::detect(&v.path, v.info.fps(), self.settings.shot_gap_ms) {
                                Ok(j) => self.shot_job = Some(j),
                                Err(e) => *message = e,
                            }
                        }
                    }
                    if ui.add_enabled(finished && !found.is_empty(), egui::Button::new("Ajouter à la rythmo")).clicked() {
                        a = Answer::Ok;
                    }
                    if ui.button("Annuler").clicked() {
                        a = Answer::Cancel;
                    }
                });
                a
            }
            Dialog::Shift { tc, left, error, before, only } => {
                if !only.is_empty() {
                    ui.label(format!("{}. Le reste de la rythmo ne bouge pas.", rythmeo_core::count(only.len(), "phrase choisie")));
                }
                let old = (tc.clone(), *left);
                ui.horizontal(|ui| {
                    ui.radio_value(left, true, "Vers la gauche (plus tôt)");
                    ui.radio_value(left, false, "Vers la droite (plus tard)");
                });
                ui.horizontal(|ui| {
                    ui.label("Décalage :");
                    // Les flèches passent d'un côté à l'autre en franchissant zéro.
                    let n = self.doc.rate.parse(tc).unwrap_or(0);
                    let mut signed = if *left { -n } else { n };
                    let step = -(ui.button("<").clicked() as i64);
                    ui.add(egui::TextEdit::singleline(tc).desired_width(120.0));
                    let step = step + ui.button(">").clicked() as i64;
                    if step != 0 {
                        signed += step;
                        *left = signed < 0;
                        *tc = self.doc.rate.format(signed.abs());
                    }
                });
                if old != (tc.clone(), *left) {
                    self.doc = (**before).clone();
                    *error = match self.doc.rate.parse(tc) {
                        None => "Ce décalage n'est pas un timecode valable.".into(),
                        Some(n) if only.is_empty() => self.doc.shift_all(if *left { -n } else { n }).err().unwrap_or_default(),
                        Some(n) => match self.doc.move_lines(only, None, if *left { -n } else { n }) {
                            Ok(places) => {
                                self.picked = places.into_iter().collect();
                                String::new()
                            }
                            Err(e) => {
                                self.picked = only.iter().map(|&i| self.place_of(i)).collect();
                                e
                            }
                        },
                    };
                }
                if !error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                }
                buttons(ui, "OK", true)
            }
            Dialog::Prefs(s) => self.prefs_ui(ui, s),
            Dialog::Palette { query, sel, all } => {
                if all.is_empty() {
                    *all = self.commands(ui);
                }
                ui.set_min_width(520.0);
                let (up, down, enter) = ui.input_mut(|i| (i.consume_key(Default::default(), Key::ArrowUp), i.consume_key(Default::default(), Key::ArrowDown), i.key_pressed(Key::Enter)));
                let field = ui.add(egui::TextEdit::singleline(query).hint_text("exporter, voix, zoom…").desired_width(f32::INFINITY));
                field.request_focus();
                if field.changed() {
                    *sel = 0;
                }
                let q = crate::views::plain(query);
                let mut found: Vec<(u8, &crate::views::Entry)> = all.iter().filter_map(|e| {
                    let (label, path) = (crate::views::plain(&e.label), crate::views::plain(&e.path));
                    q.split_whitespace().all(|w| label.contains(w) || path.contains(w))
                        .then_some((if label.starts_with(&q) { 0 } else if label.contains(&q) { 1 } else { 2 }, e))
                }).collect();
                found.sort_by_key(|f| f.0);
                *sel = (*sel + down as usize).saturating_sub(up as usize).min(found.len().saturating_sub(1));
                let mut run = found.get(*sel).filter(|_| enter).map(|f| f.1.cmd.clone());
                egui::ScrollArea::vertical().max_height(320.0).min_scrolled_height(320.0).show(ui, |ui| {
                    for (i, (_, e)) in found.iter().enumerate() {
                        let mut t = egui::text::LayoutJob::default();
                        let font = egui::TextStyle::Button.resolve(ui.style());
                        t.append(&e.label, 0.0, egui::TextFormat::simple(font.clone(), ui.visuals().text_color()));
                        t.append(&format!("{}{}", e.path, if e.key.is_empty() { String::new() } else { format!("   {}", e.key) }), 14.0, egui::TextFormat::simple(font, crate::views::note_color(ui.visuals().dark_mode)));
                        let r = ui.selectable_label(i == *sel, t);
                        if i == *sel {
                            // Dite par le lecteur d'écran, alors que le clavier reste dans le champ.
                            ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Polite));
                            if up || down {
                                r.scroll_to_me(None);
                            }
                        }
                        if r.clicked() {
                            run = Some(e.cmd.clone());
                        }
                    }
                    if found.is_empty() {
                        crate::views::note(ui, "Aucune commande de ce nom.");
                    }
                });
                crate::views::note(ui, "Flèches haut et bas pour choisir, Entrée pour lancer, Échap pour fermer.");
                self.chosen = run;
                if self.chosen.is_some() { Answer::Cancel } else { Answer::None }
            }
            Dialog::Stats(rows) => {
                egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    egui::Grid::new("stats").num_columns(8).striped(true).spacing([18.0, 4.0]).show(ui, |ui| {
                        for h in ["Rôle", "Phrases", "Réactions", "Lignage", "Boucles", "Temps", "Première", "Dernière"] {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for r in rows.iter() {
                            ui.label(&r.name);
                            for n in [r.lines, r.reactions, r.lineage, r.loops] {
                                ui.monospace(n.to_string());
                            }
                            ui.monospace(self.doc.rate.duration(r.frames));
                            for f in [r.first, r.last] {
                                ui.monospace(f.map_or(String::new(), |f| self.doc.rate.format(f)));
                            }
                            ui.end_row();
                        }
                    });
                    if rows.is_empty() {
                        crate::views::note(ui, "Aucun rôle.");
                    }
                });
                ui.add_space(6.0);
                let sum = |f: fn(&RoleStats) -> usize| rows.iter().map(f).sum::<usize>();
                ui.label(format!("Total : phrases {}, réactions {}, lignage {}.", sum(|r| r.lines), sum(|r| r.reactions), sum(|r| r.lineage)));
                crate::views::note(ui, "Lignage : 50 caractères par ligne, réactions exclues. Temps : phrases superposées comptées une fois.");
                ui.horizontal(|ui| {
                    if ui.button("Copier").clicked() {
                        ui.ctx().copy_text(stats::table(&self.doc, rows, '\t'));
                    }
                    if ui.button("Enregistrer en CSV…").clicked() {
                        self.save_stats(rows);
                    }
                });
                close_button(ui)
            }
            Dialog::Verify(list) => {
                let errors = list.iter().filter(|p| p.is_error()).count();
                let count = |n: usize, s: &str| format!("{n} {s}{}", if n > 1 { "s" } else { "" });
                ui.label(format!("{}, {}.", count(errors, "erreur"), count(list.len() - errors, "avertissement")));
                let mut go = None;
                egui::ScrollArea::vertical().max_height(220.0).min_scrolled_height(220.0).show(ui, |ui| {
                    ui.set_min_width(420.0);
                    for p in list.iter() {
                        let at = if p.line.is_some() { self.doc.rate.format(p.frame) } else { "—".into() };
                        let mut text = egui::RichText::new(format!("{at}   {}", p.message()));
                        if !p.is_error() {
                            text = text.color(ui.visuals().warn_fg_color);
                        }
                        if ui.selectable_label(false, text).clicked() {
                            go = Some(p.clone());
                        }
                    }
                });
                if let Some(p) = go {
                    // La liste date de l'ouverture : la phrase a pu disparaître depuis.
                    if let Some(i) = p.line.filter(|i| *i < self.doc.lines.len()) {
                        self.goto_line(i);
                        if p.no_role() {
                            // Comme l'original, un rôle manquant ouvre la liste des rôles.
                            *next = Some(Dialog::Roles { sel: None, then: RoleThen { target: Some(i), required: false, edit: false } });
                        }
                    }
                }
                close_button(ui)
            }
            Dialog::Preparing { path, why, done, total, .. } => {
                ui.set_min_width(420.0);
                ui.label(format!("{}", path.file_name().unwrap_or_default().to_string_lossy()));
                crate::views::note(ui, format!("Copie de travail nécessaire : {why}. L'original n'est pas modifié,\net ce fichier s'ouvrira ensuite directement."));
                let mut answer = Answer::None;
                while let Some(Ok(e)) = self.proxy_job.as_ref().map(|j| j.events.try_recv()) {
                    match e {
                        source::Event::Progress(s) => *done = s,
                        source::Event::Done => answer = Answer::Ok,
                        source::Event::Error(e) => {
                            files::warn(&e);
                            answer = Answer::Cancel;
                        }
                    }
                    if answer != Answer::None {
                        return answer;
                    }
                }
                if *total > 0.0 {
                    ui.add(egui::ProgressBar::new((*done / *total).clamp(0.0, 1.0) as f32).show_percentage());
                } else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!("{done:.0} s converties"));
                    });
                }
                if ui.button("Annuler").clicked() { Answer::Cancel } else { Answer::None }
            }
            Dialog::Shortcuts { capture, error } => {
                if let Some(i) = *capture {
                    let pressed = ui.input(|inp| inp.events.iter().find_map(|e| match e {
                        Event::Key { key, pressed: true, repeat: false, modifiers, .. } if !matches!(key, Key::Escape) => Some((*key, *modifiers)),
                        _ => None,
                    }));
                    if let Some((key, m)) = pressed {
                        *capture = None;
                        *error = match crate::command::set_key(&mut self.settings.keys, CUSTOM[i].1, key, m) {
                            Ok(()) => {
                                self.settings.save();
                                crate::command::use_keys(&self.settings.keys);
                                String::new()
                            }
                            Err(e) => e,
                        };
                    }
                }
                let h = (ui.ctx().screen_rect().height() - 70.0).max(200.0);
                // Barre pleine : on voit qu'il y a une suite.
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                egui::ScrollArea::vertical().max_height(h).min_scrolled_height(h).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible).show(ui, |ui| {
                    egui::CollapsingHeader::new("Changer un raccourci").id_salt("custom_keys").show(ui, |ui| {
                        if !error.is_empty() {
                            ui.colored_label(ui.visuals().warn_fg_color, error.as_str());
                        }
                        egui::Grid::new("custom_keys_grid").num_columns(3).striped(true).show(ui, |ui| {
                            for (i, (label, default)) in CUSTOM.iter().enumerate() {
                                ui.label(*label);
                                let now = crate::command::current(&self.settings.keys, default).to_string();
                                let text = if *capture == Some(i) { "Appuyez sur la combinaison…".to_string() } else { crate::command::shown(&now) };
                                if ui.button(egui::RichText::new(text).monospace()).on_hover_text("Cliquer, puis appuyer sur la nouvelle combinaison").clicked() {
                                    *capture = Some(i);
                                    error.clear();
                                }
                                if now != *default && ui.small_button("↺").on_hover_text(format!("Revenir à {}", crate::command::shown(default))).clicked() {
                                    self.settings.keys.remove(*default);
                                    self.settings.save();
                                    crate::command::use_keys(&self.settings.keys);
                                }
                                ui.end_row();
                            }
                        });
                    });
                    ui.add_space(8.0);
                    ui.horizontal_top(|ui| {
                        for half in 0..2 {
                            ui.vertical(|ui| {
                                for (title, rows) in HELP.iter().skip(half).step_by(2) {
                                    ui.strong(*title);
                                    egui::Grid::new(title).num_columns(2).striped(true).show(ui, |ui| {
                                        for (a, b) in *rows {
                                            ui.label(*a);
                                            ui.monospace(crate::command::key_label(b));
                                            ui.end_row();
                                        }
                                    });
                                    ui.add_space(10.0);
                                }
                            });
                            ui.add_space(24.0);
                        }
                    });
                });
                // Se ferme par la croix ou Échap.
                Answer::None
            }
            Dialog::Notes => {
                egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                    ui.set_min_width(520.0);
                    ui.label(include_str!("../../../CHANGELOG.md"));
                });
                Answer::None
            }
            Dialog::AskUpdates => {
                ui.set_max_width(440.0);
                ui.label("Rythmeo peut chercher une nouvelle version une fois par jour, en demandant à GitHub le numéro de la dernière.");
                crate::views::note(ui, "Ni vos projets ni leurs noms ne sont envoyés. Rien n'est installé sans votre accord. Ce choix se change dans les préférences.");
                ui.add_space(8.0);
                let mut answer = None;
                ui.horizontal(|ui| {
                    if ui.button("Oui, chercher").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Non").clicked() {
                        answer = Some(false);
                    }
                });
                // Fermer sans répondre : la question reviendra, et rien n'est cherché d'ici là.
                let Some(yes) = answer else { return Answer::None };
                (self.settings.updates_asked, self.settings.check_updates) = (true, yes);
                self.settings.save();
                if yes {
                    self.search_update(&ui.ctx().clone(), false);
                }
                Answer::Cancel
            }
            Dialog::Update { release, download, error } => {
                ui.set_max_width(480.0);
                self.update_dialog(ui, release, download, error)
            }
            Dialog::Tablets { address, error } => {
                ui.set_max_width(460.0);
                self.tablets(ui, address, error)
            }
            Dialog::DddAccount(f) => self.ddd_account(ui, f),
            Dialog::DddSend => self.ddd_send(ui, next),
            Dialog::Movie(f) => self.movie_dialog(ui, f),
            Dialog::DddWorks => self.ddd_works(ui, next),
            Dialog::Proposals(list) => self.proposals(ui, list),
            Dialog::DddConsent { take, name, known } => self.ddd_consent(ui, take, name, *known),
            Dialog::DddActor { name, record } => self.ddd_actor(ui, name, *record),
            Dialog::About => {
                ui.heading("Rythmeo");
                ui.label(format!("Réécriture en Rust, version {}", env!("CARGO_PKG_VERSION")));
                ui.add_space(6.0);
                ui.label("Inspirée de Cappella 3.7, logiciel distribué gratuitement par Chinkel S. A.\nCette réécriture est indépendante et n'est ni éditée ni soutenue par Chinkel.");
                ui.label("Vidéo et son : FFmpeg, programme séparé sous licence LGPL.");
                ui.add_space(6.0);
                ui.label("Logiciel libre sous licence GNU GPL version 3, fourni sans aucune garantie.
Texte complet : fichier LICENSE.txt du dossier d'installation.");
                ui.hyperlink_to("Code source", env!("CARGO_PKG_REPOSITORY"));
                close_button(ui)
            }
        }
    }

    fn update_dialog(&mut self, ui: &mut Ui, release: &updates::Release, download: &mut Option<updates::Download>, error: &mut String) -> Answer {
        ui.heading(format!("Rythmeo {} est disponible", release.version));
        crate::views::note(ui, format!("Version installée : {}", updates::CURRENT));
        ui.add_space(6.0);
        if !release.notes.is_empty() {
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                ui.set_min_width(440.0);
                ui.label(&release.notes);
            });
        }
        ui.add_space(6.0);
        let setup = release.setup.as_ref().filter(|_| updates::can_install());
        if let (Some(d), Some(asset)) = (download.as_mut(), setup) {
            ui.add(egui::ProgressBar::new(d.progress()).text(format!("Téléchargement : {:.0} Mo sur {:.0}", d.progress() * asset.size as f32 / 1e6, asset.size as f32 / 1e6)));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            if let Some(r) = d.poll() {
                match r.and_then(|p| self.install_update(&p, asset)) {
                    Ok(()) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(e) => *error = e,
                }
                *download = None;
            }
        }
        if !error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, error.as_str());
        }
        ui.separator();
        let mut a = Answer::None;
        ui.horizontal(|ui| {
            if download.is_some() {
                if ui.button("Annuler").clicked() {
                    *download = None;
                }
                return;
            }
            match setup {
                Some(asset) => {
                    if ui.button("Télécharger et installer").clicked() {
                        error.clear();
                        match updates::Download::start(asset) {
                            Ok(d) => *download = Some(d),
                            Err(e) => *error = e,
                        }
                    }
                }
                None => {
                    if ui.button("Ouvrir la page de téléchargement").clicked() {
                        let _ = open::that(release.page());
                        a = Answer::Cancel;
                    }
                }
            }
            if ui.button("Plus tard").clicked() {
                a = Answer::Cancel;
            }
            if ui.button("Ignorer cette version").clicked() {
                self.settings.skip_version = Some(release.version.clone());
                self.settings.save();
                a = Answer::Cancel;
            }
        });
        if setup.is_some() {
            crate::views::note(ui, "Rythmeo se ferme pendant l'installation, puis se rouvre.");
        }
        a
    }

    fn tablets(&mut self, ui: &mut Ui, address: &mut usize, error: &mut String) -> Answer {
        let Some(r) = &self.remote else {
            ui.label("Affiche la bande et l'image, en lecture seule, dans le navigateur d'une tablette ou d'un téléphone relié au même réseau (Wi-Fi ou câble).");
            ui.add_space(4.0);
            crate::views::note(ui, "Rien ne passe par Internet. Le partage s'arrête avec Rythmeo, ou ici. La liaison n'est pas chiffrée : à réserver à un réseau de confiance.");
            if cfg!(windows) {
                crate::views::note(ui, "Windows peut demander d'autoriser Rythmeo sur les réseaux privés : sans cet accord, les tablettes ne pourront pas se connecter.");
            }
            ui.add_space(8.0);
            if ui.button("Partager sur le réseau local").clicked() {
                match crate::remote::Server::start(&self.doc) {
                    Ok(s) => {
                        self.remote = Some(s);
                        error.clear();
                    }
                    Err(e) => *error = format!("Le partage n'a pas pu démarrer : {e}"),
                }
            }
            if !error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, error.as_str());
            }
            return close_button(ui);
        };
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        // Interroger le système à chaque image serait inutile.
        let id = egui::Id::new("adresses");
        let now = ui.input(|i| i.time);
        let cached = ui.data(|d| d.get_temp::<(f64, Vec<String>)>(id)).filter(|c| now - c.0 < 2.0 && !c.1.is_empty());
        let list = cached.unwrap_or_else(|| {
            let v = (now, r.addresses());
            ui.data_mut(|d| d.insert_temp(id, v.clone()));
            v
        }).1;
        let n = r.viewers();
        if list.is_empty() {
            ui.label("Cet ordinateur n'est relié à aucun réseau local.");
        } else {
            *address = (*address).min(list.len() - 1);
            ui.label("Scannez ce code avec la tablette, ou tapez l'adresse dans son navigateur :");
            ui.add_space(6.0);
            ui.vertical_centered(|ui| qr(ui, &list[*address], 250.0));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.monospace(&list[*address]);
                if ui.button("Copier").clicked() {
                    ui.ctx().copy_text(list[*address].clone());
                }
            });
            if list.len() > 1 {
                egui::ComboBox::from_label("Réseau, si la tablette ne trouve pas la page").selected_text(host(&list[*address])).show_ui(ui, |ui| {
                    for (i, a) in list.iter().enumerate() {
                        ui.selectable_value(address, i, host(a));
                    }
                });
            }
        }
        ui.add_space(6.0);
        ui.label(match n {
            0 => "Aucune tablette connectée.".to_string(),
            1 => "1 tablette connectée.".to_string(),
            n => format!("{n} tablettes connectées."),
        });
        crate::views::note(ui, "Désactivez la mise en veille de la tablette pendant l'enregistrement.");
        if ui.button("Arrêter le partage").clicked() {
            self.remote = None;
        }
        close_button(ui)
    }

    #[cfg(windows)]
    pub fn association_ui(&mut self, ui: &mut Ui) {
        use crate::association as a;
        // Lire le registre à chaque image serait inutile : une fois par seconde suffit.
        let id = egui::Id::new("association");
        let now = ui.input(|i| i.time);
        let cached = ui.data(|d| d.get_temp::<(f64, bool, bool)>(id)).filter(|c| now - c.0 < 1.0);
        let (_, registered, other) = cached.unwrap_or_else(|| {
            let v = (now, a::is_registered(), a::needs_confirmation());
            ui.data_mut(|d| d.insert_temp(id, v));
            v
        });
        ui.horizontal(|ui| {
            let mut result = None;
            if registered {
                ui.label("Associés à cette application.");
                if ui.button("Retirer").clicked() {
                    result = Some((a::unregister(), "Association retirée."));
                }
            } else if ui.button("Associer à Rythmeo").clicked() {
                let r = a::register();
                if r.is_ok() && a::needs_confirmation() {
                    a::open_settings();
                }
                result = Some((r, "Fichiers .detx associés à Rythmeo."));
            }
            if let Some((r, ok)) = result {
                ui.data_mut(|d| d.remove::<(f64, bool, bool)>(id));
                match r {
                    Ok(()) => self.say(ok),
                    Err(e) => files::warn(&format!("L'association a échoué : {e}")),
                }
            }
        });
        if registered && other {
            ui.horizontal(|ui| {
                ui.colored_label(ui.visuals().warn_fg_color, "Un autre programme est choisi dans Windows.");
                if ui.button("Choisir Rythmeo…").clicked() {
                    a::open_settings();
                }
            });
        }
    }

    fn poll_shots(&mut self, done: &mut i64, count: &mut usize, found: &mut Vec<i64>, message: &mut String) {
        let Some(job) = &self.shot_job else { return };
        let mut over = false;
        while let Ok(e) = job.events.try_recv() {
            match e {
                shots::Event::Shot(f) => found.push(f),
                shots::Event::Progress(n) => *done = n,
                shots::Event::Done => over = true,
                shots::Event::Error(e) => {
                    *message = e;
                    self.shot_job = None;
                    return;
                }
            }
        }
        *count = found.len();
        *message = format!("{} plan{} détecté{}", *count, if *count > 1 { "s" } else { "" }, if *count > 1 { "s" } else { "" });
        if over {
            *done = self.video.as_ref().map_or(1, |v| v.info.frames.max(1));
            self.shot_job = None;
            message.push_str(" - détection terminée.");
        }
    }
}

fn role_combo(ui: &mut Ui, id: &str, doc: &Document, sel: &mut Option<String>) {
    let name = sel.as_deref().and_then(|s| doc.role(s)).map_or("Tous les rôles", |r| &r.name);
    egui::ComboBox::from_id_salt(id).selected_text(name.to_string()).width(220.0).show_ui(ui, |ui| {
        ui.selectable_value(sel, None, "Tous les rôles");
        for r in &doc.roles {
            ui.selectable_value(sel, Some(r.id.clone()), &r.name);
        }
    });
}
