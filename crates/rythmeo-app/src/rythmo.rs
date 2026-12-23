//! Dessin de la bande rythmo et interactions à la souris.

use rythmeo_core::{layout, verify, Document, Line, SignKind, TRACKS};
use eframe::egui::{self, text::CCursor, Align2, Color32, FontId, Galley, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use rythmeo_media::wave::Wave;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Allure de la bande, choisie dans les préférences.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    /// Fond ; sinon celui de l'apparence claire ou sombre.
    pub back: Option<[u8; 3]>,
    /// Barre de lecture : couleur, épaisseur, et place en fraction de la largeur.
    pub bar: [u8; 3],
    pub width: f32,
    pub sync: f32,
}

impl Default for Style {
    fn default() -> Self {
        Style { back: None, bar: [235, 60, 50], width: 2.0, sync: 0.25 }
    }
}

/// Styles tout faits ; ils ne changent pas la place de la barre.
pub const STYLES: [(&str, Option<[u8; 3]>, [u8; 3], f32); 4] = [
    ("Classique", None, [235, 60, 50], 2.0),
    ("Nuit", Some([10, 14, 30]), [120, 170, 255], 2.0),
    ("Papier", Some([250, 240, 215]), [190, 30, 25], 3.0),
    ("Noir et jaune", Some([0, 0, 0]), [255, 220, 0], 5.0),
];

fn blend(c: Color32, to: Color32, k: f32) -> Color32 {
    let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k) as u8;
    Color32::from_rgb(m(c.r(), to.r()), m(c.g(), to.g()), m(c.b(), to.b()))
}

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

impl Style {
    /// Vrai si les textes doivent être clairs.
    pub fn dark(&self, app: bool) -> bool {
        self.back.map_or(app, |c| 0.3 * c[0] as f32 + 0.59 * c[1] as f32 + 0.11 * c[2] as f32 <= 128.0)
    }

    /// Fonds des pistes, impaires puis paires.
    pub fn colors(&self, app: bool) -> (Color32, Color32) {
        match self.back.map(rgb) {
            None => band_colors(app),
            Some(c) => (c, blend(c, if self.dark(app) { Color32::WHITE } else { Color32::BLACK }, 0.05)),
        }
    }

    /// Vrai si le fond choisi est trop moyen pour que tout s'y lise bien.
    pub fn murky(&self) -> bool {
        self.back.is_some_and(|c| (60.0..200.0).contains(&(0.3 * c[0] as f32 + 0.59 * c[1] as f32 + 0.11 * c[2] as f32)))
    }

    /// Un fichier de réglages abîmé ne doit pas faire sortir la barre de l'écran.
    pub fn safe(self) -> Self {
        Style { width: self.width.clamp(1.0, 10.0), sync: self.sync.clamp(0.05, 0.75), ..self }
    }
}

pub struct Caret {
    pub line: usize,
    pub at: usize,
    pub sel: usize,
}

pub struct View<'a> {
    pub doc: &'a Document,
    pub pos: f64,
    /// Pixels par image.
    pub zoom: f32,
    pub track: u8,
    pub show_text: bool,
    pub show_grid: bool,
    /// Bande sombre, donc textes clairs.
    pub dark: bool,
    pub style: Style,
    pub caret: Option<Caret>,
    pub interactive: bool,
    /// Forme d'onde et décalage du son, en secondes.
    pub wave: Option<(&'a Wave, f64)>,
    /// Rôle mis en avant : les autres sont estompés.
    pub focus: Option<&'a str>,
    /// Contraste renforcé : traits plus épais, signes plus grands.
    pub bold: bool,
    /// Curseur sans clignotement.
    pub still: bool,
    /// Mots inconnus, par phrase.
    pub misses: std::collections::HashMap<usize, Vec<crate::native::Miss>>,
}

pub enum Action {
    Seek(f64),
    Track(u8),
    /// Double-clic sur une phrase : l'ouvrir, curseur à ce caractère.
    Edit(usize, usize),
    /// Phrase ouverte : curseur à ce caractère ; vrai pour étendre la sélection.
    Caret(usize, bool),
    /// Double-clic dans la phrase ouverte : prendre ce mot.
    Word(usize),
    /// Début d'un déplacement de signe (phrase, signe).
    GrabSign(usize, usize),
    /// Début du tirage de la fin d'une phrase non terminée : elle est posée sur cette image.
    GrabEnd(usize, i64),
    /// Image visée ; vrai si Alt est tenu (pas d'aimant).
    DragSign(i64, bool),
    /// Ctrl + glisser : début du déplacement d'une phrase entière.
    GrabLine(usize),
    /// Décalage depuis la prise, en images ; vrai si Alt est tenu.
    DragLine(i64, bool),
    Drop,
    Step(i64),
    /// Glisser tenu contre un bord : la bande avance de tant d'images.
    Scroll(f64),
    /// Ctrl + molette : facteur de zoom.
    Zoom(f32),
    /// Clic droit : place la tête sur l'image et la piste visées.
    Context(u8, i64),
}

