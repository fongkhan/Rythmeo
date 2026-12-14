//! Les marques « ddd: » traversent Rythmeo ; un document sans elles s'écrit comme en 0.6.0.

use rythmeo_core::edit::History;
use rythmeo_core::{detx, valid_tmp, Document, Rate, SignKind, DDD_NS};

const MARKED: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<detx copyright="x" xmlns:ddd="urn:essai" ddd:export="x_1&amp;2" ddd:futur="oui"><header><videofile timestamp="01:00:00:00"/></header>
<roles/><body>
<line track="0" ddd:id="b" ddd:tmp="l1"><lipsync timecode="01:00:05:00" type="in_open"/><text>deux</text><lipsync timecode="01:00:06:00" type="out_open"/></line>
<line track="0" ddd:id="a" ddd:neuf="&lt;1&gt;"><lipsync timecode="01:00:01:00" type="in_open"/><text>un</text><lipsync timecode="01:00:02:00" type="out_open"/></line>
<line track="0"><lipsync timecode="01:00:08:00" type="in_open"/><text>trois</text><lipsync timecode="01:00:09:00" type="out_open"/></line>
</body></detx>"##;

fn marked() -> Document {
    detx::load(MARKED, None).unwrap()
}
fn ids(d: &Document) -> Vec<Option<&str>> {
    d.lines.iter().map(|l| l.ddd.as_ref().and_then(|e| e.id.as_deref())).collect()
}

#[test]
fn plain_documents_are_written_as_in_0_6_0() {
    let d = detx::load(include_str!("fichiers/source.detx"), None).unwrap();
    let golden = include_str!("fichiers/rythmeo-0.6.0.detx").replace("\r\n", "\n");
    assert_eq!(detx::store(&d, "rythmeo-0.6.0").as_bytes(), golden.as_bytes());
    // Un document sans lien n'écrit aucune marque, même si une phrase en porte une.
    let mut e = d.clone();
    e.lines[0].ddd = marked().lines[0].ddd.clone();
    assert_eq!(detx::store(&e, "rythmeo-0.6.0"), golden);
}

#[test]
fn marks_are_kept() {
    let d = marked();
    let x = d.ddd.as_ref().unwrap();
    assert_eq!((x.ns.as_str(), x.export.as_deref()), ("urn:essai", Some("x_1&2")));
    assert_eq!(x.other, [("futur".to_string(), "oui".to_string())]);
    assert_eq!(ids(&d), [Some("a"), Some("b"), None]);
    let t = detx::store(&d, "v");
    assert!(t.contains("<detx copyright=\"Rythmeo\" xmlns:ddd=\"urn:essai\" ddd:export=\"x_1&amp;2\" ddd:futur=\"oui\">"), "{t}");
    assert!(t.contains("<line track=\"0\" ddd:id=\"a\" ddd:neuf=\"&lt;1&gt;\">") && t.contains(" ddd:id=\"b\" ddd:tmp=\"l1\">"), "{t}");
    let again = detx::load(&t, None).unwrap();
    assert_eq!(again, d);
    assert_eq!(detx::store(&again, "v"), t);
}

#[test]
fn another_prefix_or_place_is_not_mistaken() {
    // L'espace de noms déclaré sur les phrases seulement.
    let t = MARKED.replace(" xmlns:ddd=\"urn:essai\" ddd:export=\"x_1&amp;2\" ddd:futur=\"oui\"", "")
        .replace("<line track=\"0\" ddd", "<line xmlns:ddd=\"urn:essai\" track=\"0\" ddd");
    let d = detx::load(&t, None).unwrap();
    assert_eq!(ids(&d), [Some("a"), Some("b"), None]);
    assert_eq!(detx::load(&detx::store(&d, "v"), None).unwrap(), d);
    // Un attribut `id` ordinaire n'est pas une marque.
    let t = MARKED.replace("ddd:id", "id");
    assert_eq!(ids(&detx::load(&t, None).unwrap()), [None, None, None]);
}

