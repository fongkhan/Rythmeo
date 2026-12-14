//! Le jeu de cas du contrat (révision 7), copié à l'octet : chaque réponse de la 1.48.0, servie par le faux serveur,
//! doit être lue par Rythmeo comme le contrat le dit.

use crate::fake::{Answer, Server};
use crate::http::{Body, Client, Request};
use crate::link::Link;
use crate::session::Tokens;
use crate::{api, test_dir, upload, works, Error, Progress, Result, Secret};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Duration;

/// L'empreinte que cite le contrat.
const SHA: &str = "dc8adb6f0f9a785ca9c8aec8e1968d30d94ef1981e4b07fb4b1abd99363cc66c";
const VIDEO: u64 = 812;

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rythmeo-core/tests/contrat")
}

fn hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect()
}

fn cases() -> Value {
    serde_json::from_slice(&std::fs::read(folder().join("contrat_rythmeo.json")).unwrap()).unwrap()
}

/// Les cas des sections que Rythmeo vérifie.
fn ours(all: &Value) -> Vec<Value> {
    all["cotes"]["rythmeo"].as_array().unwrap().iter().flat_map(|s| all[s.as_str().unwrap()].as_array().unwrap().clone()).collect()
}

/// Une valeur qui suit le motif.
fn sample(motif: &str, n: usize) -> Value {
    let id = |p: &str| json!(format!("{p}_{:A>22}", n));
    match motif {
        "envoi" => id("e"),
        "travail" => id("t"),
        "export" => id("x"),
        "ligne" => id("d"),
        "refresh_token" => json!(format!("ddda_{:a>43}", n)),
        "user_code" => json!("BCDF-GHJK"),
        "date" => json!("2026-12-05T18:00:00Z"),
        "sha256" => json!("0".repeat(64)),
        m => panic!("motif inconnu : {m}"),
    }
}

/// Une valeur plausible pour une clé que le cas exige sans la fixer.
fn filler(key: &str, origin: &str) -> Value {
    match key {
        "id" => json!(VIDEO),
        "status" => json!("uploaded"),
        "progress" => json!(50),
        "medias_en_cours" | "enforcement" => json!(key == "enforcement"),
        "envoi" => sample("envoi", 1),
        "nature" => json!("video"),
        "taille" => json!(20_971_520),
        "sha256" => sample("sha256", 0),
        "taille_morceau" => json!(8_388_608),
        "recus" => json!([]),
        "etat" => json!("ouvert"),
        "expire_le" => sample("date", 0),
        "device_code" => json!("dc"),
        "user_code" => sample("user_code", 0),
        "verification_uri" => json!(format!("{origin}/appareil")),
        "expires_in" => json!(300),
        "interval" => json!(5),
        "access_token" => json!("jwt"),
        "refresh_token" => sample("refresh_token", 1),
        "compte" => json!({"id": 7, "username": "alba"}),
        "plan" => json!({"name": "Studio", "features": ["studio", "rythmeo"], "limits": {"travaux_minutes_par_mois": 600, "video_minutes": null}}),
        "usage" => json!({}),
        "minutes_restantes" => json!(250),
        "minutes_plafond" => json!(300),
        "decalage_attaque_s" => json!(0.12),
        "score" => json!(85.0),
        "duree_parole_s" => json!(2.31),
        "name" => json!("Le Phare"),
        "role" => json!("owner"),
        "videos" => json!([]),
        "filename" => json!("video.mkv"),
        "title" | "tc_depart" | "detection_source" | "medias_erreur" => Value::Null,
        "kind" => json!("dubbing"),
        "duration" => json!(60.0),
        "fps" => json!(25.0),
        "repliques" => json!(0),
        "detail" => json!("Une phrase."),
        "code" | "error" => json!(""),
        "deja" => json!(VIDEO),
        "n" => json!(0),
        "types" => json!([]),
        "travail" => sample("travail", 1),
        "type" => json!("separation"),
        "cree_le" => sample("date", 0),
        "progression" => json!(0.0),
        "position" => json!(1),
        "estimation_s" => json!(60),
        "resultats" => json!([]),
        "moteur" => Value::Null,
        "duree_s" => json!(3.0),
        k => panic!("clé sans valeur d'essai : {k}"),
    }
}

