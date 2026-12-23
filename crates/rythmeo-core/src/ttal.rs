//! Échange de scripts au format TTAL de Netflix (JSON).
//! Écrit d'après les fichiers et le convertisseur publiés par Netflix (github.com/Netflix/ttal-dapt-conv) :
//! la spécification elle-même n'est pas publique.

use crate::model::*;
use crate::subtitles::Cue;
use serde_json::{json, Map, Value};

/// Identifiant d'un événement sans personnage.
const NOBODY: &str = "00000000-0000-0000-0000-000000000000";

const RATES: [(&str, f64); 8] = [
    ("FPS_2397", 24000.0 / 1001.0), ("FPS_2400", 24.0), ("FPS_2500", 25.0), ("FPS_2997", 30000.0 / 1001.0),
    ("FPS_3000", 30.0), ("FPS_5000", 50.0), ("FPS_5994", 60000.0 / 1001.0), ("FPS_6000", 60.0),
];

/// Répliques d'un fichier TTAL, dans l'ordre du film ; `None` si ce n'en est pas un.
pub fn parse(text: &str) -> Option<Vec<Cue>> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let (meta, events) = (v.get("meta")?, v.get("events")?.as_object()?);
    if meta.get("timeFormat").and_then(Value::as_str).is_some_and(|f| f != "FRAMES") {
        return None;
    }
    let fps = RATES.iter().find(|r| Some(r.0) == meta.get("fps").and_then(Value::as_str))?.1;
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let mut cues: Vec<Cue> = events.values().filter_map(|e| {
        let (start, end) = (e.get("start")?.as_f64()? / fps, e.get("end")?.as_f64()? / fps);
        let role = e.get("characterId").and_then(Value::as_str).and_then(|id| v.get("characters")?.get(id)).map(|c| text(c, "name")).filter(|n| !n.is_empty());
        let vo = ["transcriptionText", "pivotText"].into_iter().map(|k| text(e, k)).find(|t| !t.is_empty()).unwrap_or_default();
        let mut note = e.get("dubAnnotations").map(|a| text(a, "text")).unwrap_or_default();
        if text(e, "type") == "fn" {
            note = format!("Texte à l'écran. {note}").trim().to_string();
        }
        Some(Cue { start, end, text: text(e, "txt"), role, vo, note, off: text(e, "onScreen") == "OFF" })
    }).filter(|c| c.end > c.start && !(c.text.is_empty() && c.vo.is_empty())).collect();
    cues.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.end.total_cmp(&b.end)));
    Some(cues)
}

/// Écrit le document. `lang` et `original` : codes des langues, comme « fr » et « en ».
/// Renvoie aussi le nombre de phrases laissées de côté, sans fin ou sans texte.
pub fn store(doc: &Document, lang: &str, original: &str) -> (String, usize) {
    // La cadence du document si le format la connaît, sinon 25 : le temps réel ne change pas.
    let real = doc.rate.real_fps();
    let (name, fps) = RATES.into_iter().find(|r| (r.1 - real).abs() < 0.001).unwrap_or(RATES[2]);
    let frame = |f: i64| (doc.rate.seconds(f - doc.header.timestamp) * fps).round().max(0.0) as i64;
    let who = |id: &str| uuid(&format!("role {id}"));
    let characters: Map<String, Value> = doc.roles.iter().map(|r| {
        let [a, b, c] = r.color;
        let light = 0.3 * a as f32 + 0.59 * b as f32 + 0.11 * c as f32 > 140.0;
        (who(&r.id), json!({ "name": r.name, "talent": "", "color": { "surface": format!("#{a:02X}{b:02X}{c:02X}"), "ink": if light { "#000000" } else { "#FFFFFF" } } }))
    }).collect();
    let mut left = 0;
    let mut events = Map::new();
    for (i, l) in doc.lines.iter().enumerate() {
        let text = l.clean_text();
        if l.is_open() || text.trim().is_empty() {
            left += 1;
            continue;
        }
        let (start, end) = (frame(l.start()), frame(l.last_frame()));
        events.insert(uuid(&format!("phrase {i} {start} {text}")), json!({
            "start": start, "end": end.max(start + 1),
            "characterId": doc.role_of(l).map_or(NOBODY.into(), |r| who(&r.id)),
            "txt": text, "styles": [], "segments": [],
            "transcriptionText": l.vo, "transcriptionStyles": [],
            "onScreen": if l.off { "OFF" } else { "ON" }, "type": "",
            "dubAnnotations": { "types": [], "text": l.note },
        }));
    }
    let title = if doc.header.title2.is_empty() { &doc.header.title } else { &doc.header.title2 };
    let v = json!({
        "meta": { "fps": name, "timeFormat": "FRAMES", "lang": lang, "originalLanguage": original, "type": "DUB_SCRIPT", "title": title },
        "characters": characters,
        "events": events,
        "loops": doc.loops.iter().map(|l| json!({ "id": l.number, "type": "In", "start": frame(l.frame) })).collect::<Vec<_>>(),
        "shotChanges": doc.shots.iter().map(|s| json!({ "start": frame(*s) })).collect::<Vec<_>>(),
    });
    (serde_json::to_string_pretty(&v).unwrap_or_default(), left)
}