#[test]
fn ids_survive_edits() {
    let mut d = marked();
    d.shift_all(50).unwrap();
    d.move_sign(0, 1, d.lines[0].last_frame() + 5).unwrap();
    d.insert_text(0, 0, "ah ");
    d.sort();
    d.set_rate(Rate::new(24, false));
    d.set_rate(Rate::default());
    assert_eq!(ids(&d), [Some("a"), Some("b"), None]);
    let mut h = History::default();
    h.push(d.clone());
    d.lines.remove(0);
    for _ in 0..2 {
        assert!(h.undo(&mut d));
        assert_eq!(ids(&d), [Some("a"), Some("b"), None]);
        assert!(d.ddd.is_some() && h.redo(&mut d));
    }
    let i = d.add_sign(1, 95000, SignKind::InOpen).unwrap();
    assert!(d.lines[i].ddd.is_none(), "une phrase créée n'a pas de marque");
}

#[test]
fn a_cut_line_moves_with_its_id() {
    let mut d = marked();
    let before = d.clone();
    let l = d.lines.remove(0);
    let i = d.paste_line(&l, 2, 100_000).unwrap();
    assert_eq!(d.lines[i].ddd, l.ddd);
    // Collée une seconde fois : c'est une autre phrase.
    let i = d.paste_line(&l, 2, 101_000).unwrap();
    assert_eq!(d.lines[i].ddd, None);
    assert_eq!(ids(&d).iter().filter(|i| **i == Some("a")).count(), 1);
    // Coupée, annulée, collée : l'originale garde la marque.
    let mut d = before;
    let i = d.paste_line(&l, 2, 100_000).unwrap();
    assert_eq!(d.lines[i].ddd, None);
    // Collée dans un autre document : elle ne garde l'id que si les deux viennent du même envoi.
    let mut l = l;
    l.ddd.as_mut().unwrap().tmp = Some("t9".into());
    let export = marked().export_id().map(str::to_string);
    for (mut to, from, kept) in [
        (Document::new(), None, false), (Document::new(), export.clone(), false), (marked(), Some("x_autre".into()), false), (marked(), None, false),
        (Document { lines: vec![], ..marked() }, export.clone(), true), (marked(), export.clone(), false),
    ] {
        let i = to.paste_foreign(&l, from.as_deref(), 2, 100_000).unwrap();
        assert_eq!(to.lines[i].ddd.as_ref().map(|d| (d.id.as_deref(), d.tmp.clone())), kept.then_some((Some("a"), None)));
    }
}

#[test]
fn imports_never_bring_ids() {
    let mut d = marked();
    assert_eq!(d.import_detection(marked()), (3, 0));
    assert_eq!(d.lines.iter().filter(|l| l.ddd.is_some()).count(), 2);
    // Même dans un document marqué mais vide.
    let mut d = Document { lines: vec![], ..marked() };
    d.import_detection(marked());
    assert!(d.lines.len() == 3 && d.lines.iter().all(|l| l.ddd.is_none()));
}

#[test]
fn temporary_marks_follow_the_pattern() {
    let long = "x".repeat(33);
    for ok in ["a", "A-z_09", &long[1..]] {
        assert!(valid_tmp(ok), "{ok}");
    }
    for bad in ["", "é", "a b", "a.b", "a:b", &long] {
        assert!(!valid_tmp(bad), "{bad}");
    }
    let mut d = marked();
    d.lines[0].ddd.as_mut().unwrap().tmp = Some("pas valide".into());
    let mut twin = d.lines[1].clone();
    twin.shift(5000);
    d.lines.push(twin);
    d.mark_lines();
    let tmps: Vec<_> = d.lines.iter().map(|l| l.ddd.clone().unwrap().tmp.unwrap()).collect();
    assert_eq!(tmps, ["t1", "l1", "t2", "t3"], "la marque valide reste ; les autres sont refaites");
    assert_eq!(ids(&d)[..2], [Some("a"), Some("b")]);
}

