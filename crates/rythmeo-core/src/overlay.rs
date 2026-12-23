//! Ce qu'un export vidéo dessine dans l'image, au format ASS : la bande rythmo qui défile et les sous-titres.

use crate::{export, layout, Document, Line};
use std::fmt::Write;

/// Corps de la police : libass compte la hauteur totale d'Ubuntu Light (932 + 189 pour 1000), pas son cadratin.
const TALL: f64 = 1.121;
const NAME: &str = "Ubuntu Light";
pub(crate) const STYLES: &str = "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding";

pub struct Band {
    /// Haut de la bande, en pixels, et hauteur d'une piste.
    pub top: f64,
    pub track_h: f64,
    /// Pixels par seconde.
    pub speed: f64,
    /// Posée sur l'image : l'image se devine dessous.
    pub over: bool,
    /// Fonds des pistes, impaires puis paires.
    pub colors: [[u8; 3]; 2],
    /// Barre de lecture : couleur, épaisseur en pixels, et place en fraction de la largeur.
    pub bar: ([u8; 3], f64, f64),
}

pub struct Look<'a> {
    /// Taille de l'image finale, bande comprise.
    pub size: (u32, u32),
    /// Passage du film, en secondes.
    pub range: (f64, f64),
    /// Décompte avant le passage, en secondes : la bande arrive pendant ce temps.
    pub lead: u32,
    /// Milieu des chiffres du décompte, en pixels depuis le haut.
    pub count_y: f64,
    pub band: Option<Band>,
    /// Sous-titres : avec le nom des rôles ou non, taille des lettres et distance du bas.
    pub subtitles: Option<(bool, f64, f64)>,
    /// Largeur d'un texte, pour une police d'un pixel.
    pub measure: &'a dyn Fn(&str) -> f32,
    pub color: &'a dyn Fn(&Line) -> [u8; 3],
}

/// Pistes à montrer : jusqu'à la dernière qui sert.
pub fn tracks(doc: &Document) -> u8 {
    doc.lines.iter().map(|l| l.track + 1).max().unwrap_or(1)
}

pub(crate) fn time(cs: i64) -> String {
    format!("{}:{:02}:{:02}.{:02}", cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100)
}

/// Texte sans commande ASS.
pub(crate) fn plain(s: &str) -> String {
    s.replace('\\', "/").replace('{', "(").replace('}', ")")
}

pub(crate) fn bgr(c: [u8; 3]) -> String {
    format!("&H{:02X}{:02X}{:02X}&", c[2], c[1], c[0])
}

fn boxed(w: f64, h: f64) -> String {
    format!("m 0 0 l {w:.1} 0 {w:.1} {h:.1} 0 {h:.1}{{\\p0}}")
}

pub fn ass(doc: &Document, look: &Look) -> String {
    let (w, h) = look.size;
    let (from, b) = look.range;
    let a = from - look.lead as f64;
    let mut o = format!("[Script Info]\nScriptType: v4.00+\nPlayResX: {w}\nPlayResY: {h}\nScaledBorderAndShadow: yes\nWrapStyle: 0\n\n[V4+ Styles]\n{STYLES}\n\
        Style: B,{NAME},20,&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,7,0,0,0,1\n");
    if let Some((_, size, bottom)) = look.subtitles {
        let side = w / 12;
        let _ = writeln!(o, "Style: S,{NAME},{:.0},&H00FFFFFF,&H00FFFFFF,&H00000000,&H80000000,1,0,0,0,100,100,0,0,1,{:.1},0,2,{side},{side},{bottom:.0},1", size * TALL, size * 0.07);
    }
    o.push_str("\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");
    if let Some(band) = &look.band {
        draw_band(&mut o, doc, look, band);
    }
    if let Some((names, ..)) = look.subtitles {
        for (s, to, text) in export::spoken(doc, names) {
            let (s, e) = (cs(s.max(from) - a), cs(to.min(b) - a));
            if e > s {
                let _ = writeln!(o, "Dialogue: 9,{},{},S,,0,0,0,,{}", time(s), time(e), plain(&text));
            }
        }
    }
    for n in 0..look.lead {
        let (s, size) = (n as i64 * 100, h as f64 * 0.3);
        let _ = writeln!(o, "Dialogue: 9,{},{},B,,0,0,0,,{{\\an5\\pos({:.1},{:.1})\\fs{:.1}\\bord{:.1}}}{}", time(s), time(s + 100), w as f64 / 2.0, look.count_y, size * TALL, size * 0.03, look.lead - n);
    }
    o
}

