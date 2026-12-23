//! Import de sous-titres SRT, WebVTT et ASS/SSA.

use crate::model::*;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cue {
    /// Secondes depuis le début de la vidéo.
    pub start: f64,
    pub end: f64,
    pub text: String,
    /// Personnage, s'il est indiqué (champ « Name » de l'ASS, balise <v> du VTT).
    pub role: Option<String>,
    /// Seul le TTAL les donne : texte original, note, et vrai pour une voix off.
    pub vo: String,
    pub note: String,
    pub off: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Décalage en images, ajouté au timestamp de la vidéo.
    pub offset: i64,
    pub roles: bool,
    /// Retire les indications pour malentendants : [musique], (rires)…
    pub strip_sdh: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    pub added: usize,
    /// Faute de piste libre, ou hors de la journée de timecode.
    pub skipped: usize,
    pub roles: usize,
}

/// Reconnaît le format d'après le contenu, pas d'après l'extension.
pub fn parse(text: &str) -> Vec<Cue> {
    if text.trim_start_matches('\u{feff}').trim_start().starts_with('{') {
        return crate::ttal::parse(text).unwrap_or_default();
    }
    let text = text.trim_start_matches('\u{feff}');
    let ass = text.lines().any(|l| {
        let l = l.trim().to_ascii_lowercase();
        l == "[events]" || l == "[script info]"
    });
    let mut cues = if ass { parse_ass(text) } else { parse_srt(text) };
    cues.retain(|c| c.end > c.start && !c.text.is_empty());
    cues.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.end.total_cmp(&b.end)));
    // Un même texte répété au même instant (calques de style ASS) ne compte qu'une fois.
    cues.dedup_by(|b, a| a.start == b.start && a.end == b.end && a.text == b.text);
    cues
}

/// `HH:MM:SS,mmm`, `MM:SS.mmm` ou `H:MM:SS.cc`, en secondes.
fn time(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    let mut total = 0.0;
    let mut parts = 0;
    for p in s.split(':') {
        let v: f64 = p.trim().parse().ok()?;
        if !v.is_finite() || v < 0.0 {
            return None;
        }
        total = total * 60.0 + v;
        parts += 1;
    }
    (2..=3).contains(&parts).then_some(total)
}

fn parse_srt(text: &str) -> Vec<Cue> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let arrow = |l: &str| -> Option<(f64, f64)> {
        let (a, b) = l.split_once("-->")?;
        // Après l'heure de fin, le VTT peut placer des réglages et le SRT des coordonnées.
        Some((time(a)?, time(b.split_whitespace().next()?)?))
    };
    let marks: Vec<(usize, (f64, f64))> = lines.iter().enumerate().filter_map(|(i, l)| Some((i, arrow(l)?))).collect();
    marks.iter().enumerate().map(|(k, (i, (start, end)))| {
        let stop = marks.get(k + 1).map_or(lines.len(), |m| m.0);
        let mut body: Vec<&str> = lines[i + 1..stop].to_vec();
        if k + 1 < marks.len() {
            // Le numéro du sous-titre suivant précède son minutage : il n'est pas du texte.
            let last = body.last().copied().unwrap_or("");
            let preceded = body.len() < 2 || body[body.len() - 2].is_empty();
            if !last.is_empty() && preceded && (last.bytes().all(|b| b.is_ascii_digit()) || body.len() > 1) {
                body.pop();
            }
        }
        // En VTT, un bloc NOTE ou STYLE après une ligne vide n'est pas du texte.
        let body: Vec<&str> = body.into_iter().scan(false, |note, l| {
            *note = !l.is_empty() && (*note || l == "NOTE" || l.starts_with("NOTE ") || l == "STYLE" || l == "REGION");
            Some(if *note { "" } else { l })
        }).collect();
        let raw = body.join(" ");
        Cue { start: *start, end: *end, role: voice(&raw), text: clean(&entities(&strip_tags(&raw))), ..Default::default() }
    }).collect()
}

/// Personnage d'une balise VTT `<v Nom>`.
fn voice(s: &str) -> Option<String> {
    let i = s.find("<v ").map(|i| i + 3).or_else(|| s.find("<v.").and_then(|i| Some(i + 3 + s[i + 3..].find(' ')? + 1)))?;
    let name = clean(&entities(&s[i..i + s[i..].find('>')?]));
    (!name.is_empty()).then_some(name)
}

