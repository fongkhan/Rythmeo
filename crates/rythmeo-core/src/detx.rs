//! Lecture et écriture du format DetX (Cappella 2 et 3).

use crate::model::*;
use crate::timecode::{raw_frame_field, Rate};
use roxmltree::{Document as Xml, Node};
use std::fmt::Write;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("XML invalide : {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("le fichier n'est pas un DetX (élément <{0}> absent)")]
    Missing(&'static str),
}

/// Décode UTF-8, UTF-16 (avec BOM) ou, à défaut, Windows-1252.
pub fn decode(bytes: &[u8]) -> String {
    match bytes {
        [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => {
            let b = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
            match std::str::from_utf8(b) {
                Ok(s) => s.to_string(),
                Err(_) => cp1252(b),
            }
        }
    }
}

fn utf16(b: &[u8], f: fn([u8; 2]) -> u16) -> String {
    let v: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| f([c[0], c[1]])).collect();
    String::from_utf16_lossy(&v)
}

pub fn cp1252(b: &[u8]) -> String {
    const HI: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
        '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    b.iter().map(|&c| if (0x80..0xa0).contains(&c) { HI[c as usize - 0x80] } else { c as char }).collect()
}

/// Cappella compte toujours à 25 i/s, même avec une vidéo à une autre cadence.
/// `rate` force une cadence ; sinon c'est celle déclarée, ou déduite si le fichier dépasse 25 images.
pub fn load(text: &str, rate: Option<Rate>) -> Result<Document, Error> {
    let xml = Xml::parse(text)?;
    let root = xml.root_element();
    let body = find(root, "body").ok_or(Error::Missing("body"))?;
    let roles = find(root, "roles").ok_or(Error::Missing("roles"))?;
    let rate = rate.or_else(|| declared_rate(root)).unwrap_or_else(|| guess_rate(root));
    let mut doc = Document { rate, ..Document::new() };
    doc.ddd = load_ext(root);

    for n in roles.children().filter(|c| c.has_tag_name("role")) {
        let name = n.attribute("name").unwrap_or("").trim().to_string();
        let mut id = n.attribute("id").unwrap_or("").to_string();
        if id.is_empty() {
            id = doc.make_role_id(&name);
        }
        if doc.role(&id).is_some() {
            continue;
        }
        doc.roles.push(Role {
            name: if name.is_empty() { id.clone() } else { name },
            id,
            gender: match n.attribute("gender") {
                Some("male") => Gender::Male,
                Some("female") => Gender::Female,
                _ => Gender::Neutral,
            },
            color: n.attribute("color").and_then(parse_color).unwrap_or_default(),
            description: n.attribute("description").unwrap_or("").to_string(),
            image: find(n, "image").map(text_of).filter(|s| !s.is_empty()),
        });
    }

    let mut first: Option<(i64, i32)> = None;
    for n in body.children().filter(Node::is_element) {
        match n.tag_name().name() {
            "line" => doc.lines.extend(load_line(n, &doc)),
            "shot" => doc.shots.extend(tc(n, rate)),
            "loop" => {
                if let Some(frame) = tc(n, rate) {
                    let number = n.attribute("number").and_then(|s| s.trim().parse().ok()).unwrap_or(0);
                    if first.is_none_or(|(f, _)| frame < f) {
                        first = Some((frame, number));
                    }
                    doc.loops.push(Loop { frame, number });
                }
            }
            _ => {}
        }
    }
    for n in root.descendants().filter(|n| n.has_tag_name("bookmark")) {
        if let Some(frame) = find(n, "tc").and_then(|t| rate.parse(&text_of(t))) {
            doc.bookmarks.push(Bookmark { frame, label: find(n, "label").map(text_of).unwrap_or_default() });
        }
    }

    if let Some(h) = find(root, "header") {
        load_header(h, &mut doc.header, rate);
        // Numéro conservé même sans boucle (extension de cette version).
        if first.is_none() {
            first = find(h, "videofile").and_then(|v| v.attribute("first_loop")?.parse().ok()).map(|n| (0, n));
        }
    }
    // Comme l'original, une première boucle numérotée 0 devient la boucle 1.
    doc.first_loop = first.map_or(1, |(_, n)| n).max(1);
    doc.sort();
    Ok(doc)
}

/// Adresse des marques : celle du contrat sous n'importe quel préfixe, sinon celle du préfixe « ddd ».
fn mark_ns<'a>(root: Node<'a, 'a>) -> Option<&'a str> {
    let ours = root.descendants().any(|n| n.namespaces().any(|x| x.uri() == DDD_NS));
    if ours { Some(DDD_NS) } else { root.descendants().find_map(|n| n.lookup_namespace_uri(Some("ddd"))) }
}

/// Espace de noms des notes et du texte VO, écrits seulement s'il y en a.
const NS: &str = "urn:rythmeo:detx:1";

/// Marques d'un élément : (nom, valeur).
fn marks(n: Node, ns: Option<&str>) -> Vec<(String, String)> {
    n.attributes().filter(|a| ns.is_some() && a.namespace() == ns).map(|a| (a.name().to_string(), a.value().to_string())).collect()
}

/// Retire de `v` la marque `name` et la rend.
fn take(v: &mut Vec<(String, String)>, name: &str) -> Option<String> {
    let i = v.iter().position(|m| m.0 == name)?;
    Some(v.remove(i).1)
}

fn load_ext<'a>(root: Node<'a, 'a>) -> Option<DocExt> {
    // L'espace de noms peut n'être déclaré que sur une phrase.
    let ns = mark_ns(root)?;
    let mut other = marks(root, Some(ns));
    Some(DocExt { ns: ns.to_string(), export: take(&mut other, "export"), other })
}