fn font(track_h: f32) -> FontId {
    FontId::proportional((track_h * 0.46).clamp(11.0, 160.0))
}

/// Largeur du bord où un glisser fait défiler la bande.
const EDGE: f32 = 40.0;

struct Geometry {
    rect: Rect,
    sync_x: f32,
    track_h: f32,
    zoom: f32,
    pos: f64,
}

impl Geometry {
    fn x(&self, frame: f64) -> f32 {
        self.sync_x + ((frame - self.pos) * self.zoom as f64) as f32
    }
    fn frame(&self, x: f32) -> f64 {
        self.pos + ((x - self.sync_x) / self.zoom) as f64
    }
    fn track_rect(&self, t: u8) -> Rect {
        let y = self.rect.top() + t as f32 * self.track_h;
        Rect::from_min_size(Pos2::new(self.rect.left(), y), Vec2::new(self.rect.width(), self.track_h))
    }
    fn track_at(&self, y: f32) -> u8 {
        (((y - self.rect.top()) / self.track_h).max(0.0) as u8).min(TRACKS - 1)
    }
}

pub fn show(ui: &mut Ui, size: Vec2, v: &View) -> (Vec<Action>, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(size, if v.interactive { Sense::click_and_drag() } else { Sense::hover() });
    let g = Geometry { rect, sync_x: rect.left() + rect.width() * v.style.sync, track_h: rect.height() / TRACKS as f32, zoom: v.zoom, pos: v.pos };
    paint(ui, &g, v);
    let acts = if v.interactive { interact(ui, &g, v, &resp) } else { Vec::new() };
    (acts, resp)
}

fn interact(ui: &Ui, g: &Geometry, v: &View, resp: &egui::Response) -> Vec<Action> {
    let mut out = Vec::new();
    let drag_id = resp.id.with("sign");
    let Some(p) = resp.interact_pointer_pos().or(resp.hover_pos()) else { return out };
    let track = g.track_at(p.y);
    let sign = |p: Pos2| -> Option<(usize, usize)> {
        let mut best: Option<(f32, usize, usize)> = None;
        for (i, l) in v.doc.lines.iter().enumerate().filter(|(_, l)| l.track == g.track_at(p.y)) {
            for (j, s) in l.signs.iter().enumerate() {
                let d = (g.x(s.frame as f64) - p.x).abs();
                if d < 7.0 && best.is_none_or(|b| d < b.0) {
                    best = Some((d, i, j));
                }
            }
        }
        best.map(|b| (b.1, b.2))
    };
    let (command, alt, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.alt, i.modifiers.shift));
    // Dans le texte de la phrase ouverte, la souris tient le curseur.
    let open = v.caret.as_ref().filter(|_| v.show_text).map(|c| &v.doc.lines[c.line]);
    let in_text = |p: Pos2| open.filter(|l| {
        let end = caret_x(ui.painter(), g, l, l.char_len()).max(g.x(l.last_frame() as f64));
        g.track_at(p.y) == l.track && p.x > g.x(l.start() as f64) - 6.0 && p.x < end + 12.0
    }).map(|l| char_at(ui.painter(), g, l, p.x));
    if resp.drag_started_by(egui::PointerButton::Primary) {
        // Le signe ou la phrase visés sont sous l'endroit où le bouton a été pressé.
        let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
        let hit = if v.show_grid { sign(origin) } else { None };
        // Avec Ctrl, un signe pris juste à côté de sa phrase emmène la phrase.
        let line = command.then(|| v.doc.line_at(g.track_at(origin.y), g.frame(origin.x).round() as i64).or(hit.map(|h| h.0))).flatten();
        let end = if line.is_none() && hit.is_none() && v.show_grid {
            v.doc.open_line(g.track_at(origin.y)).map(|i| (i, open_end(ui.painter(), g, v.doc, i))).filter(|(_, x)| (x - origin.x).abs() < 9.0)
        } else {
            None
        };
        // Un signe ou la fin à tirer passent avant la sélection du texte.
        let caret = in_text(origin).filter(|_| line.is_none() && hit.is_none() && end.is_none());
        let kind = if caret.is_some() { 3u8 } else if line.is_some() { 2 } else { (hit.is_some() || end.is_some()) as u8 };
        ui.data_mut(|d| d.insert_temp(drag_id, (kind, g.frame(origin.x))));
        if let Some(i) = line {
            out.push(Action::GrabLine(i));
        } else if let Some(at) = caret {
            out.push(Action::Caret(at, shift));
        } else if let Some((i, j)) = hit {
            out.push(Action::GrabSign(i, j));
        } else if let Some((i, x)) = end {
            out.push(Action::GrabEnd(i, (g.frame(x).round() as i64).max(v.doc.lines[i].last_frame() + 1)));
        }
    }
    if resp.dragged_by(egui::PointerButton::Primary) {
        let (kind, origin) = ui.data(|d| d.get_temp::<(u8, f64)>(drag_id)).unwrap_or_default();
        if kind == 3 {
            if let Some(l) = open {
                out.push(Action::Caret(char_at(ui.painter(), g, l, p.x), true));
            }
        } else if kind == 2 {
            out.push(Action::DragLine((g.frame(p.x) - origin).round() as i64, alt));
        } else if kind == 1 {
            out.push(Action::DragSign(g.frame(p.x).round() as i64, alt));
        } else {
            let dx = resp.drag_delta().x;
            if dx != 0.0 {
                out.push(Action::Seek(v.pos - (dx / v.zoom) as f64));
            }
        }
    }
    if resp.dragged_by(egui::PointerButton::Primary) && matches!(ui.data(|d| d.get_temp::<(u8, f64)>(drag_id)), Some((1 | 2, _))) {
        // La souris a dû aller vers le bord : un signe pris tout près ne fait pas filer la bande.
        let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(p).x;
        let (left, right) = (g.rect.left() + EDGE - p.x, p.x - g.rect.right() + EDGE);
        let push = if right > 0.0 && p.x > from + 4.0 { right } else if left > 0.0 && p.x < from - 4.0 { -left } else { 0.0 };
        if push != 0.0 {
            let dt = ui.input(|i| i.stable_dt).min(0.05);
            out.push(Action::Scroll((push.clamp(-2.0 * EDGE, 2.0 * EDGE) * 12.0 * dt / v.zoom) as f64));
        }
    }
    if resp.drag_stopped() {
        out.push(Action::Drop);
    }
    if let (Some(at), true) = (in_text(p), resp.clicked() && !command) {
        out.push(if resp.double_clicked() { Action::Word(at) } else { Action::Caret(at, shift) });
    } else if resp.double_clicked() {
        if let Some(i) = v.doc.line_at(track, g.frame(p.x).round() as i64) {
            out.push(Action::Track(track));
            out.push(Action::Edit(i, char_at(ui.painter(), g, &v.doc.lines[i], p.x)));
        }
    } else if resp.clicked() {
        out.push(Action::Track(track));
        if let Some((i, j)) = sign(p) {
            out.push(Action::Seek(v.doc.lines[i].signs[j].frame as f64));
        }
    }
    if resp.secondary_clicked() {
        let f = sign(p).map_or(g.frame(p.x).floor() as i64, |(i, j)| v.doc.lines[i].signs[j].frame);
        out.push(Action::Context(track, f.max(0)));
    }
    if resp.hovered() {
        let fps = v.doc.rate.fps as i64;
        let events: Vec<(f32, egui::Modifiers)> = ui.input(|i| i.events.iter().filter_map(|e| match e {
            // Maj fait parfois tourner la molette à l'horizontale : les deux comptent.
            egui::Event::MouseWheel { delta, modifiers, .. } => Some((delta.y + delta.x, *modifiers)),
            _ => None,
        }).collect());
        out.extend(wheel_frame(events.into_iter(), fps));
    }
    out
}

