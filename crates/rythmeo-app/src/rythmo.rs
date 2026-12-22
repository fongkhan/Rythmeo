//! Dessin de la bande rythmo et interactions à la souris.

use rythmeo_core::{layout, Document, Line, SignKind, TRACKS};
use eframe::egui::{self, text::CCursor, Align2, Color32, FontId, Galley, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use rythmeo_media::wave::Wave;
use std::sync::Arc;

/// Place de la barre de synchro, en fraction de la largeur.
const SYNC: f32 = 0.25;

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
    pub dark: bool,
    pub caret: Option<Caret>,
    pub interactive: bool,
    /// Forme d'onde et décalage du son, en secondes.
    pub wave: Option<(&'a Wave, f64)>,
    /// Rôle mis en avant : les autres sont estompés.
    pub focus: Option<&'a str>,
    /// Contraste renforcé : traits plus épais, signes plus grands.
    pub bold: bool,
}

pub enum Action {
    Seek(f64),
    Track(u8),
    Edit(usize),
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
    /// Ctrl + molette : facteur de zoom.
    Zoom(f32),
    /// Clic droit : place la tête sur l'image et la piste visées.
    Context(u8, i64),
}

fn font(track_h: f32) -> FontId {
    FontId::proportional((track_h * 0.46).clamp(11.0, 160.0))
}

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
    let g = Geometry { rect, sync_x: rect.left() + rect.width() * SYNC, track_h: rect.height() / TRACKS as f32, zoom: v.zoom, pos: v.pos };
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
    let (command, alt) = ui.input(|i| (i.modifiers.command, i.modifiers.alt));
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
        let kind = if line.is_some() { 2u8 } else { (hit.is_some() || end.is_some()) as u8 };
        ui.data_mut(|d| d.insert_temp(drag_id, (kind, g.frame(origin.x))));
        if let Some(i) = line {
            out.push(Action::GrabLine(i));
        } else if let Some((i, j)) = hit {
            out.push(Action::GrabSign(i, j));
        } else if let Some((i, x)) = end {
            out.push(Action::GrabEnd(i, (g.frame(x).round() as i64).max(v.doc.lines[i].last_frame() + 1)));
        }
    }
    if resp.dragged_by(egui::PointerButton::Primary) {
        let (kind, origin) = ui.data(|d| d.get_temp::<(u8, f64)>(drag_id)).unwrap_or_default();
        if kind == 2 {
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
    if resp.drag_stopped() {
        out.push(Action::Drop);
    }
    if resp.double_clicked() {
        if let Some(i) = v.doc.line_at(track, g.frame(p.x).round() as i64) {
            out.push(Action::Track(track));
            out.push(Action::Edit(i));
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

fn paint(ui: &Ui, g: &Geometry, v: &View) {
    let p = ui.painter_at(g.rect);
    let (bg, alt, ink, faint) = if v.dark {
        (Color32::from_rgb(34, 37, 43), Color32::from_rgb(40, 44, 51), Color32::from_gray(235), Color32::from_gray(90))
    } else {
        (Color32::from_rgb(247, 244, 236), Color32::from_rgb(238, 234, 223), Color32::from_gray(20), Color32::from_gray(170))
    };
    for t in 0..TRACKS {
        let r = g.track_rect(t);
        p.rect_filled(r, 0.0, if t % 2 == 0 { bg } else { alt });
        if t == v.track {
            p.rect_filled(r, 0.0, if v.dark { Color32::from_rgb(44, 54, 72) } else { Color32::from_rgb(226, 235, 247) });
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
            p.text(Pos2::new(x + 3.0, g.rect.bottom() - 1.0), Align2::LEFT_BOTTOM, v.doc.rate.format(f), FontId::monospace(10.0), faint);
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
        p.text(Pos2::new(x + 6.0, g.rect.top() + 2.0), Align2::LEFT_TOP, format!("Boucle {}", l.number), FontId::proportional(12.0), c);
    }

    for (i, l) in v.doc.lines.iter().enumerate() {
        // Une phrase ouverte peut déborder à droite : on la garde dès qu'elle commence avant le bord.
        if l.start() > f1 || (!l.is_open() && l.last_frame() < f0) || (l.is_open() && l.last_frame() + 2000 < f0) {
            continue;
        }
        paint_line(&p, g, v, i, l, ink);
    }

    p.line_segment([Pos2::new(g.sync_x, g.rect.top()), Pos2::new(g.sync_x, g.rect.bottom())], Stroke::new(if v.bold { 4.0_f32 } else { 2.0 }, Color32::from_rgb(235, 60, 50)));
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
    let color = role.map_or(ink, |r| role_color(r.color, v.dark)).gamma_multiply(if dim { 0.3 } else { 1.0 });
    let editing = v.caret.as_ref().is_some_and(|c| c.line == idx);
    let x0 = g.x(l.start() as f64);
    let x1 = g.x(l.last_frame().max(l.start() + 1) as f64);

    let band = Rect::from_min_max(Pos2::new(x0, r.top() + r.height() * 0.2), Pos2::new(x1, r.bottom() - r.height() * 0.18));
    p.rect_filled(band, 2.0, color.gamma_multiply(if editing { 0.28 } else { 0.12 }));

    let name = role.map_or("—", |r| &r.name);
    let label = format!("{}{}", name, if l.off { " (off)" } else { "" });
    p.text(Pos2::new(x0 + 2.0, r.top() + 1.0), Align2::LEFT_TOP, label, FontId::proportional((r.height() * 0.17).clamp(9.0, 28.0)), color);

    let base_y = band.center().y;
    if v.show_text {
        let chars: Vec<char> = l.text.chars().collect();
        for s in layout::segments(l) {
            let t: String = chars[s.char_start..s.char_end].iter().map(|&c| if c == '\n' { '↵' } else { c }).collect();
            let galley = p.layout_no_wrap(t, font(g.track_h), color);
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
                    p.rect_filled(Rect::from_min_max(Pos2::new(cx(a), band.top()), Pos2::new(cx(b), band.bottom())), 0.0, Color32::from_rgba_unmultiplied(90, 150, 255, 110));
                }
            }
            p.add(Shape::galley(Pos2::new(x, top), stretch(&galley, k), color));
            if l.off {
                let y = top + galley.size().y * 0.95;
                p.line_segment([Pos2::new(x, y), Pos2::new(x + w, y)], Stroke::new(1.5_f32, color));
            }
        }
    }
    if editing {
        let c = v.caret.as_ref().unwrap();
        let x = caret_x(p, g, l, c.at);
        if p.ctx().input(|i| i.time) % 1.0 < 0.6 {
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

/// Abscisse du curseur dans une phrase étirée.
fn caret_x(p: &egui::Painter, g: &Geometry, l: &Line, at: usize) -> f32 {
    let chars: Vec<char> = l.text.chars().collect();
    let segs = layout::segments(l);
    let Some(s) = segs.iter().find(|s| s.char_start <= at && at <= s.char_end).or(segs.last()) else {
        return g.x(l.start() as f64);
    };
    let t: String = chars[s.char_start..s.char_end].iter().map(|&c| if c == '\n' { '↵' } else { c }).collect();
    let galley = p.layout_no_wrap(t, font(g.track_h), Color32::WHITE);
    let x = g.x(s.frame_start as f64);
    let w = s.frame_end.map_or(galley.size().x, |e| g.x(e as f64) - x);
    x + galley.pos_from_ccursor(CCursor::new(at - s.char_start)).left() * w / galley.size().x.max(1.0)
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
        p.add(poly(vec![at(0.0, -1.0 * d), at(0.9, 0.1 * d), at(-0.9, 0.1 * d)], col));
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
