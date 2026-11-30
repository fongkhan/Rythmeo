//! Exports : sous-titres (TXT et SRT), script et croisillé (RTF).

use crate::model::*;
use std::fmt::Write;

/// Sous-titrage texte, dans la forme de l'original : timecodes puis texte.
pub fn subtitles_txt(doc: &Document) -> String {
    let mut o = String::from("\r\n");
    for l in &doc.lines {
        match l.out() {
            Some(out) => {
                let _ = write!(o, " {}  {}\r\n", doc.rate.format(l.start()), doc.rate.format(out));
            }
            None => {
                let _ = write!(o, " {}\r\n", doc.rate.format(l.start()));
            }
        }
        let _ = write!(o, "{}\r\n", l.clean_text());
    }
    o
}

/// SRT, avec des temps relatifs au début de la vidéo.
pub fn subtitles_srt(doc: &Document) -> String {
    let t = |f: i64| {
        let ms = (doc.rate.seconds(f - doc.header.timestamp).max(0.0) * 1000.0).round() as i64;
        format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    };
    let mut o = String::new();
    for (n, l) in doc.lines.iter().filter(|l| !l.clean_text().is_empty()).enumerate() {
        let out = l.out().unwrap_or(l.last_frame() + 2 * doc.rate.fps as i64);
        let _ = write!(o, "{}\r\n{} --> {}\r\n{}\r\n\r\n", n + 1, t(l.start()), t(out), l.clean_text());
    }
    o
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleList {
    None,
    Loops,
    FirstTc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptKind {
    None,
    Classic,
    Documentary,
}

#[derive(Debug, Clone)]
pub struct ScriptOptions {
    pub front_page: bool,
    pub crosstab: bool,
    pub roles: RoleList,
    pub script: ScriptKind,
    pub tc_out: bool,
    /// Limite le script à ce rôle.
    pub role: Option<String>,
}

/// Lignage d'un rôle : une ligne vaut 50 caractères, réactions exclues.
pub fn line_count(doc: &Document, role: &str) -> usize {
    let n: usize = doc.lines.iter().filter(|l| l.role.as_deref() == Some(role) && !l.reac)
        .map(|l| l.clean_text().chars().count()).sum();
    n.div_ceil(50)
}

/// Boucles (indices) où le rôle parle.
pub fn loops_of(doc: &Document, role: &str) -> Vec<usize> {
    let mut v: Vec<usize> = doc.lines.iter().filter(|l| l.role.as_deref() == Some(role))
        .filter_map(|l| doc.loops.iter().rposition(|x| x.frame <= l.start())).collect();
    v.sort_unstable();
    v.dedup();
    v
}

pub fn rtf(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '\\' | '{' | '}' => {
                o.push('\\');
                o.push(c);
            }
            '\n' => o.push_str("\\line "),
            '\t' => o.push_str("\\tab "),
            c if c.is_control() => {}
            c if c.is_ascii() => o.push(c),
            c => {
                let mut b = [0u16; 2];
                for u in c.encode_utf16(&mut b) {
                    let _ = write!(o, "\\u{}?", *u as i16);
                }
            }
        }
    }
    o
}

const BORDER: &str = "\\clbrdrt\\brdrs\\brdrw10\\clbrdrl\\brdrs\\brdrw10\\clbrdrb\\brdrs\\brdrw10\\clbrdrr\\brdrs\\brdrw10";
const PAGE: i64 = 9600;

fn row(o: &mut String, widths: &[i64], cells: &[String], shaded: bool, header: bool) {
    o.push_str("\\trowd");
    if header {
        o.push_str("\\trhdr");
    }
    let mut x = 0;
    for w in widths {
        x += w;
        let _ = write!(o, "{}{BORDER}\\cellx{x}", if shaded { "\\clshdng2000" } else { "" });
    }
    o.push_str("\n\\pard\\intbl ");
    for c in cells {
        let c = rtf(c);
        if header {
            let _ = write!(o, "{{\\b {c}}}\\cell ");
        } else {
            let _ = write!(o, "{c}\\cell ");
        }
    }
    o.push_str("\\row\\pard\n");
}