const SENT: &str = include_str!("contrat/exemple-envoi.detx");
const GRAFTED: &str = include_str!("contrat/exemple-greffe.detx");
const VERSION: &str = "rythmeo-0.6.0";

fn answer() -> (String, std::collections::HashMap<String, String>) {
    let v: serde_json::Value = serde_json::from_str(include_str!("contrat/exemple-reponse.json")).unwrap();
    (v["export"].as_str().unwrap().into(), serde_json::from_value(v["lignes"].clone()).unwrap())
}

#[test]
fn the_contract_examples_are_kept_to_the_byte() {
    for t in [SENT, GRAFTED] {
        let d = detx::load(t, None).unwrap();
        assert!(d.marks_are_ours() && d.is_marked() && d.lines.len() == 4);
        assert_eq!(detx::store(&d, VERSION), t);
    }
    let (export, ids) = answer();
    let mut d = detx::load(SENT, None).unwrap();
    d.graft(&export, &ids);
    assert_eq!(detx::store(&d, VERSION), GRAFTED);
    // Ce que Rythmeo enverrait d'un document jamais marqué, ou déjà envoyé ailleurs.
    for mut d in [d, detx::load(&SENT.replace(" xmlns:ddd=\"urn:ddd:detx:1\"", "").replace(" ddd:tmp", " tmp"), None).unwrap()] {
        d.header.video = "C:\\Users\\quelqu'un\\film.mkv".into();
        d.header.audio = "C:\\vi.wav".into();
        d.mark_lines();
        assert_eq!(detx::store(&d.to_send(), VERSION), SENT);
        assert!(!d.header.video.is_empty());
    }
}

#[test]
fn another_namespace_is_kept_but_not_sent() {
    let d = marked();
    assert!(!d.marks_are_ours());
    let again = detx::load(&detx::store(&d, "v"), None).unwrap();
    assert!(again == d && again.ddd.unwrap().ns == "urn:essai");
    // L'adresse du contrat compte, pas le préfixe.
    let t = SENT.replace("ddd:", "x:").replace("urn:x:", "urn:ddd:").replace("xmlns:ddd", "xmlns:x");
    assert!(t.contains("xmlns:x=\"urn:ddd:detx:1\"") && t.contains("x:tmp"));
    assert_eq!(detx::store(&detx::load(&t, None).unwrap(), VERSION), SENT);
    // Sans marque, rien n'est déclaré.
    let mut d = detx::load(SENT, None).unwrap();
    d.lines.iter_mut().for_each(|l| l.ddd = None);
    assert!(!detx::store(&d, VERSION).contains("ddd"));
    assert_eq!(d.ddd.unwrap().ns, DDD_NS);
}