fn load_line(n: Node, doc: &Document) -> Option<Line> {
    let mut l = Line {
        role: n.attribute("role").filter(|id| doc.role(id).is_some()).map(str::to_string),
        track: n.attribute("track").and_then(|s| s.trim().parse::<u8>().ok()).unwrap_or(0).min(TRACKS - 1),
        off: n.attribute("voice") == Some("off"),
        reac: n.attribute("type") == Some("reac"),
        ..Default::default()
    };
    let mut other = marks(n, doc.ddd.as_ref().map(|d| d.ns.as_str()));
    if !other.is_empty() {
        l.ddd = Some(LineExt { id: take(&mut other, "id"), tmp: take(&mut other, "tmp"), other, was: None });
    }
    l.note = n.attribute((NS, "note")).unwrap_or("").to_string();
    l.vo = n.attribute((NS, "vo")).unwrap_or("").to_string();
    let mut len = 0;
    for c in n.children().filter(Node::is_element) {
        match c.tag_name().name() {
            "lipsync" => {
                if let Some(frame) = tc(c, doc.rate) {
                    let anchor = (c.attribute("link") != Some("off")).then_some(len);
                    l.signs.push(Sign { frame, kind: SignKind::from_xml(c.attribute("type").unwrap_or("")), anchor });
                }
            }
            "text" => {
                let t: String = c.children().filter_map(|x| x.text()).collect();
                let t = t.replace("\r\n", "\n");
                len += t.chars().count();
                l.text.push_str(&t);
            }
            "br" => {
                l.text.push('\n');
                len += 1;
            }
            _ => {}
        }
    }
    l.sort_signs();
    (!l.signs.is_empty()).then_some(l)
}