/// Molette sur une image : les petits pas d'un pavé tactile s'additionnent, une action au plus par geste.
fn wheel_frame(events: impl Iterator<Item = (f32, egui::Modifiers)>, fps: i64) -> Vec<Action> {
    let mut sums = [(0.0f32, egui::Modifiers::NONE); 3];
    for (d, m) in events {
        let k = if m.command { 1 } else if m.shift { 2 } else { 0 };
        sums[k] = (sums[k].0 + d, m);
    }
    sums.into_iter().filter_map(|(d, m)| wheel(d, m, fps)).collect()
}

/// Molette : seule, une image ; avec Ctrl, zoom ; avec Maj, une seconde.
fn wheel(delta: f32, m: egui::Modifiers, fps: i64) -> Option<Action> {
    if delta == 0.0 {
        return None;
    }
    let up = delta > 0.0;
    Some(if m.command {
        Action::Zoom(if up { 1.25 } else { 0.8 })
    } else {
        let n = if m.shift { fps } else { 1 };
        Action::Step(if up { -n } else { n })
    })
}

/// Fonds des pistes, impaires puis paires.
pub fn band_colors(dark: bool) -> (Color32, Color32) {
    if dark {
        (Color32::from_rgb(34, 37, 43), Color32::from_rgb(40, 44, 51))
    } else {
        (Color32::from_rgb(247, 244, 236), Color32::from_rgb(238, 234, 223))
    }
}

/// Timecodes au pied de la bande.
pub fn time_color(dark: bool) -> Color32 {
    Color32::from_gray(if dark { 155 } else { 95 })
}