#[test]
fn undone_states_receive_the_ids() {
    let mut d = detx::load(SENT, None).unwrap();
    d.lines.iter_mut().for_each(|l| l.ddd = None);
    d.ddd = None;
    let first = d.clone();
    let mut h = History::default();
    let step = |d: &mut Document, h: &mut History, f: &dyn Fn(&mut Document)| {
        let before = d.clone();
        f(d);
        assert_ne!(before, *d);
        h.push(before);
    };
    // Un texte changé, un début déplacé, une phrase supprimée, une ajoutée, tout décalé.
    step(&mut d, &mut h, &|d| { d.insert_text(0, 0, "Ah, "); });
    step(&mut d, &mut h, &|d| { d.move_sign(1, 0, d.lines[1].start() - 10).unwrap(); });
    step(&mut d, &mut h, &|d| { d.lines.remove(2); });
    step(&mut d, &mut h, &|d| { let f = d.lines[0].start(); d.add_sign(3, f, SignKind::InOpen).unwrap(); });
    step(&mut d, &mut h, &|d| { d.shift_all(250).unwrap(); });
    step(&mut d, &mut h, &|d| { d.lines[0].text = "tout autre".into(); d.lines[0].signs.truncate(1); });
    h.undo(&mut d);
    let now = d.clone();
    h.mark(&mut d);
    let ids: std::collections::HashMap<String, String> = d.lines.iter().map(|l| {
        let t = l.ddd.clone().unwrap().tmp.unwrap();
        (t.clone(), format!("d_{t}"))
    }).collect();
    assert_eq!(ids.len(), 4);
    h.graft(&mut d, "x_neuf", &ids);
    let name = |d: &Document| -> Vec<Option<String>> { d.lines.iter().map(|l| l.ddd.as_ref().and_then(|x| x.id.clone())).collect() };
    let after = name(&d);
    assert!(after.iter().all(Option::is_some));
    let all = |d: &Document| assert!(d.export_id() == Some("x_neuf") && d.lines.iter().all(|l| l.ddd.as_ref().is_none_or(|x| x.tmp.is_none())));
    assert!(h.redo(&mut d));
    all(&d);
    assert!(name(&d).iter().zip(&after).all(|(a, b)| a == b), "{:?}", name(&d));
    while h.undo(&mut d) {
        all(&d);
    }
    // La phrase supprimée avant l'envoi n'a pas d'id ; toutes les autres ont retrouvé le leur.
    let got = name(&d);
    assert_eq!(got.iter().filter(|x| x.is_some()).count(), 3, "{got:?}");
    assert!(got[2].is_none() && d.lines[0].text == first.lines[0].text);
    while h.redo(&mut d) {}
    // Un envoi manqué ne laisse rien.
    let mut e = now.clone();
    let mut h = History::default();
    h.push(first.clone());
    h.mark(&mut e);
    h.unmark(&mut e);
    assert_eq!(e, now);
    h.undo(&mut e);
    assert_eq!(e, first);
}

#[test]
fn marks_of_the_file_come_back_after_a_missed_send() {
    // Des marques valides, en double et invalides, et des attributs inconnus.
    let text = SENT.replace("<detx ", "<detx ddd:neuf=\"1\" ").replace("ddd:tmp=\"t2\"", "ddd:tmp=\"t1\" ddd:vu=\"oui\"").replace("ddd:tmp=\"t3\"", "ddd:tmp=\"pas valide\"").replace(" ddd:tmp=\"t4\"", "");
    let mut d = detx::load(&text, None).unwrap();
    let file = detx::store(&d, VERSION);
    let before = d.clone();
    let mut h = History::default();
    let mut older = d.clone();
    older.lines.remove(1);
    h.push(older.clone());
    h.mark(&mut d);
    let tmps: std::collections::HashSet<_> = d.lines.iter().map(|l| l.ddd.clone().unwrap().tmp.unwrap()).collect();
    assert!(tmps.len() == 4 && tmps.iter().all(|t| valid_tmp(t)));
    // Deux préparations de suite, puis rien ne part.
    h.mark(&mut d);
    h.unmark(&mut d);
    assert!(d == before && detx::store(&d, VERSION) == file);
    h.undo(&mut d);
    assert_eq!(detx::store(&d, VERSION), detx::store(&older, VERSION));
    // Partie : les attributs inconnus restent.
    let mut d = before;
    let mut h = History::default();
    h.mark(&mut d);
    let ids = d.lines.iter().map(|l| l.ddd.clone().unwrap().tmp.unwrap()).map(|t| (t.clone(), format!("d_{t}"))).collect();
    h.graft(&mut d, "x_neuf", &ids);
    let t = detx::store(&d, VERSION);
    assert!(t.contains("ddd:neuf=\"1\"") && t.contains("ddd:vu=\"oui\"") && t.matches("ddd:id=").count() == 4 && !t.contains("ddd:tmp"), "{t}");
}