/// Remplace `{origine}`, `{video}` et les autres par les valeurs de l'essai.
fn fill(v: &Value, origin: &str) -> Value {
    match v {
        Value::String(s) if s == "{video}" || s.starts_with("{video de") => json!(VIDEO),
        Value::String(s) if s == "{projet}" => json!(5),
        Value::String(s) if s == "{travail}" || s.starts_with("{travail de") => sample("travail", 1),
        Value::String(s) => json!(s.replace("{origine}", origin).replace("{envoi}", sample("envoi", 1).as_str().unwrap())
            .replace("{device_code}", "dc").replace("{refresh_token}", sample("refresh_token", 1).as_str().unwrap())),
        Value::Array(a) => Value::Array(a.iter().map(|x| fill(x, origin)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), fill(x, origin))).collect()),
        x => x.clone(),
    }
}

/// Pose une valeur sous une clé pointée (`usage.x`).
fn put(o: &mut Value, key: &str, v: Value) {
    let mut at = o;
    let mut parts = key.split('.').peekable();
    while let Some(k) = parts.next() {
        if parts.peek().is_none() {
            at[k] = v;
            return;
        }
        if !at[k].is_object() {
            at[k] = json!({});
        }
        at = &mut at[k];
    }
}

/// Le corps de la réponse qu'attend le cas.
fn body(c: &Value, origin: &str) -> Value {
    let a = &c["attendu"];
    let reply: Value = serde_json::from_slice(&std::fs::read(folder().join("exemple-reponse.json")).unwrap()).unwrap();
    match &a["egal"] {
        Value::String(s) if s.contains("sans export ni lignes") => {
            let mut r = reply.clone();
            let o = r.as_object_mut().unwrap();
            o.remove("export");
            o.remove("lignes");
            o.insert("apercu".into(), json!(true));
            return r;
        }
        // « le corps de J39 », « la paire de J16 », « la réponse de J2 » : la même réponse qu'un autre cas.
        Value::String(s) if s.starts_with("l") && s.contains(" de J") => {
            let id = s.split(" de ").nth(1).unwrap().split([' ', ',']).next().unwrap();
            let other = ours(&cases()).into_iter().find(|x| x["id"] == id).unwrap();
            return body(&other, origin);
        }
        Value::String(s) if s.starts_with("exemple-reponse.json") => return reply.clone(),
        Value::String(s) => panic!("égalité inconnue : {s}"),
        Value::Array(x) => return Value::Array(x.clone()),
        _ => {}
    }
    // Un travail est d'abord en file ; un envoi, ouvert.
    let works = c["requete"]["chemin"].as_str().unwrap_or("").starts_with("/api/v1/travaux");
    let element = |keys: &Value| -> Value {
        let mut o = json!({});
        for k in keys.as_array().into_iter().flatten() {
            let k = k.as_str().unwrap();
            o[k] = if k == "etat" && works { json!("en_file") } else { filler(k, origin) };
        }
        o
    };
    if a["liste"] == true {
        let mut e = element(&a["cles_element"]);
        if a["cles_video"].is_array() {
            e["videos"] = json!([element(&a["cles_video"])]);
        }
        return json!([e]);
    }
    // Une réussite a toute la forme de sa route, même quand le cas n'en vérifie qu'une partie.
    let path = c["requete"]["chemin"].as_str().unwrap_or("");
    let whole: &[&str] = match path.trim_start_matches("/api/v1") {
        _ if !a["code"].is_null() => &[],
        "/envois" | "/envois/{envoi}" => &["envoi", "nature", "taille", "sha256", "taille_morceau", "recus", "etat", "expire_le"],
        "/videos/{video}/status" => &["id", "status", "progress", "medias_en_cours", "medias_erreur"],
        "/users/me/subscription" => &["plan", "status", "enforcement", "usage"],
        "/appareils/jeton" | "/appareils/renouveler" => &["access_token", "refresh_token", "expires_in", "compte"],
        "/analyses-de-prise" => &["decalage_attaque_s", "score", "duree_parole_s"],
        "/travaux/{travail}" => &["travail", "type", "cree_le", "etat", "progression", "position", "estimation_s", "resultats", "moteur"],
        "/travaux" if c["requete"]["methode"] == "POST" => &["travail", "etat", "position", "estimation_s"],
        "/projects" => &["id", "name", "role", "videos"],
        _ => &[],
    };
    let mut o = element(&json!(whole));
    // Un envoi de détection a la forme de l'exemple.
    if path.ends_with("apercu=false") && a["code"].is_null() {
        o = reply.clone();
    }
    for (k, v) in a["differences_avec_l_exemple"].as_object().into_iter().flatten() {
        put(&mut o, k, v.clone());
    }
    if let Value::Object(more) = element(&a["cles"]) {
        o.as_object_mut().unwrap().extend(more);
    }
    if let Some(code) = a["code"].as_str() {
        (o["code"], o["detail"]) = (json!(code), json!("Une phrase."));
    }
    if let Some(names) = a["types"].as_array() {
        o["types"] = names.iter().map(|n| {
            let mut t = a[n.as_str().unwrap()].clone();
            t["type"] = n.clone();
            if let Some(pair) = t.as_object_mut().unwrap().remove("disponible_et_moteur") {
                (t["disponible"], t["moteur"]) = (pair[0][0].clone(), pair[0][1].clone());
            }
            t
        }).collect();
    }
    for k in a["cles_usage"].as_array().into_iter().flatten() {
        put(&mut o, &format!("usage.{}", k.as_str().unwrap()), json!(0));
    }
    if a["features_contient"].is_string() {
        o["plan"] = filler("plan", origin);
        o["plan"]["features"] = json!(["studio", a["features_contient"]]);
    }
    if let Some(codes) = a["medias_erreur_code"].as_array() {
        o["medias_erreur"] = json!({"code": codes[0], "detail": "La séparation de la voix et du fond a échoué."});
    }
    if a["cles_erreur"].is_array() {
        o["erreur"] = json!({"code": "", "detail": "Ce format n'est pas reçu."});
    }
    // Les résultats d'un travail fini, avec leur type de média.
    for (name, kind) in a["types_resultat"].as_object().into_iter().flatten() {
        o["resultats"].as_array_mut().unwrap().push(json!({"nom": name, "type": kind, "taille": 9000, "sha256": sample("sha256", 0)}));
    }
    for (k, m) in a["motif"].as_object().into_iter().flatten() {
        put(&mut o, k, sample(m.as_str().unwrap(), 1));
    }
    for (k, v) in a["egal"].as_object().into_iter().flatten() {
        put(&mut o, k, fill(v, origin));
    }
    o
}