/// Tout le film en un ruban : phrases aux couleurs des rôles, boucles, part visible et tête de lecture.
/// Renvoie l'image visée par un clic ou un glisser.
pub fn overview(ui: &mut Ui, doc: &Document, (from, to): (i64, i64), pos: f64, seen: (f64, f64), dark: bool) -> Option<f64> {
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let span = (to - from).max(1) as f64;
    let x = |f: f64| rect.left() + ((f - from as f64) / span).clamp(0.0, 1.0) as f32 * rect.width();
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, band_colors(dark).0);
    let h = rect.height() / TRACKS as f32;
    for l in &doc.lines {
        let y = rect.top() + l.track as f32 * h;
        let (a, b) = (x(l.start() as f64), x(l.last_frame() as f64));
        let c = doc.role_of(l).map_or(time_color(dark), |r| role_color(r.color, dark));
        p.rect_filled(Rect::from_min_max(Pos2::new(a, y + 0.5), Pos2::new(b.max(a + 1.5), y + h - 0.5)), 0.0, c);
    }
    for l in &doc.loops {
        let x = x(l.frame as f64);
        p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.0_f32, Color32::from_rgb(70, 130, 255)));
    }
    let ink = if dark { Color32::WHITE } else { Color32::BLACK };
    let window = Rect::from_min_max(Pos2::new(x(seen.0), rect.top()), Pos2::new(x(seen.1).max(x(seen.0) + 3.0), rect.bottom()));
    p.rect_filled(window, 0.0, ink.gamma_multiply(0.14));
    p.line_segment([Pos2::new(x(pos), rect.top()), Pos2::new(x(pos), rect.bottom())], Stroke::new(2.0_f32, Color32::from_rgb(235, 60, 50)));
    resp.widget_info(|| egui::WidgetInfo::slider(true, pos - from as f64, "Vue d'ensemble"));
    let at = |p: Pos2| from as f64 + ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * span;
    let target = (resp.clicked() || resp.dragged()).then(|| resp.interact_pointer_pos()).flatten().map(at);
    if let Some(f) = resp.hover_pos().map(at) {
        resp.on_hover_text_at_pointer(doc.rate.format(f as i64));
    }
    target
}

/// Repère d'une phrase qui porte une note : un petit feuillet jaune.
pub fn note_mark(p: &egui::Painter, at: Pos2) {
    p.rect_filled(Rect::from_min_size(at, Vec2::new(9.0, 9.0)), 1.0, Color32::from_rgb(240, 200, 60));
    for y in [3.0, 6.0] {
        p.line_segment([at + Vec2::new(2.0, y), at + Vec2::new(7.0, y)], Stroke::new(1.0_f32, Color32::from_gray(60)));
    }
}

/// Bouton d'un signe : son dessin, puis sa touche.
pub fn sign_button(ui: &mut Ui, kind: SignKind, key: &str) -> egui::Response {
    icon_button(ui, kind.label(), key, |p, c, ink| draw_sign(p, c, 7.0, kind, ink))
}

pub fn icon_button(ui: &mut Ui, label: &str, key: &str, draw: impl FnOnce(&egui::Painter, Pos2, Color32)) -> egui::Response {
    let text = ui.painter().layout_no_wrap(key.into(), FontId::proportional(12.0), ui.visuals().text_color());
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(text.size().x + 30.0, 24.0), Sense::click());
    let w = ui.style().interact(&resp);
    ui.painter().rect_filled(rect, w.corner_radius, w.weak_bg_fill);
    draw(ui.painter(), Pos2::new(rect.left() + 13.0, rect.center().y), ui.visuals().strong_text_color());
    ui.painter().galley(Pos2::new(rect.left() + 24.0, rect.center().y - text.size().y / 2.0), text, ui.visuals().text_color());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    resp.on_hover_text(format!("{label} ({key})"))
}