/// Retire `<i>`, `<font …>`, `{\an8}`… Un « < » isolé reste du texte.
fn strip_tags(s: &str) -> String {
    let mut o = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(['<', '{']) {
        o.push_str(&rest[..i]);
        let tail = &rest[i..];
        let (close, next) = (if tail.starts_with('<') { '>' } else { '}' }, &tail[1..]);
        let tag = if close == '>' {
            next.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c.is_ascii_digit())
        } else {
            next.starts_with('\\')
        };
        match next.find(close).filter(|_| tag) {
            Some(j) => rest = &next[j + 1..],
            None => {
                o.push_str(&tail[..1]);
                rest = next;
            }
        }
    }
    o + rest
}

fn entities(s: &str) -> String {
    s.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

fn parse_ass(text: &str) -> Vec<Cue> {
    // Ordre des champs par défaut, remplacé par la ligne « Format: » de la section.
    let mut format: Vec<String> = "layer,start,end,style,name,marginl,marginr,marginv,effect,text".split(',').map(str::to_string).collect();
    let mut events = false;
    let mut out = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            events = line.eq_ignore_ascii_case("[events]");
            continue;
        }
        let Some((key, value)) = line.split_once(':').filter(|_| events) else { continue };
        if key.eq_ignore_ascii_case("format") {
            format = value.split(',').map(|f| f.trim().to_ascii_lowercase()).collect();
        } else if key.eq_ignore_ascii_case("dialogue") {
            // Le texte, dernier champ, peut contenir des virgules.
            let f: Vec<&str> = value.splitn(format.len(), ',').collect();
            let get = |names: &[&str]| format.iter().position(|x| names.contains(&x.as_str())).and_then(|i| f.get(i)).map(|s| s.trim());
            let (Some(start), Some(end), Some(raw)) = (get(&["start"]).and_then(time), get(&["end"]).and_then(time), get(&["text"])) else { continue };
            if is_drawing(raw) {
                continue;
            }
            let role = get(&["name", "actor"]).map(clean).filter(|n| !n.is_empty());
            let t = strip_tags(raw).replace("\\N", " ").replace("\\n", " ").replace("\\h", " ");
            out.push(Cue { start, end, role, text: clean(&t), ..Default::default() });
        }
    }
    out
}

/// Dessin vectoriel (`{\p1}`) : ce n'est pas du texte.
fn is_drawing(s: &str) -> bool {
    s.match_indices("\\p").any(|(i, _)| s[i + 2..].starts_with(|c: char| c.is_ascii_digit() && c != '0'))
}

/// Retire les indications entre crochets ou parenthèses, et les notes de musique.
fn without_sdh(s: &str) -> String {
    let mut o = String::new();
    let mut depth = 0usize;
    for c in s.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' if depth > 0 => depth -= 1,
            '♪' | '♫' | '#' => {}
            c if depth == 0 => o.push(c),
            _ => {}
        }
    }
    // Parenthèse jamais refermée : on garde le texte d'origine.
    let o = clean(if depth > 0 { s } else { &o });
    if o.chars().any(char::is_alphanumeric) { o } else { String::new() }
}

impl Document {
    /// Crée une phrase par sous-titre. Les chevauchements vont sur une piste libre.
    pub fn import_subtitles(&mut self, cues: &[Cue], opt: Options) -> Report {
        let mut r = Report::default();
        let base = self.header.timestamp + opt.offset;
        let rate = self.rate;
        let frame = |s: f64| base + (s * rate.real_fps()).round() as i64;
        for c in cues {
            let text = if opt.strip_sdh { without_sdh(&c.text) } else { c.text.clone() };
            if text.is_empty() && c.vo.is_empty() {
                continue;
            }
            let (start, end) = (frame(c.start), frame(c.end).max(frame(c.start) + 1));
            if start < 0 || end >= rate.frames_per_day() {
                r.skipped += 1;
                continue;
            }
            let role = c.role.as_deref().filter(|_| opt.roles).and_then(|n| match self.role_by_name(n) {
                Some(x) => Some(x.id.clone()),
                None => {
                    r.roles += 1;
                    self.add_role(n).ok()
                }
            });
            // Les sous-titres se chevauchent souvent de quelques images : on raccourcit le précédent.
            if let Some(p) = self.lines.iter_mut().filter(|l| l.track == 0 && l.start() < start && start < l.last_frame()).last() {
                if p.last_frame() - start <= 3 && p.signs.len() == 2 {
                    p.signs[1].frame = start;
                }
            }
            let n = text.chars().count();
            let line = Line {
                role,
                text,
                signs: vec![
                    Sign { frame: start, kind: SignKind::InOpen, anchor: Some(0) },
                    Sign { frame: end, kind: SignKind::OutOpen, anchor: Some(n) },
                ],
                vo: c.vo.clone(),
                note: c.note.clone(),
                off: c.off,
                ..Default::default()
            };
            if (0..TRACKS).any(|t| self.paste_line(&line, t, start).is_ok()) {
                r.added += 1;
            } else {
                r.skipped += 1;
            }
        }
        self.sort();
        r
    }
}