/// La réponse de la 1.48.0 pour ce cas.
fn answer(c: &Value, origin: &str) -> Answer {
    let a = &c["attendu"];
    let status = a["statut"].as_u64().unwrap() as u16;
    let mut r = if status == 204 { Answer::raw(204, b"") } else { Answer::bare(status, body(c, origin).to_string().as_bytes()) };
    r = r.with("X-DDD-Contrat-Rythmeo", "1");
    if let Some(code) = a["code"].as_str() {
        r = r.with("X-Code-Erreur", code);
    }
    for (k, v) in a["entetes"].as_object().into_iter().flatten() {
        r = r.with(k, v.as_str().unwrap());
    }
    r
}

struct Fixed;
impl Tokens for Fixed {
    fn access(&self) -> Result<Secret> {
        Ok(Secret::new("jwt"))
    }
    fn rejected(&self, _: &Secret) -> Result<Secret> {
        Err(Error::Disconnected)
    }
}

/// La requête du cas, telle que Rythmeo l'envoie.
fn request(c: &Value, origin: &str) -> Request<'static> {
    let q = &c["requete"];
    let method: &'static str = match q["methode"].as_str().unwrap_or("GET") {
        "POST" => "POST",
        "PUT" => "PUT",
        "DELETE" => "DELETE",
        _ => "GET",
    };
    let path = fill(&json!(q["chemin"].as_str().unwrap_or("/api/v1/videos/1").trim_start_matches("/api/v1")), origin);
    let mut r = Request::new(method, path.as_str().unwrap().to_string());
    if let Some(k) = q["entetes"]["Idempotency-Key"].as_str() {
        r.headers.push(("Idempotency-Key".into(), k.into()));
    }
    if q["json"].is_object() {
        r.body = Body::Json(fill(&q["json"], origin));
    }
    if let Some(f) = q["fichier"].as_str() {
        let data = std::fs::read(folder().join(f)).unwrap();
        r.body = Body::Form { field: "file", name: "detection.detx", kind: "application/xml", data, texts: vec![] };
    }
    r
}