fn load_header(h: Node, d: &mut Header, rate: Rate) {
    let text = |name| find(h, name).map(text_of).unwrap_or_default();
    let attr = |el: &str, name: &str| find(h, el).and_then(|n| n.attribute(name)).unwrap_or("").to_string();
    let person = |el: &str| Person { name: attr(el, "name"), firstname: attr(el, "firstname") };
    d.title = text("title");
    d.title2 = text("title2");
    d.episode = attr("episode", "number");
    d.season = attr("episode", "season");
    d.episode_title = attr("episode", "title");
    d.episode_title2 = attr("episode", "title2");
    d.detector = person("detector");
    d.author1 = person("first-author");
    if d.author1 == Person::default() {
        d.author1 = person("author");
    }
    d.author2 = person("second-author");
    for (name, field) in [
        ("country", &mut d.country),
        ("diffuser", &mut d.diffuser),
        ("director", &mut d.director),
        ("actors", &mut d.actors),
        ("distributor", &mut d.distributor),
        ("year", &mut d.year),
        ("producer", &mut d.producer),
    ] {
        *field = attr("production", name);
    }
    d.notes = text("notes");
    d.summary = text("summary");
    d.video = text("videofile");
    d.audio = text("audiofile");
    d.timestamp = rate.parse(&attr("videofile", "timestamp")).unwrap_or(0);
    d.last_frame = find(h, "last_position").and_then(|n| tc(n, rate))
        .or_else(|| rate.parse(&attr("videofile", "last_position")))
        .unwrap_or(d.timestamp);
    d.last_track = attr("last_position", "track").parse::<u8>().unwrap_or(0).min(TRACKS - 1);
}

pub fn store(doc: &Document, version: &str) -> String {
    let mut o = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\" ?>\n");
    let h = &doc.header;
    let rate = doc.rate;
    o += "<detx copyright=\"Rythmeo\"";
    let marked = doc.ddd.as_ref().filter(|_| doc.is_marked());
    if let Some(d) = marked {
        let _ = write!(o, " xmlns:ddd=\"{}\"", esc(&d.ns));
        store_marks(&mut o, &[("export", &d.export)], &d.other);
    }
    if doc.lines.iter().any(|l| !l.note.is_empty() || !l.vo.is_empty()) {
        let _ = write!(o, " xmlns:rythmeo=\"{NS}\"");
    }
    o += ">\n\n  <header>\n";
    element(&mut o, "cappella", &[("version", version)], "");
    element(&mut o, "title", &[], &h.title);
    element(&mut o, "title2", &[], &h.title2);
    element(&mut o, "episode", &[("number", &h.episode), ("season", &h.season), ("title", &h.episode_title), ("title2", &h.episode_title2)], "");
    element(&mut o, "production", &[("country", &h.country), ("diffuser", &h.diffuser), ("director", &h.director), ("actors", &h.actors),
        ("distributor", &h.distributor), ("year", &h.year), ("producer", &h.producer)], "");
    for (name, p) in [("detector", &h.detector), ("first-author", &h.author1), ("second-author", &h.author2)] {
        element(&mut o, name, &[("firstname", &p.firstname), ("name", &p.name)], "");
    }
    element(&mut o, "notes", &[], &h.notes);
    element(&mut o, "summary", &[], &h.summary);
    // Extensions de cette version, écrites seulement quand l'original perdrait l'information.
    let fps = rate.fps.to_string();
    let first = doc.first_loop.to_string();
    let timestamp = rate.format(h.timestamp);
    let mut video = vec![("timestamp", timestamp.as_str())];
    if rate != Rate::default() {
        video.push(("fps", &fps));
        video.push(("drop", if rate.drop { "1" } else { "0" }));
    }
    if doc.loops.is_empty() && doc.first_loop != 1 {
        video.push(("first_loop", &first));
    }
    element(&mut o, "videofile", &video, &h.video);
    element(&mut o, "audiofile", &[], &h.audio);
    let _ = writeln!(o, "    <last_position timecode=\"{}\" track=\"{}\"/>\n  </header>", rate.format(h.last_frame), h.last_track);

    o += "  <roles>\n";
    for r in &doc.roles {
        let gender = match r.gender {
            Gender::Male => " gender=\"male\"",
            Gender::Female => " gender=\"female\"",
            Gender::Neutral => "",
        };
        let _ = write!(o, "    <role color=\"#{:02X}{:02X}{:02X}\" description=\"{}\"{} id=\"{}\" name=\"{}\"",
            r.color[0], r.color[1], r.color[2], esc(&r.description), gender, esc(&r.id), esc(&r.name));
        match &r.image {
            Some(i) => {
                let _ = writeln!(o, "><image>{}</image></role>", esc(i));
            }
            None => o += "/>\n",
        }
    }
    o += "  </roles>\n";
    if !doc.bookmarks.is_empty() {
        o += "  <bookmarks>\n";
        for b in &doc.bookmarks {
            let _ = writeln!(o, "    <bookmark><tc>{}</tc><label>{}</label></bookmark>", rate.format(b.frame), esc(&b.label));
        }
        o += "  </bookmarks>\n";
    }
    o += "  <body>\n";
    enum Item<'a> {
        Loop(&'a Loop),
        Shot(i64),
        Line(&'a Line),
    }
    let mut items: Vec<(i64, u8, Item)> = Vec::new();
    items.extend(doc.loops.iter().map(|l| (l.frame, 0, Item::Loop(l))));
    items.extend(doc.shots.iter().map(|&f| (f, 1, Item::Shot(f))));
    items.extend(doc.lines.iter().map(|l| (l.start(), 2, Item::Line(l))));
    items.sort_by_key(|i| (i.0, i.1));
    for (_, _, it) in &items {
        match it {
            Item::Loop(l) => {
                let _ = writeln!(o, "    <loop timecode=\"{}\" number=\"{}\"/>", rate.format(l.frame), l.number);
            }
            Item::Shot(f) => {
                let _ = writeln!(o, "    <shot timecode=\"{}\"/>", rate.format(*f));
            }
            Item::Line(l) => store_line(&mut o, l, rate, marked.is_some()),
        }
    }
    o += "  </body>\n</detx>\n";
    o
}

