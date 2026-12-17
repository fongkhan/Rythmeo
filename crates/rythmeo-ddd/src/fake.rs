//! Faux serveur des essais, sur `localhost`.

use crate::Origin;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1.as_str())
    }
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_default()
    }
}

#[derive(Clone)]
pub struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    cut: bool,
    late: u64,
    /// N'envoie que ce début du corps annoncé.
    keep: Option<usize>,
}

impl Answer {
    pub fn bare(status: u16, body: &[u8]) -> Answer {
        Answer { status, headers: vec![], body: body.into(), cut: false, late: 0, keep: None }
    }
    pub fn raw(status: u16, body: &[u8]) -> Answer {
        Self::bare(status, body)
    }
    pub fn truncated(mut self, n: usize) -> Answer {
        self.keep = Some(n);
        self
    }
    pub fn json(status: u16, v: Value) -> Answer {
        Self::bare(status, v.to_string().as_bytes()).with("X-DDD-Contrat-Rythmeo", "1")
    }
    pub fn refusal(status: u16, code: &str) -> Answer {
        Self::json(status, serde_json::json!({"detail": "non", "code": code}))
    }
    /// Connexion fermée sans réponse.
    pub fn cut() -> Answer {
        Answer { cut: true, ..Self::bare(0, b"") }
    }
    pub fn late(ms: u64) -> Answer {
        Answer { late: ms, ..Self::bare(200, b"") }
    }
    pub fn with(mut self, k: &str, v: &str) -> Answer {
        self.headers.retain(|h| !h.0.eq_ignore_ascii_case(k));
        self.headers.push((k.into(), v.into()));
        self
    }
}

/// Champ d'un formulaire : nom de fichier, contenu.
pub fn part(q: &Seen, name: &str) -> Option<(Option<String>, Vec<u8>)> {
    let mark = q.header("content-type")?.split("boundary=").nth(1)?.trim_matches('"').to_string();
    let find = |b: &[u8], n: &[u8]| b.windows(n.len()).position(|w| w == n);
    let mut rest = &q.body[..];
    let sep = format!("--{mark}");
    while let Some(i) = find(rest, sep.as_bytes()) {
        rest = &rest[i + sep.len()..];
        let head = find(rest, b"\r\n\r\n")?;
        let text = String::from_utf8_lossy(&rest[..head]).to_string();
        let end = head + 4 + find(&rest[head + 4..], format!("\r\n{sep}").as_bytes())?;
        if text.contains(&format!(" name=\"{name}\"")) {
            let file = text.split("filename=\"").nth(1).and_then(|s| s.split('"').next()).map(str::to_string);
            return Some((file, rest[head + 4..end].to_vec()));
        }
    }
    None
}

pub struct Server {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    /// `f` reçoit la requête et son numéro d'ordre.
    pub fn start(f: impl Fn(&Seen, usize) -> Answer + Send + Sync + 'static) -> Server {
        let l = TcpListener::bind(("localhost", 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let seen: Arc<Mutex<Vec<Seen>>> = Default::default();
        let (s, f) = (seen.clone(), Arc::new(f));
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let (s, f) = (s.clone(), f.clone());
                std::thread::spawn(move || serve(c, &s, &*f));
            }
        });
        Server { port, seen }
    }
    pub fn origin(&self) -> Origin {
        Origin::parse(&format!("http://localhost:{}", self.port)).unwrap()
    }
    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