impl Document {
    /// Range chaque sous-titre dans le texte VO de la phrase qu'il recouvre le plus. Renvoie (rangés, sans phrase).
    pub fn import_vo(&mut self, cues: &[Cue], opt: Options) -> (usize, usize) {
        let base = self.header.timestamp + opt.offset;
        let fps = self.rate.real_fps();
        let mut found: Vec<(usize, String)> = Vec::new();
        let mut lost = 0;
        for c in cues {
            let text = if opt.strip_sdh { without_sdh(&c.text) } else { c.text.clone() };
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if text.is_empty() {
                continue;
            }
            let (a, b) = (base as f64 + c.start * fps, base as f64 + c.end * fps);
            let shared = |l: &Line| b.min(l.last_frame() as f64) - a.max(l.start() as f64);
            let best = (0..self.lines.len()).max_by(|&i, &j| shared(&self.lines[i]).total_cmp(&shared(&self.lines[j])));
            // Un cinquième de seconde en commun, au moins : un simple contact ne compte pas.
            match best.filter(|&i| shared(&self.lines[i]) >= fps / 5.0) {
                Some(i) => found.push((i, text)),
                None => lost += 1,
            }
        }
        for (i, _) in &found {
            self.lines[*i].vo.clear();
        }
        let n = found.len();
        for (i, t) in found {
            let vo = &mut self.lines[i].vo;
            if !vo.is_empty() {
                vo.push(' ');
            }
            vo.push_str(&t);
        }
        (n, lost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: f64, end: f64, text: &str) -> Cue {
        Cue { start, end, text: text.into(), ..Default::default() }
    }
    const ALL: Options = Options { offset: 0, roles: true, strip_sdh: false };

    #[test]
    fn srt() {
        let s = "\u{feff}1\r\n00:00:01,000 --> 00:00:02,500 X1:10 Y1:20\r\n<i>Bonjour,</i>\r\n{\\an8}toi !\r\n\r\n2\r\n00:00:03.000 --> 00:00:04.000\r\n1984\r\n\r\n3\r\n00:01:00,000 --> 00:01:01,000\r\na < b &amp; c\r\n";
        assert_eq!(parse(s), [cue(1.0, 2.5, "Bonjour, toi !"), cue(3.0, 4.0, "1984"), cue(60.0, 61.0, "a < b & c")]);
    }

    #[test]
    fn untidy_srt() {
        // Sans ligne vide entre les blocs, sans numéros, vide, inversé.
        assert_eq!(parse("1\n00:00:01,0 --> 00:00:02,0\nun\n00:00:03,0 --> 00:00:04,0\ndeux"), [cue(1.0, 2.0, "un"), cue(3.0, 4.0, "deux")]);
        assert_eq!(parse("1\n00:00:01,0 --> 00:00:02,0\n\n2\n00:00:09,0 --> 00:00:08,0\nx\n"), []);
        assert_eq!(parse("n'importe quoi --> ici\n"), []);
        assert_eq!(parse(""), []);
    }

    #[test]
    fn vtt() {
        let s = "WEBVTT\n\nSTYLE\n::cue { color: red }\n\nintro\n00:01.000 --> 00:02.000 align:start\n<v.fort Zoé>Salut <b>toi</b></v>\n\nNOTE rien\nencore\n\n00:03.000 --> 00:04.000\nfin\n";
        assert_eq!(parse(s), [Cue { role: Some("Zoé".into()), ..cue(1.0, 2.0, "Salut toi") }, cue(3.0, 4.0, "fin")]);
    }

    #[test]
    fn ass() {
        let s = "[Script Info]\nTitle: x\n[V4+ Styles]\nFormat: Name\nStyle: Dialogue\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
            Dialogue: 0,0:00:01.50,0:00:03.00,Default,Akira,0,0,0,,{\\i1}Bonjour{\\i0}, toi\\Nqui es là\n\
            Comment: 0,0:00:01.50,0:00:03.00,Default,,0,0,0,,caché\n\
            Dialogue: 1,0:00:01.50,0:00:03.00,Default,Akira,0,0,0,,Bonjour, toi qui es là\n\
            Dialogue: 0,0:00:05.00,0:00:06.00,Sign,,0,0,0,,{\\p1}m 0 0 l 10 10{\\p0}\n\
            Dialogue: 0,0:00:04.00,0:00:05.00,Default,,0,0,0,,{\\pos(10,20)\\p0}deux\n";
        assert_eq!(parse(s), [Cue { role: Some("Akira".into()), ..cue(1.5, 3.0, "Bonjour, toi qui es là") }, cue(4.0, 5.0, "deux")]);
        let ssa = "[Events]\nFormat: Marked, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: Marked=0,0:00:01.00,0:00:02.00,*Default,Bob,0000,0000,0000,,ok\n";
        assert_eq!(parse(ssa)[0].role.as_deref(), Some("Bob"));
    }

    #[test]
    fn import_places_lines() {
        let mut d = Document::new();
        d.header.timestamp = 90000;
        let cues = [
            Cue { role: Some("Zoé".into()), ..cue(1.0, 2.0, "un") },
            cue(1.5, 2.5, "en même temps"),
            Cue { role: Some("zoé".into()), ..cue(3.0, 4.08, "deux") },
            cue(4.0, 5.0, "trois"),
        ];
        let r = d.import_subtitles(&cues, ALL);
        assert_eq!(r, Report { added: 4, skipped: 0, roles: 1 });
        let l: Vec<_> = d.lines.iter().map(|l| (l.start(), l.last_frame(), l.track, d.role_name(l))).collect();
        assert_eq!(l, [(90025, 90050, 0, "Zoé"), (90038, 90063, 1, ""), (90075, 90100, 0, "Zoé"), (90100, 90125, 0, "")], "petit chevauchement rogné");
        assert!(crate::verify::verify(&d).iter().all(|p| !matches!(p.kind, crate::verify::Kind::Missing { text: true, .. } | crate::verify::Kind::Missing { out: true, .. })));
        let again = crate::detx::load(&crate::detx::store(&d, "x"), None).unwrap();
        assert_eq!(again.lines, d.lines);
    }

    #[test]
    fn import_options() {
        let mut d = Document::new();
        let cues = [Cue { role: Some("Zoé".into()), ..cue(1.0, 2.0, "[rires] Viens ♪") }, cue(3.0, 4.0, "(musique)"), cue(5.0, 6.0, "ouverte (non")];
        let r = d.import_subtitles(&cues, Options { offset: -10, roles: false, strip_sdh: true });
        assert_eq!((r.added, r.roles, d.roles.len()), (2, 0, 0));
        assert_eq!(d.lines.iter().map(|l| (l.start(), l.text.as_str())).collect::<Vec<_>>(), [(15, "Viens"), (115, "ouverte (non")]);
        let r = Document::new().import_subtitles(&cues, Options { offset: -100, ..ALL });
        assert_eq!((r.added, r.skipped), (1, 2), "avant zéro : ignorés");
        // Cinq répliques simultanées pour quatre pistes.
        let five: Vec<Cue> = (0..5).map(|i| cue(1.0, 2.0, &format!("n{i}"))).collect();
        assert_eq!(Document::new().import_subtitles(&five, ALL), Report { added: 4, skipped: 1, roles: 0 });
    }

    #[test]
    fn never_panics() {
        for s in ["<", "{", "<v", "<v >", "{\\", "00:00:01,0 --> 00:00:02,0\n<v é>é", "[Events]\nDialogue: ,", "[Events]\nDialogue: 0,0:0:1,0:0:2,é", "1e999:0 --> 0:0"] {
            let _ = parse(s);
        }
    }

    #[test]
    fn original_text_goes_to_the_lines_it_covers() {
        let mut d = Document::new();
        for (a, b) in [(25, 50), (100, 150)] {
            let i = d.add_sign(0, a, SignKind::InOpen).unwrap();
            d.add_sign(0, b, SignKind::OutOpen).unwrap();
            d.lines[i].text = "x".into();
        }
        d.lines[0].vo = "ancien".into();
        let opt = Options { offset: 0, roles: false, strip_sdh: false };
        let cues = [cue(1.1, 1.9, "Hello\nyou"), cue(4.0, 5.0, "First."), cue(5.0, 6.0, "Second."), cue(6.05, 7.0, "Nobody")];
        assert_eq!(d.import_vo(&cues, opt), (3, 1));
        assert_eq!([&d.lines[0].vo, &d.lines[1].vo], ["Hello you", "First. Second."]);
        // Gardés dans le fichier, avec les notes, et retirés de ce qui part vers DDD.
        d.lines[1].note = "À \"revoir\"\navec <Zoé>".into();
        let text = crate::detx::store(&d, "x");
        assert_eq!(crate::detx::load(&text, None).unwrap(), d);
        assert!(d.to_send().lines.iter().all(|l| l.vo.is_empty() && l.note.is_empty()));
        for l in &mut d.lines {
            (l.vo, l.note) = Default::default();
        }
        assert!(!crate::detx::store(&d, "x").contains("rythmeo:"), "rien d'ajouté sans note ni VO");
    }
}