fn paint(ui: &Ui, g: &Geometry, v: &View) {
    let p = ui.painter_at(g.rect);
    let (bg, alt) = v.style.colors(v.dark);
    let (ink, faint) = if v.dark { (Color32::from_gray(235), Color32::from_gray(90)) } else { (Color32::from_gray(20), Color32::from_gray(170)) };
    for t in 0..TRACKS {
        let r = g.track_rect(t);
        p.rect_filled(r, 0.0, if t % 2 == 0 { bg } else { alt });
        if t == v.track {
            p.rect_filled(r, 0.0, match v.style.back {
                Some(_) => blend(bg, Color32::from_rgb(90, 150, 255), 0.18),
                None if v.dark => Color32::from_rgb(44, 54, 72),
                None => Color32::from_rgb(226, 235, 247),
            });
            p.rect_filled(Rect::from_min_size(r.min, Vec2::new(4.0, r.height())), 0.0, Color32::from_rgb(90, 150, 255));
        }
    }
    let (f0, f1) = (g.frame(g.rect.left()).floor() as i64 - 1, g.frame(g.rect.right()).ceil() as i64 + 1);

    if let Some((w, offset)) = v.wave {
        // Une barre tous les deux pixels, calée sur le son : elle défile sans scintiller.
        let fps = v.doc.rate.real_fps();
        let sec = |x: f32| (g.frame(x) - v.doc.header.timestamp as f64) / fps + offset;
        let step = 2.0f32;
        let per = (step / g.zoom) as f64 / fps;
        let first = (sec(g.rect.left()) / per).floor();
        let n = (g.rect.width() / step) as usize + 2;
        let x0 = g.x((first * per - offset) * fps + v.doc.header.timestamp as f64);
        let (mid, half) = (g.rect.center().y, g.rect.height() * 0.48);
        let color = if v.dark { Color32::from_rgb(58, 78, 86) } else { Color32::from_rgb(205, 214, 208) };
        for (i, a) in w.slices(first * per, (first + n as f64) * per, n).into_iter().enumerate().filter(|x| x.1 > 0.01) {
            let x = x0 + i as f32 * step;
            p.rect_filled(Rect::from_min_max(Pos2::new(x, mid - a * half), Pos2::new(x + step - 0.5, mid + a * half)), 0.0, color);
        }
    }

    if v.show_grid {
        let fps = v.doc.rate.fps as i64;
        // Un repère par seconde, plus espacé si le zoom est faible.
        let mut step = fps;
        while (step as f32) * g.zoom < 60.0 {
            step *= 2;
        }
        let mut f = f0.max(0).div_euclid(step) * step;
        while f <= f1 {
            let x = g.x(f as f64);
            p.line_segment([Pos2::new(x, g.rect.top()), Pos2::new(x, g.rect.bottom())], Stroke::new(0.5_f32, faint.gamma_multiply(0.5)));
            p.text(Pos2::new(x + 3.0, g.rect.bottom() - 1.0), Align2::LEFT_BOTTOM, v.doc.rate.format(f), FontId::monospace(10.0), time_color(v.dark));
            f += step;
        }
    }
    for &s in v.doc.shots.iter().filter(|s| (f0..=f1).contains(s)) {
        let x = g.x(s as f64);
        p.extend(Shape::dashed_line(&[Pos2::new(x, g.rect.top()), Pos2::new(x, g.rect.bottom())], Stroke::new(if v.bold { 3.0_f32 } else { 1.5 }, ink), 6.0, 5.0));
    }
    for l in v.doc.loops.iter().filter(|l| (f0..=f1).contains(&l.frame)) {
        let (x, c) = (g.x(l.frame as f64), Color32::from_rgb(70, 130, 255));
        p.line_segment([Pos2::new(x, g.rect.top()), Pos2::new(x, g.rect.bottom())], Stroke::new(if v.bold { 5.0_f32 } else { 3.0 }, c));
        let m = g.rect.center().y;
        for d in [-1.0, 1.0] {
            p.line_segment([Pos2::new(x - 8.0, m - 8.0 * d), Pos2::new(x + 8.0, m + 8.0 * d)], Stroke::new(3.0_f32, c));
        }
        // En haut, sauf si une phrase de la première piste y écrit déjà son rôle.
        let taken = v.doc.lines.iter().any(|o| o.track == 0 && o.last_frame() >= l.frame && g.x(o.start() as f64) < x + 70.0);
        let (at, align) = if taken { (Pos2::new(x + 14.0, m), Align2::LEFT_CENTER) } else { (Pos2::new(x + 6.0, g.rect.top() + 2.0), Align2::LEFT_TOP) };
        p.text(at, align, format!("Boucle {}", l.number), FontId::proportional(12.0), c);
    }

    for (i, l) in v.doc.lines.iter().enumerate() {
        // Une phrase ouverte peut déborder à droite : on la garde dès qu'elle commence avant le bord.
        if l.start() > f1 || (!l.is_open() && l.last_frame() < f0) || (l.is_open() && l.last_frame() + 2000 < f0) {
            continue;
        }
        paint_line(&p, g, v, i, l, ink);
    }

    p.line_segment([Pos2::new(g.sync_x, g.rect.top()), Pos2::new(g.sync_x, g.rect.bottom())], Stroke::new(v.style.width.max(if v.bold { 4.0 } else { 1.0 }), rgb(v.style.bar)));
}

/// Couleur de texte d'un rôle, éclaircie sur fond sombre.
pub fn role_color(c: [u8; 3], dark: bool) -> Color32 {
    let c = c.map(|x| x as f32);
    let lum = 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
    let mix = |to: f32, k: f32| {
        let m = c.map(|x| (x + (to - x) * k) as u8);
        Color32::from_rgb(m[0], m[1], m[2])
    };
    if dark && lum < 150.0 {
        mix(255.0, (150.0 - lum) / 150.0 * 0.75)
    } else if !dark && lum > 150.0 {
        mix(0.0, 0.45)
    } else {
        mix(0.0, 0.0)
    }
}