fn serve(mut c: TcpStream, seen: &Mutex<Vec<Seen>>, f: &dyn Fn(&Seen, usize) -> Answer) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 65536];
    let mut more = |buf: &mut Vec<u8>, c: &mut TcpStream| match c.read(&mut chunk) {
        Ok(n) if n > 0 => {
            buf.extend_from_slice(&chunk[..n]);
            true
        }
        _ => false,
    };
    let head = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if !more(&mut buf, &mut c) {
            return;
        }
    };
    let text = String::from_utf8_lossy(&buf[..head]).to_string();
    let mut lines = text.lines();
    let mut first = lines.next().unwrap_or("").split(' ');
    let headers: Vec<(String, String)> = lines.filter_map(|l| l.split_once(": ")).map(|(k, v)| (k.into(), v.into())).collect();
    let mut q = Seen { method: first.next().unwrap_or("").into(), path: first.next().unwrap_or("").into(), headers, body: vec![] };
    let n: usize = q.header("content-length").and_then(|s| s.parse().ok()).unwrap_or(0);
    while buf.len() < head + 4 + n {
        if !more(&mut buf, &mut c) {
            return;
        }
    }
    q.body = buf[head + 4..head + 4 + n].to_vec();
    let i = {
        let mut s = seen.lock().unwrap();
        s.push(q.clone());
        s.len() - 1
    };
    let a = f(&q, i);
    std::thread::sleep(Duration::from_millis(a.late));
    if a.cut {
        return;
    }
    let mut out = format!("HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n", a.status, a.body.len());
    for (k, v) in &a.headers {
        out += &format!("{k}: {v}\r\n");
    }
    let _ = c.write_all(format!("{out}\r\n").as_bytes());
    let _ = c.write_all(&a.body[..a.keep.unwrap_or(a.body.len()).min(a.body.len())]);
    // curl ferme le premier. Sur la boucle locale de Windows, une fermeture alors que la fin de la réponse
    // est encore en route perd parfois ces derniers octets : 6 renvois sans réponse, puis la connexion est coupée.
    // Une réponse tronquée, elle, doit finir par la fermeture du serveur.
    if a.keep.is_none() {
        let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
        while c.read(&mut chunk).is_ok_and(|n| n > 0) {}
    }
}

// ---- Un DDD entier ---------------------------------------------------------

/// Jeton d'accès que le faux DDD reconnaît.
pub const ACCESS: &str = "jwt-essai";
/// Résultats d'une séparation.
pub const VOICE: &[u8] = b"fLaC-voix-voix-voix";
pub const REST: &[u8] = b"fLaC-fond-fond-fond";

fn sha(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Default)]
pub struct FakeSend {
    pub id: String,
    pub nature: String,
    pub name: String,
    pub sha: String,
    pub size: u64,
    pub state: String,
    /// Ce qu'il a servi à créer.
    pub used: Value,
    pub parts: std::collections::BTreeMap<u64, Vec<u8>>,
}

pub struct FakeWork {
    pub id: String,
    pub kind: String,
    pub state: String,
    pub origin: f64,
    polls: usize,
    /// Question à laquelle une annulation en cours aboutit.
    cancel_at: Option<usize>,
    /// Une annulation a été refusée : même lent, le travail peut finir.
    refused: bool,
}

#[derive(Default)]
pub struct FakeVideo {
    pub id: u64,
    pub sha: String,
    pub status: String,
    /// Dernière détection reçue.
    pub detx: String,
    pub separated: Option<bool>,
    /// Ses médias se préparent.
    media: bool,
    /// Code de l'échec de la dernière préparation des médias.
    media_error: Option<&'static str>,
    polls: usize,
}

/// Le côté DDD du contrat, en mémoire.
#[derive(Default)]
pub struct Ddd {
    pub sends: Vec<FakeSend>,
    pub works: Vec<FakeWork>,
    pub videos: Vec<FakeVideo>,
    /// Le compte n'a plus l'offre.
    pub no_plan: bool,
    /// Le code tapé par la personne : les sondages attendent.
    pub typed: bool,
    pub closed: bool,
    /// Les travaux ne finissent pas.
    pub slow: bool,
    /// Les travaux échouent avec ce code.
    pub fail: Option<&'static str>,
    /// Fins d'adresse dont une réponse, une par entrée, se perd après l'exécution.
    pub lose: Vec<&'static str>,
    /// Toutes les places de travaux du compte sont prises.
    pub crowded: bool,
    /// Nombre de demandes à clé à faire attendre, et l'attente demandée, en secondes.
    pub running: (u32, u64),
    /// Réponses aux demandes à clé : adresse, clé, contenu, réponse.
    keyed: Vec<(String, String, Vec<u8>, Answer)>,
    /// Réponse à la prochaine analyse de prise, par son statut et son code.
    pub analysis: Option<(u16, &'static str)>,
    /// Types de travaux que DDD n'annonce pas.
    pub hidden: Vec<&'static str>,
    /// Prises analysées : durée attendue, texte, octets du fichier.
    pub takes: Vec<(f64, String, usize)>,
    /// Résultats d'une séparation, pour les essais qui les écoutent.
    pub stems: Option<(Vec<u8>, Vec<u8>)>,
    /// La prochaine préparation des médias échoue avec ce code.
    pub media_fail: Option<&'static str>,
    /// Durée la plus longue d'une vidéo que permet l'offre, en minutes.
    pub video_minutes: Option<f64>,
    /// Les annulations de travaux en cours du compte sont épuisées.
    pub no_cancel: bool,
    /// Envois que d'autres travaux prennent avant le prochain lancement.
    pub taken: usize,
}

impl Ddd {
    const CHUNK: u64 = 4096;