fn store_marks(o: &mut String, known: &[(&str, &Option<String>)], other: &[(String, String)]) {
    let known = known.iter().filter_map(|(k, v)| v.as_deref().map(|v| (*k, v)));
    for (k, v) in known.chain(other.iter().map(|(k, v)| (k.as_str(), v.as_str()))) {
        let _ = write!(o, " ddd:{k}=\"{}\"", esc(v));
    }
}

/// `marked` : le document déclare l'espace de noms « ddd: ».
fn store_line(o: &mut String, l: &Line, rate: Rate, marked: bool) {
    o.push_str("    <line");
    if let Some(r) = &l.role {
        let _ = write!(o, " role=\"{}\"", esc(r));
    }
    let _ = write!(o, " track=\"{}\"", l.track);
    if l.off {
        o.push_str(" voice=\"off\"");
    }
    if l.reac {
        o.push_str(" type=\"reac\"");
    }
    if let Some(d) = l.ddd.as_ref().filter(|_| marked) {
        store_marks(o, &[("id", &d.id), ("tmp", &d.tmp)], &d.other);
    }
    for (name, v) in [("note", &l.note), ("vo", &l.vo)] {
        if !v.is_empty() {
            let _ = write!(o, " rythmeo:{name}=\"{}\"", esc(v));
        }
    }
    o.push_str(">\n");
    let chars: Vec<char> = l.text.chars().collect();
    let mut pos = 0;
    let mut emit = |o: &mut String, to: usize| {
        let to = to.min(chars.len()).max(pos);
        let run: String = chars[pos..to].iter().collect();
        for (i, part) in run.split('\n').enumerate() {
            if i > 0 {
                o.push_str("      <br/>\n");
            }
            if !part.is_empty() {
                let _ = writeln!(o, "      <text>{}</text>", esc(part));
            }
        }
        pos = to;
    };
    for s in &l.signs {
        if let Some(a) = s.anchor {
            emit(o, a);
        }
        let _ = writeln!(o, "      <lipsync timecode=\"{}\" type=\"{}\"{}/>", rate.format(s.frame), s.kind.xml(),
            if s.anchor.is_none() { " link=\"off\"" } else { "" });
    }
    emit(o, usize::MAX);
    o.push_str("    </line>\n");
}