pub fn script_rtf(doc: &Document, opt: &ScriptOptions, generator: &str) -> String {
    let h = &doc.header;
    let mut o = String::from("{\\rtf1\\ansi\\ansicpg1252\\deff1\\deflang1036{\\fonttbl{\\f0\\fmodern Courier New;}{\\f1\\fswiss Arial;}}\n");
    let _ = writeln!(o, "{{\\*\\generator {};}}{{\\info{{\\author {}}}}}", rtf(generator), rtf(&h.author1.full()));
    o.push_str("\\paperw11906\\paperh16838\\margl1150\\margr1150\\margt1440\\margb1440\n");
    let mut head = h.title.clone();
    if !h.episode.is_empty() {
        let _ = write!(head, " – Épisode {}", h.episode);
    }
    let _ = writeln!(o, "{{\\header\\pard\\f1\\fs18 {}\\par}}", rtf(&head));
    o.push_str("{\\footer\\pard\\qc\\f1\\fs18 Page {\\field{\\*\\fldinst PAGE}{\\fldrslt 1}}/{\\field{\\*\\fldinst NUMPAGES}{\\fldrslt 1}}\\par}\n\\f1\\fs22\n");
    let mut parts: Vec<String> = Vec::new();
    if opt.front_page {
        parts.push(front_page(doc));
    }
    if opt.roles != RoleList::None {
        parts.push(role_list(doc, opt.roles));
    }
    if opt.crosstab {
        parts.push(crosstab(doc));
    }
    if opt.script != ScriptKind::None {
        parts.push(script(doc, opt));
    }
    o.push_str(&parts.join("\\page\n"));
    o.push_str("}\n");
    o
}

fn title(t: &str) -> String {
    format!("\\pard\\sb200\\sa300{{\\b\\fs32 {}}}\\par\\pard\\fs22\n", rtf(t))
}

fn front_page(doc: &Document) -> String {
    let h = &doc.header;
    let mut o = String::new();
    let authors: Vec<String> = [h.author1.full(), h.author2.full()].into_iter().filter(|s| !s.is_empty()).collect();
    if !authors.is_empty() {
        let _ = writeln!(o, "\\pard Auteur(s) : {}\\par", rtf(&authors.join(" & ")));
    }
    if !h.detector.full().is_empty() {
        let _ = writeln!(o, "\\pard {} {}\\par", rtf("Détecteur :"), rtf(&h.detector.full()));
    }
    let _ = writeln!(o, "\\pard\\qc\\sb3500{{\\b\\fs56 {}}}\\par", rtf(&h.title));
    if !h.title2.is_empty() {
        let _ = writeln!(o, "\\pard\\qc{{\\fs36 {}}}\\par", rtf(&h.title2));
    }
    let mut ep = String::new();
    if !h.season.is_empty() {
        let _ = write!(ep, "Saison {} ", h.season);
    }
    if !h.episode.is_empty() {
        let _ = write!(ep, "Épisode {}", h.episode);
    }
    for t in [ep.trim(), &h.episode_title, &h.episode_title2] {
        if !t.is_empty() {
            let _ = writeln!(o, "\\pard\\qc\\sb200{{\\fs30 {}}}\\par", rtf(t));
        }
    }
    for (label, v) in [("Notes :", &h.notes), ("Résumé :", &h.summary)] {
        if !v.is_empty() {
            let _ = writeln!(o, "\\pard\\sb600{{\\b {}}}\\line {}\\par", rtf(label), rtf(v));
        }
    }
    o
}

fn role_list(doc: &Document, kind: RoleList) -> String {
    let mut o = title("Liste des rôles");
    let w = [2200, 1000, 800, 2600, 3000];
    let col = if kind == RoleList::Loops { "Boucles" } else { "Premier TC" };
    row(&mut o, &w, &["Nom", "Lignage", "Sexe", col, "Description"].map(String::from), false, true);
    let mut total = 0;
    for (i, r) in doc.roles.iter().enumerate() {
        let n = line_count(doc, &r.id);
        total += n;
        let sex = match r.gender {
            Gender::Male => "M",
            Gender::Female => "F",
            Gender::Neutral => "",
        };
        let info = if kind == RoleList::Loops {
            loops_of(doc, &r.id).iter().map(|&i| doc.loops[i].number.to_string()).collect::<Vec<_>>().join(", ")
        } else {
            doc.lines.iter().find(|l| l.role.as_deref() == Some(&r.id)).map(|l| doc.rate.format(l.start())).unwrap_or_default()
        };
        row(&mut o, &w, &[r.name.clone(), n.to_string(), sex.into(), info, r.description.clone()], i % 2 == 1, false);
    }
    let _ = writeln!(o, "\\pard\\sb200 {} {}\\line Lignage total : {total}\\par\\pard", rtf("Nombre de rôles :"), doc.roles.len());
    o
}