    /// Faux DDD lancé, avec son état.
    pub fn start() -> (Server, Arc<Mutex<Ddd>>) {
        let ddd: Arc<Mutex<Ddd>> = Default::default();
        let d = ddd.clone();
        (Server::start(move |q, _| d.lock().unwrap().answer(q)), ddd)
    }

    fn send_json(s: &FakeSend) -> Value {
        let mut v = serde_json::json!({"envoi": s.id, "nature": s.nature, "taille": s.size, "sha256": s.sha, "taille_morceau": Self::CHUNK,
            "recus": s.parts.keys().collect::<Vec<_>>(), "etat": s.state, "expire_le": "x", "duree_s": 12.0});
        if s.state == "consomme" {
            v["consomme_par"] = s.used.clone();
        }
        v
    }

    fn stem(&self, voice: bool) -> Vec<u8> {
        match &self.stems {
            Some((v, _)) if voice => v.clone(),
            Some((_, r)) => r.clone(),
            None => if voice { VOICE.into() } else { REST.into() },
        }
    }

    /// Un travail tel que DDD le décrit (§3.6, point 3).
    pub fn work_json(w: &FakeWork, results: &[(&'static str, Vec<u8>)], fail: Option<&'static str>) -> Value {
        use serde_json::json;
        let live = matches!(w.state.as_str(), "en_file" | "en_cours");
        let media = |n: &str| if n.ends_with(".flac") { "audio/flac" } else if n.ends_with(".srt") { "application/x-subrip" } else { "application/json" };
        let list: Vec<Value> = if w.state == "fini" { results.iter().map(|r| json!({"nom": r.0, "type": media(r.0), "taille": r.1.len(), "sha256": sha(&r.1)})).collect() } else { vec![] };
        let mut v = json!({"travail": w.id, "type": w.kind, "cree_le": "2026-12-01T10:00:00Z", "etat": w.state, "progression": 0.5,
            "position": if !live { Value::Null } else if w.state == "en_file" { json!(1) } else { json!(0) },
            "estimation_s": if live { json!(30) } else { Value::Null },
            "moteur": if w.state == "en_file" { Value::Null } else { json!("ml") }, "resultats": list});
        if w.state == "echoue" {
            v["erreur"] = json!({"code": fail.unwrap_or("worker_perdu"), "detail": "Le traitement s'est perdu sur DDD."});
        }
        v
    }

    pub fn results(&self, w: &FakeWork) -> Vec<(&'static str, Vec<u8>)> {
        use serde_json::json;
        match w.kind.as_str() {
            "separation" => vec![("voix.flac", self.stem(true)), ("fond.flac", self.stem(false))],
            "transcription" => vec![("transcription.json", json!({"origine_s": w.origin, "langue": "fr", "modele": "x", "segments": [
                {"debut": 1.0, "fin": 2.5, "texte": " Tu entends ce bruit ?", "mots": [{"debut": 1.0, "fin": 1.2, "mot": "Tu"}]},
                {"debut": 5.0, "fin": 6.0, "texte": "C'est le vent.", "mots": []}]}).to_string().into_bytes()), ("transcription.srt", vec![])],
            _ => vec![("sons.json", json!({"origine_s": w.origin, "sons": [
                {"debut": 4.0, "fin": 4.8, "type": "rire", "score": 0.9}, {"debut": 8.0, "fin": 8.4, "type": "souffle", "score": 0.6}]}).to_string().into_bytes())],
        }
    }

    /// Oublie les clés, comme DDD au bout de 24 h.
    pub fn forget_keys(&mut self) {
        self.keyed.clear();
    }

    pub fn answer(&mut self, q: &Seen) -> Answer {
        let (path, query) = q.path.split_once('?').unwrap_or((&q.path, ""));
        let keyed = q.method == "POST" && (path.ends_with("/videos/depuis-envoi") || path.ends_with("/v1/travaux") || path.ends_with("/import-detx") && query.starts_with("apercu=false"));
        let key = q.header("idempotency-key").unwrap_or("").to_string();
        let fine = (22..=64).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        // Le contenu, jamais les octets de la requête.
        let content = match part(q, "file") {
            Some((_, f)) => {
                let mut params: Vec<&str> = query.split('&').collect();
                params.sort_unstable();
                [params.join("&").as_bytes(), b"\n", &f].concat()
            }
            None => q.json().to_string().into_bytes(),
        };
        if keyed && self.running.0 > 0 {
            self.running.0 -= 1;
            return Answer::refusal(409, "cle_en_cours").with("Retry-After", &self.running.1.to_string());
        }
        let a = match self.keyed.iter().find(|k| keyed && k.0 == path && k.1 == key) {
            _ if keyed && !fine => Answer::refusal(422, "cle_requise"),
            Some(k) if k.2 != content => Answer::refusal(422, "cle_reutilisee"),
            Some(k) => k.3.clone(),
            None => {
                let a = self.route(q);
                if keyed && a.status < 300 {
                    self.keyed.push((path.into(), key, content, a.clone()));
                }
                a
            }
        };
        if let Some(i) = self.lose.iter().position(|end| q.method == "POST" && path.ends_with(end) && a.status < 300) {
            self.lose.remove(i);
            return Answer::cut();
        }
        a
    }

    fn route(&mut self, q: &Seen) -> Answer {
        use serde_json::json;
        let (path, query) = q.path.trim_start_matches("/api/v1/").split_once('?').unwrap_or((q.path.trim_start_matches("/api/v1/"), ""));
        let steps: Vec<&str> = path.split('/').collect();
        let m = q.method.as_str();
        let pair = || Answer::json(200, json!({"access_token": ACCESS, "refresh_token": format!("ddda_{:043}", 1), "expires_in": 3600, "compte": {"id": 7, "username": "alba"}}));
        if steps[0] == "appareils" {
            return match steps[1] {
                "demande" => Answer::json(200, json!({"device_code": "dev", "user_code": "BDFH-KMPR", "verification_uri": "https://ddd.invalid/appareil", "expires_in": 300, "interval": 0})),
                "jeton" if !self.typed => Answer::refusal(400, "authorization_pending"),
                "renouveler" if self.closed => Answer::refusal(401, "session_fermee"),
                "fermer" => {
                    self.closed = true;
                    Answer::raw(204, b"").with(crate::http::HEADER, "1")
                }
                _ => pair(),
            };
        }
        if self.closed || q.header("authorization") != Some(&format!("Bearer {ACCESS}")) {
            return Answer::refusal(401, "session");
        }
        let free = matches!((m, steps[0]), ("GET" | "DELETE", "envois" | "travaux")) && path != "travaux/types" || steps[0] == "users";
        if self.no_plan && !free {
            return Answer::refusal(402, "offre").with("X-Fonctionnalite-Requise", "rythmeo");
        }
        match (m, &steps[..]) {
            ("GET", ["users", "me", "subscription"]) => {
                let features: &[&str] = if self.no_plan { &["studio"] } else { &["studio", "rythmeo"] };
                Answer::json(200, json!({"plan": {"name": if self.no_plan { "Découverte" } else { "Studio" }, "features": features, "limits": {"travaux_minutes_par_mois": 600, "video_minutes": self.video_minutes}}, "status": "active", "enforcement": true,
                    "usage": {"travaux_minutes": 50, "travaux_minutes_plafond": 300, "travaux_minutes_restantes": 250, "stockage_octets": 0, "stockage_plafond_octets": 1}}))
            }
            ("GET", ["projects"]) => Answer::json(200, json!([{"id": 5, "name": "Le Phare", "role": "owner", "videos": self.video_list()}, {"id": 6, "name": "Autre", "role": "editor", "videos": []}])),
            ("GET", ["projects", id]) => Answer::json(200, json!({"id": id.parse::<u64>().unwrap(), "name": "Le Phare", "videos": self.video_list()})),
            (_, ["envois", rest @ ..]) => self.sends(q, rest),
            ("POST", ["videos", "depuis-envoi"]) => self.create(&q.json()),
            (_, ["videos", id, what]) => self.video(q, id.parse().unwrap(), what, query),
            (_, ["travaux", rest @ ..]) => self.work(q, rest),
            ("POST", ["analyses-de-prise"]) => {
                if let Some((status, code)) = self.analysis.take() {
                    let a = Answer::refusal(status, code);
                    return if code == "quota_atteint" { a.with("X-Quota-Atteint", "travaux_minutes_par_mois") } else { a };
                }
                let (Some((_, wav)), Some((_, expected))) = (part(q, "prise"), part(q, "attendu")) else { return Answer::refusal(422, "attendu_invalide") };
                let e: Value = serde_json::from_slice(&expected).unwrap_or_default();
                if !wav.starts_with(b"RIFF") {
                    return Answer::refusal(422, "format_refuse");
                }
                let d = e["duree_s"].as_f64().unwrap_or(0.0);
                if !(0.0 < d && d <= 60.0) {
                    return Answer::refusal(422, "attendu_invalide");
                }
                self.takes.push((d, e["texte"].as_str().unwrap_or("").into(), wav.len()));
                Answer::json(200, json!({"decalage_attaque_s": 0.12, "score": 88.0, "duree_parole_s": 0.9}))
            }
            _ => Answer::refusal(403, "portee_appareil"),
        }
    }

    fn video_list(&self) -> Vec<Value> {
        self.videos.iter().map(|v| serde_json::json!({"id": v.id, "filename": "video.mkv", "status": v.status, "fps": 25.0, "tc_depart": null, "repliques": v.detx.matches("<line ").count()})).collect()
    }

    fn sends(&mut self, q: &Seen, rest: &[&str]) -> Answer {
        use serde_json::json;
        let hash = sha;
        if rest.is_empty() {
            if q.method == "GET" {
                return Answer::json(200, json!(self.sends.iter().map(Self::send_json).collect::<Vec<_>>()));
            }
            let b = q.json();
            let text = |k: &str| b[k].as_str().unwrap_or("").to_string();
            let (sha, size) = (text("sha256"), b["taille"].as_u64().unwrap_or(0));
            let live = |s: &FakeSend| s.sha == sha && s.size == size && ["ouvert", "assemblage", "pret"].contains(&s.state.as_str());
            if !self.sends.iter().any(live) {
                self.sends.push(FakeSend { id: format!("e_{}", self.sends.len()), nature: text("nature"), name: text("nom"), sha: sha.clone(), size, state: "ouvert".into(), ..Default::default() });
            }
            return Answer::json(201, Self::send_json(self.sends.iter().find(|s| live(s)).unwrap()));
        }
        let Some(i) = self.sends.iter().position(|s| s.id == rest[0]) else { return Answer::refusal(404, "introuvable") };
        let s = &mut self.sends[i];
        match (q.method.as_str(), &rest[1..]) {
            ("GET", []) => Answer::json(200, Self::send_json(s)),
            ("PUT", ["morceaux", n]) => {
                let n: u64 = n.parse().unwrap();
                if s.state != "ouvert" {
                    return Answer::refusal(409, "envoi_en_assemblage");
                }
                if n * Self::CHUNK >= s.size || q.body.len() as u64 != Self::CHUNK.min(s.size - n * Self::CHUNK) || q.header("x-sha256") != Some(&hash(&q.body)) {
                    return Answer::refusal(400, "morceau_invalide");
                }
                s.parts.insert(n, q.body.clone());
                Answer::json(200, json!({}))
            }
            ("POST", ["finir"]) => {
                let whole: Vec<u8> = s.parts.values().flatten().copied().collect();
                s.state = if hash(&whole) == s.sha { "pret" } else { "echoue" }.into();
                Answer::json(202, json!({"etat": "assemblage"}))
            }
            ("DELETE", []) => {
                self.sends.remove(i);
                Answer::json(200, json!({}))
            }
            _ => Answer::refusal(403, "portee_appareil"),
        }
    }

    fn take_send(&mut self, id: &str, nature: &str, used: Value) -> Option<String> {
        let s = self.sends.iter_mut().find(|s| s.id == id && s.nature == nature && s.state == "pret")?;
        s.state = "consomme".into();
        s.used = used;
        Some(s.sha.clone())
    }

    fn create(&mut self, b: &Value) -> Answer {
        use serde_json::json;
        let id = b["envoi"].as_str().unwrap_or("").to_string();
        let sha = self.sends.iter().find(|s| s.id == id).map(|s| s.sha.clone());
        if let Some(v) = self.videos.iter().find(|v| Some(&v.sha) == sha.as_ref()).filter(|_| b["doublon"] != true) {
            return Answer::json(409, json!({"detail": "Cette vidéo est déjà dans le projet.", "code": "video_deja_la", "deja": v.id}));
        }
        let new = 812 + self.videos.len() as u64;
        let Some(sha) = self.take_send(&id, "video", json!({"video": new})) else { return Answer::refusal(409, "envoi_inutilisable") };
        let id = new;
        self.videos.push(FakeVideo { id, sha, status: "uploaded".into(), ..Default::default() });
        Answer::json(200, json!({"id": id, "status": "uploaded"}))
    }

    fn video(&mut self, q: &Seen, id: u64, what: &str, query: &str) -> Answer {
        use serde_json::json;
        let fail = &mut self.media_fail;
        let Some(v) = self.videos.iter_mut().find(|v| v.id == id) else { return Answer::refusal(404, "introuvable") };
        match (q.method.as_str(), what) {
            ("POST", "import-detx") => {
                if !v.detx.is_empty() {
                    return Answer::json(409, json!({"detail": "Cette vidéo a déjà des répliques.", "code": "video_non_vide"}));
                }
                let Some((_, b)) = part(q, "file") else { return Answer::refusal(422, "detx") };
                let text = String::from_utf8(b).unwrap();
                let lines = text.matches("<line ").count();
                let mut reply = json!({"apercu": true, "mode": "remplacer", "cadence": {"fps": 25.0, "drop": false, "source": "devinee"}, "tc_detx": "10:00:00:00", "tc_video": null,
                    "tc_adopte": "10:00:00:00", "ecart_tc": false, "roles": 1, "repliques": lines, "signes": 0, "boucles": 0, "plans": 0, "pertes": {"ancres": 2, "phrases_ouvertes": 0}, "a_effacer": 0});
                if query.starts_with("apercu=true") {
                    return Answer::json(200, reply);
                }
                let ids: serde_json::Map<String, Value> = text.match_indices(" ddd:tmp=\"").enumerate().map(|(k, (i, n))| {
                    let t = text[i + n.len()..].split('"').next().unwrap().to_string();
                    (t, json!(format!("d_{k:022}")))
                }).collect();
                v.detx = text;
                reply["apercu"] = json!(false);
                reply["export"] = json!(format!("x_{id:022}"));
                reply["lignes"] = json!(ids);
                Answer::json(200, reply)
            }
            ("POST", "preparer-medias") if v.status == "ready" => Answer::refusal(409, "deja_preparee"),
            ("POST", "preparer-medias") if v.media => Answer::refusal(409, "preparation_en_cours"),
            ("POST", "preparer-medias") => {
                (v.separated, v.media, v.media_error, v.polls) = (q.json()["separer"].as_bool(), true, None, 0);
                Answer::json(202, json!({"id": id, "status": v.status, "medias_en_cours": true}))
            }
            ("GET", "status") => {
                v.polls += 1;
                if v.media && v.polls > 1 {
                    v.media = false;
                    v.media_error = fail.take();
                    if v.media_error.is_none() {
                        v.status = "ready".into();
                    }
                }
                let error = v.media_error.map(|c| json!({"code": c, "detail": "La séparation de la voix et du fond a échoué."}));
                Answer::json(200, json!({"id": id, "status": v.status, "progress": 50, "medias_en_cours": v.media, "medias_erreur": error}))
            }
            _ => Answer::refusal(403, "portee_appareil"),
        }
    }

    fn work(&mut self, q: &Seen, rest: &[&str]) -> Answer {
        use serde_json::json;
        match (q.method.as_str(), rest) {
            ("GET", ["types"]) => {
                let t = |k: &str, w: f64| json!({"type": k, "disponible": true, "synchrone": false, "moteur": "ml", "duree_max_s": 3600, "cout": 4.0, "coefficient": w});
                let mut types = vec![t("separation", 1.0), t("transcription", 0.5), t("sons_de_voix", 0.25),
                    json!({"type": "analyse_de_prise", "synchrone": true, "duree_max_s": 60, "disponible": true, "moteur": "ml", "cout": null, "coefficient": 0.25})];
                types.retain(|t| !self.hidden.iter().any(|h| t["type"] == *h));
                Answer::json(200, json!({"types": types, "minutes_restantes": 250, "minutes_plafond": 300}))
            }
            ("GET", []) => Answer::json(200, json!(self.works.iter().rev().map(|w| Self::work_json(w, &self.results(w), self.fail)).collect::<Vec<_>>())),
            ("POST", []) => {
                let b = q.json();
                if self.crowded {
                    return Answer::refusal(409, "travail_en_cours");
                }
                let id = format!("t_{}", self.works.len());
                // Un autre travail a pris l'envoi juste avant.
                if let (Some(e), true) = (b["source"]["envoi"].as_str(), self.taken > 0) {
                    if let Some(s) = self.sends.iter_mut().find(|s| s.id == e && s.state == "pret") {
                        self.taken -= 1;
                        s.state = "consomme".into();
                        return Answer::refusal(409, "envoi_inutilisable");
                    }
                }
                let ok = match (b["source"]["envoi"].as_str(), b["source"]["travail"].as_str()) {
                    (Some(e), None) => self.take_send(e, "audio", json!({"travail": id})).is_some(),
                    (None, Some(t)) => self.works.iter().any(|w| w.id == t && w.state == "fini"),
                    _ => false,
                };
                if !ok {
                    return Answer::refusal(404, "introuvable");
                }
                self.works.push(FakeWork { id: id.clone(), kind: b["type"].as_str().unwrap().into(), state: "en_file".into(), origin: b["options"]["origine_s"].as_f64().unwrap_or(0.0), polls: 0, cancel_at: None, refused: false });
                Answer::json(202, json!({"travail": id, "etat": "en_file", "position": 1, "estimation_s": 60}))
            }
            (m, [id, more @ ..]) => {
                let Some(i) = self.works.iter().position(|w| w.id == *id) else { return Answer::refusal(404, "introuvable") };
                let done = self.works[i].state == "fini";
                let results = self.results(&self.works[i]);
                let (slow, fail, no_cancel) = (self.slow, self.fail, self.no_cancel);
                let w = &mut self.works[i];
                match (m, more) {
                    ("GET", []) => {
                        w.polls += 1;
                        match w.cancel_at {
                            Some(n) if w.polls >= n => w.state = "annule".into(),
                            Some(_) => {}
                            None if matches!(w.state.as_str(), "en_file" | "en_cours") && w.polls > 1 => {
                                w.state = match fail {
                                    _ if (slow && !w.refused) || w.polls == 2 => "en_cours",
                                    Some(_) => "echoue",
                                    None => "fini",
                                }.into();
                            }
                            None => {}
                        }
                        Answer::json(200, Self::work_json(w, &results, fail))
                    }
                    ("DELETE", []) => {
                        match w.state.as_str() {
                            "en_file" => w.state = "annule".into(),
                            // Le travail continue jusqu'au bout.
                            "en_cours" if no_cancel => {
                                w.refused = true;
                                return Answer::refusal(409, "annulations_epuisees");
                            }
                            // Le worker le lit entre deux blocs : il se lit encore en cours à la question suivante.
                            "en_cours" => w.cancel_at = Some(w.polls + 2),
                            _ => {
                                self.works.remove(i);
                            }
                        }
                        Answer::raw(204, b"").with(crate::http::HEADER, "1")
                    }
                    ("GET", ["resultats", name]) if done => match results.iter().find(|r| r.0 == *name) {
                        Some((_, b)) => {
                            let tag = format!("\"{}\"", sha(b));
                            let from = q.header("range").filter(|_| q.header("if-range") == Some(&tag)).and_then(|r| r.strip_prefix("bytes=")?.strip_suffix('-')?.parse::<usize>().ok());
                            match from.filter(|f| *f < b.len()) {
                                Some(f) => Answer::raw(206, &b[f..]).with("Content-Range", &format!("bytes {f}-{}/{}", b.len() - 1, b.len())),
                                None => Answer::raw(200, b),
                            }.with(crate::http::HEADER, "1").with("ETag", &tag)
                        }
                        None => Answer::refusal(404, "introuvable"),
                    },
                    _ => Answer::refusal(404, "introuvable"),
                }
            }
            _ => Answer::refusal(403, "portee_appareil"),
        }
    }
}