fn paint_line(p: &egui::Painter, g: &Geometry, v: &View, idx: usize, l: &Line, ink: Color32) {
    let r = g.track_rect(l.track);
    let role = v.doc.role_of(l);
    let dim = v.focus.is_some() && l.role.as_deref() != v.focus;
    let color = role.map_or(ink, |r| role_color(r.color, v.dark)).gamma_multiply(if dim { 0.75 } else { 1.0 });
    let editing = v.caret.as_ref().is_some_and(|c| c.line == idx);
    let x0 = g.x(l.start() as f64);
    let x1 = g.x(l.last_frame().max(l.start() + 1) as f64);

    let band = Rect::from_min_max(Pos2::new(x0, r.top() + r.height() * 0.2), Pos2::new(x1, r.bottom() - r.height() * 0.18));
    p.rect_filled(band, 2.0, color.gamma_multiply(if editing { 0.28 } else { 0.12 }));

    let name = role.map_or("—", |r| &r.name);
    let label = format!("{}{}", name, if l.off { " (off)" } else { "" });
    let small = FontId::proportional((r.height() * 0.17).clamp(9.0, 28.0));
    let mut end = p.text(Pos2::new(x0 + 2.0, r.top() + 1.0), Align2::LEFT_TOP, label, small.clone(), color).right() + 8.0;
    // Repères de travail, absents de l'écran comédien : note, débit, texte VO.
    if v.show_grid {
        if !l.note.is_empty() {
            note_mark(p, Pos2::new(end, r.top() + 3.0));
            end += 16.0;
        }
        if let Some(n) = verify::too_fast(l, v.doc.rate) {
            let c = Color32::from_rgb(235, 140, 30);
            end = p.text(Pos2::new(end, r.top() + 1.0), Align2::LEFT_TOP, format!("{n} car./s"), small.clone(), c).right() + 8.0;
            p.rect_stroke(band, 2.0, Stroke::new(1.5_f32, c), egui::StrokeKind::Inside);
        }
        if !l.vo.is_empty() {
            let next = v.doc.lines.iter().filter(|o| o.track == l.track && o.start() > l.start()).map(Line::start).min();
            let limit = next.map_or(r.right(), |f| g.x(f as f64) - 6.0);
            p.with_clip_rect(p.clip_rect().intersect(Rect::from_min_max(Pos2::new(end, r.top()), Pos2::new(limit.max(end), r.bottom()))))
                .text(Pos2::new(end, r.top() + 1.0), Align2::LEFT_TOP, &l.vo, small, time_color(v.dark));
        }
    }

    let base_y = band.center().y;
    if v.show_text {
        let chars: Vec<char> = l.text.chars().collect();
        for s in layout::segments(l) {
            let galley = p.layout_no_wrap(shown(&chars[s.char_start..s.char_end], v.interactive), font(g.track_h), color);
            let x = g.x(s.frame_start as f64);
            let w = s.frame_end.map_or(galley.size().x, |e| g.x(e as f64) - x);
            if x + w < g.rect.left() || x > g.rect.right() || galley.size().x <= 0.0 {
                continue;
            }
            let k = w / galley.size().x;
            let top = base_y - galley.size().y / 2.0;
            if let Some(c) = v.caret.as_ref().filter(|c| c.line == idx && c.at != c.sel) {
                let (a, b) = (c.at.min(c.sel).max(s.char_start), c.at.max(c.sel).min(s.char_end));
                if a < b {
                    let cx = |n: usize| x + galley.pos_from_ccursor(CCursor::new(n - s.char_start)).left() * k;
                    // Fond neutre et cadre : la sélection reste lisible quelle que soit la couleur du rôle.
                    let r = Rect::from_min_max(Pos2::new(cx(a), band.top()), Pos2::new(cx(b), band.bottom()));
                    p.rect(r, 0.0, if v.dark { Color32::from_rgb(8, 12, 20) } else { Color32::WHITE }, Stroke::new(1.5_f32, Color32::from_rgb(90, 150, 255)), egui::StrokeKind::Inside);
                }
            }
            p.add(Shape::galley(Pos2::new(x, top), stretch(&galley, k), color));
            if l.off {
                let y = top + galley.size().y * 0.95;
                p.line_segment([Pos2::new(x, y), Pos2::new(x + w, y)], Stroke::new(1.5_f32, color));
            }
        }
    }
    for m in v.misses.get(&idx).into_iter().flatten() {
        // Le mot en cours de frappe n'est pas encore une faute.
        if v.caret.as_ref().is_some_and(|c| c.line == idx && c.at == m.to) {
            continue;
        }
        let (a, b, y) = (caret_x(p, g, l, m.from), caret_x(p, g, l, m.to), band.bottom() - 3.0);
        let n = ((b - a) / 4.0).max(2.0) as usize;
        let wave = (0..=n).map(|i| Pos2::new(a + (b - a) * i as f32 / n as f32, y + if i % 2 == 0 { 2.0 } else { -1.5 })).collect();
        p.add(Shape::line(wave, Stroke::new(if v.bold { 2.5_f32 } else { 1.5 }, Color32::from_rgb(235, 70, 70))));
    }
    if editing {
        let c = v.caret.as_ref().unwrap();
        let x = caret_x(p, g, l, c.at);
        if v.still || p.ctx().input(|i| i.time) % 1.0 < 0.6 {
            p.line_segment([Pos2::new(x, r.top() + 4.0), Pos2::new(x, r.bottom() - 4.0)], Stroke::new(3.0_f32, Color32::from_rgb(255, 170, 40)));
        }
    }
    if v.show_grid {
        for s in &l.signs {
            let x = g.x(s.frame as f64);
            if x < g.rect.left() - 20.0 || x > g.rect.right() + 20.0 {
                continue;
            }
            let here = l.track == v.track && s.frame == v.pos.floor() as i64;
            if !s.kind.is_bound() {
                let st = Stroke::new(1.0_f32, ink.gamma_multiply(if s.anchor.is_some() { 0.7 } else { 0.25 }));
                p.line_segment([Pos2::new(x, band.top()), Pos2::new(x, band.bottom())], st);
            }
            draw_sign(p, Pos2::new(x, r.bottom() - r.height() * 0.1), sign_size(v, r), s.kind, if here { Color32::from_rgb(255, 170, 40) } else { ink });
        }
        if v.doc.open_line(l.track) == Some(idx) {
            // Fin à tirer : estompée, car elle n'est pas encore posée.
            let mut ghost = p.clone();
            ghost.multiply_opacity(0.55);
            draw_sign(&ghost, Pos2::new(open_end(p, g, v.doc, idx), r.bottom() - r.height() * 0.1), sign_size(v, r), SignKind::OutOpen, ink);
        }
    }
}