/// Identifiant stable : le même contenu donne le même, d'un export à l'autre.
fn uuid(s: &str) -> String {
    let h = s.bytes().fold(0x6c62272e07bb014262b821756295c58du128, |h, b| (h ^ b as u128).wrapping_mul(0x0000000001000000000000000000013b));
    // Version 8 : contenu propre à l'application.
    let h = h & !(0xf << 76) & !(0x3 << 62) | (8 << 76) | (2 << 62);
    let x = format!("{h:032x}");
    format!("{}-{}-{}-{}-{}", &x[..8], &x[8..12], &x[12..16], &x[16..20], &x[20..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subtitles;

    #[test]
    fn reads_what_netflix_publishes() {
        // Même forme que les fichiers de Netflix, en désordre ; textes inventés.
        let t = r##"{"meta":{"fps":"FPS_5994","timeFormat":"FRAMES","lang":"fr","type":"DUB_SCRIPT"},
            "characters":{"a":{"name":"ANNA","color":{"surface":"#506CE8","ink":"#FFFFFF"}}},
            "events":{"2":{"start":600,"end":660,"txt":"Oui.","characterId":"a","onScreen":"OFF","pivotText":"Yes.","dubAnnotations":{"types":["Annotation.Context"],"text":"Tout bas"},"aux":{}},
                      "1":{"start":60,"end":120,"txt":"PARIS","characterId":"00000000-0000-0000-0000-000000000000","type":"fn"},
                      "3":{"start":700,"end":700,"txt":"vide","characterId":"a"}}}"##;
        let c = subtitles::parse(t);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].text.as_str(), c[0].role.as_deref(), c[0].note.as_str()), ("PARIS", None, "Texte à l'écran."));
        assert_eq!((c[1].role.as_deref(), c[1].vo.as_str(), c[1].note.as_str(), c[1].off), (Some("ANNA"), "Yes.", "Tout bas", true));
        assert!((c[1].start - 10.01).abs() < 1e-6, "59,94 images par seconde réelles");
        assert!(parse(&t.replace("FRAMES", "AUTRE")).is_none() && parse("{}").is_none() && parse("bonjour").is_none());
    }

    #[test]
    fn a_document_comes_back() {
        let mut d = Document::new();
        d.header.timestamp = 90000;
        let role = d.add_role("Zoé").unwrap();
        for (a, b) in [(90025, 90050), (90100, 90150)] {
            let i = d.add_sign(0, a, SignKind::InOpen).unwrap();
            d.add_sign(0, b, SignKind::OutOpen).unwrap();
            d.lines[i].text = "Bonjour \"toi\"".into();
        }
        (d.lines[0].role, d.lines[0].vo, d.lines[0].note, d.lines[1].off) = (Some(role), "Hello".into(), "Doux".into(), true);
        d.add_sign(1, 90200, SignKind::InOpen).unwrap();
        let (t, left) = store(&d, "fr", "en");
        assert_eq!(left, 1, "la phrase sans fin reste de côté");
        assert_eq!(t, store(&d, "fr", "en").0, "mêmes identifiants d'un export à l'autre");
        let mut back = Document::new();
        back.header.timestamp = 90000;
        let r = back.import_subtitles(&parse(&t).unwrap(), subtitles::Options { offset: 0, roles: true, strip_sdh: false });
        assert_eq!((r.added, r.roles), (2, 1));
        for (a, b) in back.lines.iter().zip(&d.lines) {
            assert_eq!((a.start(), a.last_frame(), &a.text, &a.vo, &a.note, a.off), (b.start(), b.last_frame(), &b.text, &b.vo, &b.note, b.off));
        }
    }
}