/// Ce que Rythmeo a lu, avec ses lecteurs, pour les routes qu'il appelle.
fn read(c: &Value, link: &Link, p: &Progress) -> Option<String> {
    let q = &c["requete"];
    let (m, path) = (q["methode"].as_str()?, q["chemin"].as_str()?.trim_start_matches("/api/v1"));
    let a = &c["attendu"];
    if a["statut"].as_u64()? >= 300 {
        return None;
    }
    Some(match (m, path) {
        ("GET", "/videos/{video}/status") => {
            let v = api::video_state(link, p, VIDEO).unwrap();
            assert_eq!(v.busy, a["egal"]["medias_en_cours"] == true);
            assert_eq!(v.failure.is_some(), a["medias_erreur_code"].is_array(), "{c}");
            format!("{v:?}")
        }
        ("GET", "/users/me/subscription") => format!("{:?}", api::plan(link, p).unwrap()),
        ("GET", "/projects") => format!("{:?}", api::projects(link, p).unwrap()),
        ("GET", "/travaux/types") => {
            let o = works::offers(link, p).unwrap();
            assert_eq!(o.kinds.len(), 3);
            for k in &o.kinds {
                let t = &a[k.kind.code()];
                assert_eq!(k.available, t["disponible"] == true, "{} : {o:?}", c["id"]);
                assert_eq!(k.fallback, t["moteur"] == "repli");
            }
            format!("{o:?}")
        }
        ("GET", "/travaux") => {
            let list = works::list(link, p).unwrap();
            assert_eq!(list.len(), body(c, "").as_array().unwrap().len(), "{}", c["id"]);
            format!("{list:?}")
        }
        ("GET", "/travaux/{travail}") => {
            let list = works::get(link, p, sample("travail", 1).as_str().unwrap()).unwrap();
            format!("{list:?}")
        }
        ("GET", "/envois") => format!("{:?}", upload::list(link, p).unwrap()),
        ("GET", "/envois/{envoi}") => format!("{:?}", upload::consumer(link, p, sample("envoi", 1).as_str().unwrap()).unwrap()),
        ("POST", "/videos/{video}/import-detx?apercu=true") => {
            let detx = std::fs::read_to_string(folder().join(q["fichier"].as_str()?)).unwrap();
            format!("{:?}", api::preview_detection(link, p, VIDEO, &detx).unwrap())
        }
        ("POST", "/videos/{video}/import-detx?apercu=false") => format!("{:?}", api::sent(&body(c, "")).unwrap()),
        ("POST", "/analyses-de-prise") => format!("{:?}", api::analyse(link, p, b"RIFF....WAVE", 2.4, "").unwrap()),
        _ => return None,
    })
}

#[test]
fn the_cases_are_those_of_the_contract() {
    assert_eq!(hex(&std::fs::read(folder().join("contrat_rythmeo.json")).unwrap()), SHA, "copié à l'octet");
    let all = cases();
    assert_eq!(all["contrat"], "contrat 1, révision 7");
    for (name, sha) in all["exemples"].as_object().unwrap() {
        assert_eq!(&json!(hex(&std::fs::read(folder().join(name)).unwrap())), sha, "{name}");
    }
}