/// Où tirer la fin d'une phrase non terminée : au bout de son texte, un peu avant le signe de la phrase suivante.
fn open_end(p: &egui::Painter, g: &Geometry, doc: &Document, idx: usize) -> f32 {
    let l = &doc.lines[idx];
    let text = if l.text.is_empty() { 0.0 } else { caret_x(p, g, l, l.char_len()) };
    let next = doc.lines.iter().filter(|o| o.track == l.track && o.start() > l.start()).map(Line::start).min();
    text.max(g.x(l.last_frame() as f64) + 24.0).min(next.map_or(f32::INFINITY, |f| g.x(f as f64) - 10.0))
}

/// Texte tel que la bande le montre : un retour à la ligne y est une marque pour qui écrit, un blanc pour qui joue.
/// `¶` et non `↵`, absent des polices.
fn shown(chars: &[char], marks: bool) -> String {
    chars.iter().map(|&c| if c != '\n' { c } else if marks { '¶' } else { ' ' }).collect()
}

/// Abscisse du curseur dans une phrase étirée.
fn caret_x(p: &egui::Painter, g: &Geometry, l: &Line, at: usize) -> f32 {
    let chars: Vec<char> = l.text.chars().collect();
    let segs = layout::segments(l);
    let Some(s) = segs.iter().find(|s| s.char_start <= at && at <= s.char_end).or(segs.last()) else {
        return g.x(l.start() as f64);
    };
    let galley = p.layout_no_wrap(shown(&chars[s.char_start..s.char_end], true), font(g.track_h), Color32::WHITE);
    let x = g.x(s.frame_start as f64);
    let w = s.frame_end.map_or(galley.size().x, |e| g.x(e as f64) - x);
    x + galley.pos_from_ccursor(CCursor::new(at - s.char_start)).left() * w / galley.size().x.max(1.0)
}

/// Caractère le plus proche de l'abscisse `px` : l'inverse de `caret_x`.
fn char_at(p: &egui::Painter, g: &Geometry, l: &Line, px: f32) -> usize {
    // Au plus quelques dizaines de caractères : les essayer tous reste instantané et juste par construction.
    (0..=l.char_len()).min_by(|a, b| {
        let d = |n: usize| (caret_x(p, g, l, n) - px).abs();
        d(*a).total_cmp(&d(*b))
    }).unwrap_or(0)
}

/// Étire horizontalement un texte mis en forme.
fn stretch(galley: &Arc<Galley>, k: f32) -> Arc<Galley> {
    let mut g = Galley::clone(galley);
    let sx = |r: &mut Rect| {
        r.min.x *= k;
        r.max.x *= k;
    };
    sx(&mut g.rect);
    sx(&mut g.mesh_bounds);
    for row in &mut g.rows {
        sx(&mut row.rect);
        sx(&mut row.visuals.mesh_bounds);
        for vtx in &mut row.visuals.mesh.vertices {
            vtx.pos.x *= k;
        }
    }
    Arc::new(g)
}

fn sign_size(v: &View, r: Rect) -> f32 {
    (r.height() * 0.11).clamp(5.0, 12.0) * if v.bold { 1.33 } else { 1.0 }
}