/// Écrit un élément d'en-tête ; comme l'original, rien de vide n'est écrit.
fn element(o: &mut String, name: &str, attrs: &[(&str, &str)], text: &str) {
    if text.is_empty() && attrs.iter().all(|a| a.1.is_empty()) {
        return;
    }
    let _ = write!(o, "    <{name}");
    for (k, v) in attrs.iter().filter(|a| !a.1.is_empty()) {
        let _ = write!(o, " {k}=\"{}\"", esc(v));
    }
    if text.is_empty() {
        o.push_str("/>\n");
    } else {
        let _ = writeln!(o, ">{}</{name}>", esc(text));
    }
}

fn find<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.descendants().skip(1).find(|c| c.is_element() && c.tag_name().name() == name)
}

fn text_of(n: Node) -> String {
    n.children().filter_map(|c| c.text()).collect::<String>().trim().to_string()
}

fn raw_tc<'a>(n: Node<'a, '_>) -> Option<&'a str> {
    n.attribute("tc").or_else(|| n.attribute("timecode"))
}

fn tc(n: Node, rate: Rate) -> Option<i64> {
    rate.parse(raw_tc(n)?)
}

fn parse_color(s: &str) -> Option<[u8; 3]> {
    let v = u32::from_str_radix(s.trim().trim_start_matches('#'), 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

fn declared_rate(root: Node) -> Option<Rate> {
    let v = find(root, "videofile")?;
    let fps = v.attribute("fps")?.parse().ok()?;
    let r = Rate::new(fps, v.attribute("drop") == Some("1"));
    // Une cadence trop basse ferait perdre des signes : on ne la croit pas.
    (r.fps as i64 > max_frame_field(root)).then_some(r)
}

/// Le DetX d'origine ne dit pas sa cadence : on regarde les numéros d'image utilisés.
fn guess_rate(root: Node) -> Rate {
    let fps = match max_frame_field(root) {
        0..=24 => 25,
        25..=29 => 30,
        30..=49 => 50,
        _ => 60,
    };
    Rate::new(fps, false)
}

fn max_frame_field(root: Node) -> i64 {
    root.descendants().filter(Node::is_element).filter_map(raw_tc).filter(|s| !s.starts_with("88"))
        .filter_map(raw_frame_field).max().unwrap_or(0)
}

/// Échappe le XML et retire les caractères de contrôle interdits.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\n' => o.push_str("&#10;"),
            '\t' => o.push_str("&#9;"),
            c if (c as u32) < 0x20 || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<detx copyright="Chinkel S.A., 2007-2011"><header><cappella version="3.7.0"/>
<title>Essai</title><title2/><episode number="4" season="1" title="Pilote" title2=""/>
<first-author name="Dupont" firstname="Jeanne"/>
<videofile timestamp="01:00:00:00">C:\films\a &amp; b.mov</videofile>
<last_position timecode="01:00:10:05" track="2"/></header>
<roles><role color="#FF8000" description="héros" gender="female" id="zoe" name="Zoé"><image>QUJD</image></role>
<role color="#000000" gender="male" id="bob" name="Bob"/></roles>
<body><loop timecode="01:00:00:00" number="0"/><shot timecode="01:00:02:00"/>
<line role="zoe" track="1" voice="off"><lipsync timecode="01:00:01:00" type="in_open"/><text>Bon</text>
<lipsync timecode="01:00:01:10" type="mpb"/><lipsync timecode="01:00:01:12" type="bizarre" link="off"/><text>jour</text><br/><text> &lt;toi&gt;</text>
<lipsync timecode="01:00:02:00" type="out_close"/></line>
<line role="inconnu" track="9" type="reac"><lipsync timecode="01:00:05:00" type="in_close"/><text>ah</text></line></body></detx>"##;

    #[test]
    fn reads_original_format() {
        let d = load(SAMPLE, None).unwrap();
        assert_eq!(d.rate, Rate::default());
        assert_eq!(d.header.video, r"C:\films\a & b.mov");
        assert_eq!(d.header.timestamp, 90000);
        assert_eq!((d.header.last_frame, d.header.last_track), (90255, 2));
        assert_eq!(d.header.author1.full(), "Jeanne Dupont");
        assert_eq!(d.roles[0].name, "Bob");
        assert_eq!(d.roles[1].color, [255, 128, 0]);
        assert_eq!(d.roles[1].image.as_deref(), Some("QUJD"));
        assert_eq!(d.loops[0].number, 1, "la boucle 0 devient 1");
        let l = &d.lines[0];
        assert_eq!(l.text, "Bonjour\n <toi>");
        assert!(l.off && !l.reac);
        assert_eq!(l.signs.iter().map(|s| s.anchor).collect::<Vec<_>>(), [Some(0), Some(3), None, Some(14)]);
        assert_eq!(l.signs[2].kind, SignKind::Neutral);
        let r = &d.lines[1];
        assert!(r.reac && r.role.is_none() && r.is_open());
        assert_eq!(r.track, 3);
    }

    #[test]
    fn round_trip_is_stable() {
        let mut d = load(SAMPLE, None).unwrap();
        d.bookmarks.push(Bookmark { frame: 90010, label: "ici & là".into() });
        d.header.notes = "ligne 1\nligne 2".into();
        let again = load(&store(&d, "x"), None).unwrap();
        assert_eq!(d, again);
        assert_eq!(store(&d, "x"), store(&again, "x"));
    }

    #[test]
    fn header_has_nothing_empty_and_no_needless_extension() {
        let x = store(&load(SAMPLE, None).unwrap(), "x");
        for absent in ["fps", "drop", "first_loop", "<notes", "<production", "second-author", "=\"\" season", "title2=\"\""] {
            assert!(!x.contains(absent), "{absent}");
        }
        let d = Document { rate: Rate::new(30, true), ..Document::new() };
        assert_eq!(load(&store(&d, "x"), None).unwrap().rate, d.rate);
        let d = Document { rate: Rate::new(24, false), ..Document::new() };
        assert_eq!(load(&store(&d, "x"), None).unwrap().rate, d.rate);
    }

    #[test]
    fn first_loop_survives_without_loops() {
        let d = Document { first_loop: 12, ..Document::new() };
        assert_eq!(load(&store(&d, "x"), None).unwrap().first_loop, 12);
    }

    #[test]
    fn rejects_non_detx() {
        assert!(matches!(load("<a/>", None), Err(Error::Missing("body"))));
        assert!(load("pas du xml", None).is_err());
    }

    #[test]
    fn a_declared_rate_never_loses_signs() {
        let t = SAMPLE.replace("01:00:01:12", "01:00:01:24").replace("<videofile ", "<videofile fps=\"24\" ");
        let d = load(&t, None).unwrap();
        assert_eq!((d.rate.fps, d.lines[0].signs.len()), (25, 4));
    }

    #[test]
    fn guesses_rate_from_frames() {
        let t = SAMPLE.replace("01:00:01:12", "01:00:01:28");
        assert_eq!(load(&t, None).unwrap().rate.fps, 30);
    }

    #[test]
    fn decodes_legacy_encodings() {
        assert_eq!(decode(b"\xff\xfe\xe9\x00"), "é");
        assert_eq!(decode(b"\xe9\x85"), "é…");
        assert_eq!(decode("\u{feff}é".as_bytes()), "é");
    }
}