#[test]
fn every_answer_of_the_contract_is_read_as_it_says() {
    let all = cases();
    let list = ours(&all);
    let d = test_dir("cas");
    let p = Progress::default();
    let mut read_by_type = 0;
    let mut refusals = 0;
    for c in list.iter().filter(|c| c["attendu"]["statut"].is_u64()) {
        let id = c["id"].as_str().unwrap().to_string();
        let held = std::sync::Arc::new(std::sync::Mutex::new(None::<Answer>));
        let h = held.clone();
        let s = Server::start(move |_, _| h.lock().unwrap().clone().unwrap());
        let origin = s.origin().as_str().to_string();
        *held.lock().unwrap() = Some(answer(c, &origin));
        let client = Client::new(s.origin(), &d, "0.7.0", None).unwrap();
        let link = Link { pause: Duration::from_millis(1), ..Link::new(&client, &Fixed) };
        let a = &c["attendu"];
        let status = a["statut"].as_u64().unwrap() as u16;
        // Le transport : une réussite est une réussite, un refus garde son code et se dit en une phrase.
        let r = client.send(&request(c, &origin));
        match (status, &r) {
            (200..=299, Ok(x)) => {
                assert_eq!(x.status, status, "{id}");
                if let Some(code) = a["code"].as_str() {
                    panic!("{id} : un succès avec le code {code}");
                }
            }
            (400.., Err(e)) => {
                assert_eq!((e.status(), e.code()), (status, a["code"].as_str().unwrap_or("")), "{id}");
                let text = e.advice();
                assert!(text.starts_with("Une phrase.") && !text.contains('\n'), "{id} : {text}");
                if status == 426 {
                    assert!(text.contains("Mettez Rythmeo à jour"), "{id} : {text}");
                }
                refusals += 1;
            }
            _ => panic!("{id} : {r:?}"),
        }
        if let Some(seen) = s.seen().last() {
            assert_eq!(seen.header("Accept-Language"), Some("fr"), "{id}");
        }
        if read(c, &link, &p).is_some() {
            read_by_type += 1;
        }
    }
    std::fs::remove_dir_all(d).unwrap();
    assert!(refusals > 40 && read_by_type > 15, "{refusals} refus, {read_by_type} lectures");
}

#[test]
fn every_code_of_the_contract_reads_as_a_sentence() {
    let all = cases();
    assert!(all["codes_1480"].is_null());
    for code in all["codes_erreur_travail"].as_array().unwrap() {
        assert!(regex_code(code.as_str().unwrap()), "{code}");
    }
    for section in ["codes", "codes_page"] {
        for (code, statuses) in all[section].as_object().unwrap() {
            assert!(regex_code(code), "{code}");
            for s in statuses.as_array().unwrap() {
                let e = Error::Api(Box::new(crate::ApiError { status: s.as_u64().unwrap() as u16, code: code.clone(), detail: "Une phrase.".into(), ..Default::default() }));
                assert!(e.advice().starts_with("Une phrase."), "{code}");
            }
        }
    }
    // Les états d'un envoi et ceux d'un travail forment des listes fermées.
    let list = ours(&all);
    let find = |id: &str| list.iter().find(|c| c["id"] == id).unwrap().clone();
    assert_eq!(find("J26")["liste_fermee"], json!(["ouvert", "assemblage", "pret", "echoue", "consomme"]));
    assert_eq!(find("J29")["liste_fermee"], json!(["en_file", "en_cours", "fini", "echoue", "annule"]));
    // Trois morceaux pour 20 Mio, le dernier de 4 Mio.
    let c = find("J22");
    let (size, chunk) = (c["taille"].as_u64().unwrap(), c["taille_morceau"].as_u64().unwrap());
    assert_eq!((size.div_ceil(chunk), size - (size.div_ceil(chunk) - 1) * chunk), (c["attendu"]["morceaux"].as_u64().unwrap(), c["attendu"]["dernier"].as_u64().unwrap()));
}

fn regex_code(code: &str) -> bool {
    !code.is_empty() && code.len() <= 64 && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}