pub fn draw_sign(p: &egui::Painter, c: Pos2, s: f32, kind: SignKind, ink: Color32) {
    use SignKind::*;
    let at = |x: f32, y: f32| c + Vec2::new(x * s, y * s);
    let poly = |pts: Vec<Pos2>, col| Shape::convex_polygon(pts, col, Stroke::NONE);
    let st = Stroke::new((s * 0.35).max(1.5), ink);
    // Une fin porte une barre d'arrêt au pied de la flèche : elle se distingue d'un début sans les couleurs.
    let arrow = |up: bool, col: Color32| {
        let d = if up { 1.0 } else { -1.0 };
        p.add(poly(vec![at(0.0, -d), at(0.9, 0.1 * d), at(-0.9, 0.1 * d)], col));
        p.add(poly(vec![at(-0.35, 0.0), at(0.35, 0.0), at(0.35, 1.0 * d), at(-0.35, 1.0 * d)], col));
        if kind.is_out() {
            p.add(poly(vec![at(-0.95, 0.82 * d), at(0.95, 0.82 * d), at(0.95, 1.18 * d), at(-0.95, 1.18 * d)], col));
        }
    };
    match kind {
        InOpen => arrow(true, Color32::from_rgb(40, 190, 70)),
        InClose => arrow(false, Color32::from_rgb(40, 190, 70)),
        OutOpen => arrow(true, Color32::from_rgb(225, 50, 45)),
        OutClose => arrow(false, Color32::from_rgb(225, 50, 45)),
        Mpb => {
            p.line_segment([at(-1.0, -0.8), at(-1.0, 0.8)], st);
            p.line_segment([at(1.0, -0.8), at(1.0, 0.8)], st);
            p.line_segment([at(-1.0, 0.0), at(1.0, 0.0)], st);
        }
        Fvr => {
            p.line_segment([at(-0.9, -0.8), at(0.9, 0.8)], st);
            p.line_segment([at(-0.9, 0.8), at(0.9, -0.8)], st);
        }
        Weuque => {
            p.circle_filled(at(0.0, -0.4), s * 0.55, ink);
            p.line_segment([at(-0.8, 0.9), at(0.0, 0.0)], st);
            p.line_segment([at(0.8, 0.9), at(0.0, 0.0)], st);
        }
        A => {
            p.add(poly(vec![at(-1.0, -0.7), at(1.0, -0.7), at(0.5, 0.7), at(-0.5, 0.7)], ink));
        }
        O => {
            let dome = (0..=8).map(|i| {
                let a = std::f32::consts::PI * i as f32 / 8.0;
                at(-a.cos(), 0.6 - 1.3 * a.sin())
            }).collect();
            p.add(poly(dome, ink));
        }
        I => {
            p.line_segment([at(0.0, -0.9), at(0.0, 0.9)], st);
            p.line_segment([at(-0.6, -0.2), at(0.0, -0.9)], st);
            p.line_segment([at(0.6, -0.2), at(0.0, -0.9)], st);
        }
        Neutral => {
            p.add(poly(vec![at(0.0, -0.8), at(0.9, 0.8), at(-0.9, 0.8)], ink));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Modifiers;

    #[test]
    fn the_wheel_steps_zooms_and_jumps_seconds() {
        assert!(matches!(wheel(1.0, Modifiers::NONE, 25), Some(Action::Step(-1))));
        assert!(matches!(wheel(-1.0, Modifiers::NONE, 25), Some(Action::Step(1))));
        assert!(matches!(wheel(1.0, Modifiers::COMMAND, 25), Some(Action::Zoom(k)) if k > 1.0));
        assert!(matches!(wheel(-1.0, Modifiers::COMMAND, 25), Some(Action::Zoom(k)) if k < 1.0));
        assert!(matches!(wheel(-1.0, Modifiers::SHIFT, 30), Some(Action::Step(30))));
        assert!(matches!(wheel(1.0, Modifiers::SHIFT, 30), Some(Action::Step(-30))));
        assert!(wheel(0.0, Modifiers::NONE, 25).is_none());
    }

    #[test]
    fn a_trackpad_burst_is_one_action_per_frame() {
        // Un pavé tactile envoie beaucoup de petits événements dans la même image.
        let burst = [(0.2, Modifiers::NONE); 5];
        let a = wheel_frame(burst.into_iter(), 25);
        assert!(matches!(a.as_slice(), [Action::Step(-1)]), "{}", a.len());
        let zoom = [(-0.3, Modifiers::COMMAND); 4];
        assert!(matches!(wheel_frame(zoom.into_iter(), 25).as_slice(), [Action::Zoom(k)] if *k < 1.0));
        let mixed = [(0.5, Modifiers::NONE), (-0.5, Modifiers::NONE)];
        assert!(wheel_frame(mixed.into_iter(), 25).is_empty(), "aller-retour : rien");
    }
}