pub(crate) fn cs(t: f64) -> i64 {
    (t * 100.0).round() as i64
}

fn draw_band(o: &mut String, doc: &Document, look: &Look, band: &Band) {
    let (a, b) = (look.range.0 - look.lead as f64, look.range.1);
    let w = look.size.0 as f64;
    let (bar, thick, place) = band.bar;
    let sync = w * place;
    // Repères et boucles se voient sur un fond clair comme sur un fond sombre.
    let light = band.colors[0].iter().map(|c| *c as u32).sum::<u32>() > 382;
    let rows = tracks(doc);
    let fixed = |o: &mut String, layer: u8, x: f64, y: f64, width: f64, height: f64, color: [u8; 3], alpha: u8| {
        let _ = writeln!(o, "Dialogue: {layer},{},{},B,,0,0,0,,{{\\pos({x:.1},{y:.1})\\1c{}\\1a&H{alpha:02X}&\\p1}}{}", time(0), time(cs(b - a) + 100), bgr(color), boxed(width, height));
    };
    for t in 0..rows {
        fixed(o, 0, 0.0, band.top + t as f64 * band.track_h, w, band.track_h, band.colors[t as usize % 2], if band.over { 0x30 } else { 0 });
    }
    fixed(o, 6, sync - thick / 2.0, band.top, thick, rows as f64 * band.track_h, bar, 0);

    // Un objet qui défile : placé à la seconde `s` du film, large de `width` pixels.
    let moving = |o: &mut String, layer: u8, s: f64, width: f64, y: f64, tags: &str, body: &str| {
        let (from, to) = (cs(s - (w - sync) / band.speed - a).max(0), cs(s + (width + sync) / band.speed - a).min(cs(b - a)));
        if to <= from {
            return;
        }
        let x = |t: i64| sync + (s - a - t as f64 / 100.0) * band.speed;
        let _ = writeln!(o, "Dialogue: {layer},{},{},B,,0,0,0,,{{\\q2\\move({:.2},{y:.1},{:.2},{y:.1}){tags}}}{body}", time(from), time(to), x(from), x(to));
    };
    let sec = |f: i64| doc.rate.seconds(f - doc.header.timestamp);
    let height = rows as f64 * band.track_h;
    for &f in &doc.shots {
        moving(o, 1, sec(f), 1.5, band.top, &format!("\\1c{}\\1a&H70&\\p1", bgr([if light { 0 } else { 255 }; 3])), &boxed(1.5, height));
    }
    for l in &doc.loops {
        moving(o, 1, sec(l.frame), 3.0, band.top, &format!("\\1c{}\\p1", bgr([70, 130, 255])), &boxed(3.0, height));
    }
    for l in &doc.lines {
        let c = bgr((look.color)(l));
        let top = band.top + l.track as f64 * band.track_h;
        let (s, e) = (sec(l.start()), sec(l.last_frame().max(l.start() + 1)));
        let (y, tall) = (top + band.track_h * 0.24, band.track_h * 0.62);
        moving(o, 2, s, (e - s) * band.speed, y, &format!("\\1c{c}\\1a&HDC&\\p1"), &boxed((e - s) * band.speed, tall));
        let name = format!("{}{}", doc.role_of(l).map_or("—", |r| &r.name), if l.off { " (off)" } else { "" });
        let size = band.track_h * 0.17;
        moving(o, 3, s, (look.measure)(&name) as f64 * size + 4.0, top + band.track_h * 0.02, &format!("\\fs{:.1}\\1c{c}", size * TALL), &plain(&name).replace(' ', "\\h"));
        let chars: Vec<char> = l.text.chars().collect();
        let size = band.track_h * 0.46;
        for seg in layout::segments(l) {
            let text: String = chars[seg.char_start..seg.char_end].iter().map(|c| if *c == '\n' { ' ' } else { *c }).collect();
            let natural = (look.measure)(&text) as f64 * size;
            if natural <= 0.0 {
                continue;
            }
            let from = sec(seg.frame_start);
            let width = seg.frame_end.map_or(natural, |f| (sec(f) - from) * band.speed);
            // Espaces insécables : libass retire celles du bord, et l'étirement serait faux.
            let tags = format!("\\fs{:.1}\\fscx{:.2}\\1c{c}{}", size * TALL, 100.0 * width / natural, if l.off { "\\u1" } else { "" });
            moving(o, 4, from, width, y + tall / 2.0 - size * TALL / 2.0, &tags, &plain(&text).replace(' ', "\\h"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Sign, SignKind::*};

    #[test]
    fn the_band_meets_the_bar_on_time() {
        let mut d = Document::default();
        d.header.timestamp = 90000;
        let s = |frame, kind, anchor| Sign { frame, kind, anchor: Some(anchor) };
        d.lines.push(Line { text: "Un {mot}\\N".into(), signs: vec![s(90100, InOpen, 0), s(90150, OutOpen, 10)], ..Default::default() });
        let mut look = Look {
            size: (1000, 600), range: (2.0, 60.0), lead: 0, count_y: 200.0,
            band: Some(Band { top: 500.0, track_h: 100.0, speed: 250.0, over: false, colors: [[34, 37, 43], [40, 44, 51]], bar: ([235, 60, 50], 3.0, 0.25) }),
            subtitles: Some((false, 30.0, 110.0)), measure: &|t| t.chars().count() as f32 * 0.5, color: &|_| [255, 0, 16],
        };
        let t = ass(&d, &look);
        let text = t.lines().find(|l| l.starts_with("Dialogue: 4")).unwrap();
        // La phrase commence à 4 s, soit 2 s après le début du passage : déjà visible, sur la barre (250) à 2 s,
        // partie 2 s plus loin et 250 pixels de plus.
        assert!(text.starts_with("Dialogue: 4,0:00:00.00,0:00:05.00,") && text.contains("\\move(750.00,") && text.contains(",-500.00,"), "{text}");
        assert!(text.contains("\\1c&H1000FF&") && text.ends_with("Un\\h(mot)/N"), "{text}");
        assert!(text.contains(&format!("\\fscx{:.2}", 100.0 * 500.0 / (10.0 * 0.5 * 46.0))), "{text}");
        assert!(t.contains("Dialogue: 9,0:00:02.00,0:00:04.00,S,,0,0,0,,Un (mot)/N"), "{t}");
        // Hors du passage : rien.
        let t = {
            look.range = (20.0, 30.0);
            ass(&d, &look)
        };
        assert!(!t.contains("Dialogue: 4") && !t.contains("Dialogue: 9"));
        // Trois secondes de décompte : tout arrive trois secondes plus tard, et la bande défile déjà.
        (look.lead, look.range) = (3, (2.0, 60.0));
        let t = ass(&d, &look);
        assert!(t.contains("Dialogue: 9,0:00:05.00,0:00:07.00,S,") && t.contains("Dialogue: 4,0:00:02.00,0:00:08.00,"), "{t}");
        assert!(t.contains("Dialogue: 9,0:00:00.00,0:00:01.00,B,") && t.contains("}3\n") && t.contains("Dialogue: 9,0:00:02.00,0:00:03.00,B,") && t.contains("}1\n"), "{t}");
    }
}