fn crosstab(doc: &Document) -> String {
    const COLS: usize = 18;
    let mut o = title("Croisillé");
    if doc.loops.is_empty() {
        o.push_str("\\pard Aucune boucle.\\par\n");
        return o;
    }
    let used: Vec<(&Role, Vec<usize>)> = doc.roles.iter().map(|r| (r, loops_of(doc, &r.id))).filter(|x| !x.1.is_empty()).collect();
    let all: Vec<usize> = (0..doc.loops.len()).collect();
    for chunk in all.chunks(COLS) {
        let mut w = vec![2200];
        w.extend(chunk.iter().map(|_| (PAGE - 2200) / COLS as i64));
        o.push_str("\\fs16\n");
        let mut head = vec!["Rôle".to_string()];
        head.extend(chunk.iter().map(|&i| doc.loops[i].number.to_string()));
        row(&mut o, &w, &head, false, true);
        for (k, (r, v)) in used.iter().enumerate() {
            let mut c = vec![r.name.clone()];
            c.extend(chunk.iter().map(|i| if v.contains(i) { "X".into() } else { String::new() }));
            row(&mut o, &w, &c, k % 2 == 1, false);
        }
        o.push_str("\\pard\\fs22\\par\n");
    }
    o
}

fn script(doc: &Document, opt: &ScriptOptions) -> String {
    let mut o = title("Script");
    let r = doc.rate;
    let mut next = 0;
    for l in &doc.lines {
        while next < doc.loops.len() && doc.loops[next].frame <= l.start() {
            let lp = &doc.loops[next];
            let s = match doc.loop_end(next) {
                Some(e) => format!("Boucle {}\tde {} à {}\tDurée : {}", lp.number, r.format(lp.frame), r.format(e), r.duration(e - lp.frame)),
                None => format!("Boucle {}\tde {}", lp.number, r.format(lp.frame)),
            };
            let _ = writeln!(o, "\\pard\\keepn\\brdrt\\brdrs\\brdrw15\\brsp20\\brdrb\\brdrs\\brdrw15\\brsp20\\sb400\\sa300\\tx1800\\tx6200{{\\b {}}}\\par", rtf(&s));
            next += 1;
        }
        if opt.role.is_some() && l.role != opt.role {
            continue;
        }
        let name = match doc.role_name(l) {
            "" => "???",
            n => n,
        };
        let off = if l.off { " (off)" } else { "" };
        let mut tc = r.format(l.start());
        if let Some(f) = l.out().filter(|_| opt.tc_out) {
            let _ = write!(tc, " - {}", r.format(f));
        }
        if opt.script == ScriptKind::Documentary {
            let _ = writeln!(o, "\\pard\\keepn\\sb120{{\\b {tc}}}\\line {}{off}\\par\\pard\\sa100 {}\\par", rtf(name), rtf(&l.clean_text()));
        } else {
            let _ = writeln!(o, "\\pard\\fi-2400\\li2400\\tx2400\\sa100{{\\b {}{off}}}\\tab {}  {{\\fs16 [{tc}]}}\\par", rtf(name), rtf(&l.clean_text()));
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use SignKind::*;

    fn doc() -> Document {
        let mut d = Document::new();
        d.header.timestamp = 1000;
        let id = d.add_role("Zoé {x}").unwrap();
        d.add_loop(1000).unwrap();
        d.add_sign(0, 1025, InOpen).unwrap();
        d.insert_text(0, 0, "  Salut   toi ");
        d.add_sign(0, 1050, OutOpen).unwrap();
        d.lines[0].role = Some(id);
        d
    }

    #[test]
    fn txt() {
        assert_eq!(subtitles_txt(&doc()), "\r\n 00:00:41:00  00:00:42:00\r\nSalut toi\r\n");
    }

    #[test]
    fn srt() {
        assert_eq!(subtitles_srt(&doc()), "1\r\n00:00:01,000 --> 00:00:02,000\r\nSalut toi\r\n\r\n");
    }

    #[test]
    fn rtf_is_balanced_and_complete() {
        let d = doc();
        for script in [ScriptKind::Classic, ScriptKind::Documentary] {
            let o = ScriptOptions { front_page: true, crosstab: true, roles: RoleList::Loops, script, tc_out: true, role: None };
            let s = script_rtf(&d, &o, "test");
            let t = s.replace("\\{", "").replace("\\}", "");
            assert_eq!(t.matches('{').count(), t.matches('}').count());
            assert!(s.is_ascii());
            for x in ["Salut toi", "Zo\\u233? \\{x\\}", "Boucle 1", "00:00:42:00"] {
                assert!(s.contains(x), "{x}");
            }
        }
    }

    #[test]
    fn line_counting() {
        let mut d = doc();
        let id = d.roles[0].id.clone();
        assert_eq!(line_count(&d, &id), 1);
        d.lines[0].text = "x".repeat(101);
        assert_eq!(line_count(&d, &id), 3);
    }
}
