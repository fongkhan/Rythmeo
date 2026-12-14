//! Envoi d'un fichier par morceaux, avec reprise après coupure ou fermeture.

use crate::error::{delay, plain};
use crate::http::{Body, Request, Response};
use crate::link::{Link, Phase, Progress};
use crate::{lock, write_atomic, Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Nature {
    Audio,
    Video,
}

impl Nature {
    fn code(self) -> &'static str {
        match self {
            Nature::Audio => "audio",
            Nature::Video => "video",
        }
    }
    /// Nom neutre : seule l'extension dit quelque chose du fichier.
    fn name(self, path: &Path) -> String {
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let ok = (1..=5).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric());
        format!("{}.{}", self.code(), if ok { &ext } else { "bin" })
    }
}

/// Envoi commencé, gardé pour le reprendre.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Entry {
    site: String,
    compte: String,
    envoi: String,
    chemin: PathBuf,
    nature: Nature,
    taille: u64,
    /// Date du fichier, en nanosecondes Unix.
    date: u64,
    sha256: String,
    taille_morceau: u64,
}

/// `envois.json` du cache, partagé par toutes les fenêtres.
struct Store {
    file: PathBuf,
}

impl Store {
    fn all(&self) -> Vec<Entry> {
        std::fs::read(&self.file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    fn change(&self, f: impl FnOnce(&mut Vec<Entry>)) -> Result<()> {
        let _lock = lock(&self.file.with_extension("verrou"))?;
        let mut v = self.all();
        f(&mut v);
        let b = serde_json::to_vec_pretty(&v).map_err(|e| Error::Invalid(e.to_string()))?;
        Ok(write_atomic(&self.file, &b)?)
    }
    fn put(&self, e: &Entry) -> Result<()> {
        self.change(|v| {
            v.retain(|o| !(o.site == e.site && (o.envoi == e.envoi || o.compte == e.compte && o.chemin == e.chemin && o.nature == e.nature)));
            v.push(e.clone());
        })
    }
    fn forget(&self, site: &str, envoi: &str) -> Result<()> {
        self.change(|v| v.retain(|o| o.site != site || o.envoi != envoi))
    }
}

/// Envoi que DDD a vérifié.
#[derive(Debug, Clone, PartialEq)]
pub struct Ready {
    pub envoi: String,
    /// Durée mesurée par le serveur, pour l'audio.
    pub duree_s: Option<f64>,
}

pub struct Uploader<'a> {
    link: &'a Link<'a>,
    account: String,
    store: Store,
    prints: Prints,
    /// Durée d'une seconde, raccourcie par les essais.
    second: Duration,
}

/// Empreintes déjà calculées (`empreintes.json` du cache), par chemin, taille et date.
pub struct Prints {
    file: PathBuf,
}

#[derive(Clone, Serialize, Deserialize)]
struct Print {
    chemin: PathBuf,
    taille: u64,
    date: u64,
    sha256: String,
}

impl Prints {
    const MAX: usize = 300;

    pub fn new(cache: &Path) -> Prints {
        Prints { file: cache.join("empreintes.json") }
    }
    fn all(&self) -> Vec<Print> {
        std::fs::read(&self.file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Empreinte connue, sans rien lire du fichier.
    pub fn known(&self, path: &Path) -> Option<String> {
        let f = facts(&File::open(path).ok()?).ok()?;
        self.all().into_iter().find(|p| p.chemin == path && p.taille == f.size && p.date == f.date).map(|p| p.sha256)
    }

    /// Empreinte complète, relue au besoin.
    pub fn of(&self, path: &Path, p: &Progress) -> Result<String> {
        match self.known(path) {
            Some(s) => Ok(s),
            None => self.read(path, p),
        }
    }

    /// Relit tout le fichier.
    fn read(&self, path: &Path, p: &Progress) -> Result<String> {
        let mut file = File::open(path)?;
        let f = facts(&file)?;
        p.begin(Phase::Hashing, f.size);
        let sha256 = hash(&mut file, p)?;
        if facts(&File::open(path)?)? != f {
            return Err(Error::Changed);
        }
        let _lock = lock(&self.file.with_extension("verrou"))?;
        let mut v = self.all();
        v.retain(|o| o.chemin != path);
        v.push(Print { chemin: path.into(), taille: f.size, date: f.date, sha256: sha256.clone() });
        let extra = v.len().saturating_sub(Self::MAX);
        v.drain(..extra);
        let b = serde_json::to_vec_pretty(&v).map_err(|e| Error::Invalid(e.to_string()))?;
        write_atomic(&self.file, &b)?;
        Ok(sha256)
    }
}

/// Ce que l'on sait d'un fichier avant de l'envoyer.
#[derive(PartialEq)]
struct Facts {
    size: u64,
    date: u64,
}

fn facts(f: &File) -> Result<Facts> {
    let m = f.metadata()?;
    let date = m.modified()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    Ok(Facts { size: m.len(), date })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Un identifiant entre dans une adresse : rien d'autre que ces caractères.
fn valid_id(s: &str) -> bool {
    s.strip_prefix("e_").is_some_and(|r| (1..=128).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Etat {
    Ouvert,
    Assemblage,
    Pret,
    Echoue,
    Consomme,
}

/// Un envoi tel que DDD le décrit.
#[derive(Debug, Clone)]
pub struct Envoi {
    pub id: String,
    pub etat: Etat,
    pub nature: String,
    pub taille: u64,
    recus: HashSet<u64>,
    chunk: u64,
    error: (String, String),
    duree_s: Option<f64>,
    used_by: Option<Consumer>,
}

/// Ce qu'un envoi a servi à créer.
#[derive(Debug, Clone, PartialEq)]
pub enum Consumer {
    Video(u64),
    Work(String),
}

impl Envoi {
    fn new(v: &Value) -> Result<Envoi> {
        Ok(Envoi {
            id: v["envoi"].as_str().filter(|s| valid_id(s)).ok_or_else(|| Error::unexpected("identifiant d'envoi"))?.into(),
            etat: match v["etat"].as_str() {
                Some("ouvert") => Etat::Ouvert,
                Some("assemblage") => Etat::Assemblage,
                Some("pret") => Etat::Pret,
                Some("echoue") => Etat::Echoue,
                Some("consomme") => Etat::Consomme,
                _ => return Err(Error::unexpected("état d'un envoi")),
            },
            nature: v["nature"].as_str().unwrap_or("").into(),
            taille: v["taille"].as_u64().unwrap_or(0),
            recus: v["recus"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect(),
            chunk: v["taille_morceau"].as_u64().filter(|n| (1..=100_000_000).contains(n)).ok_or_else(|| Error::unexpected("taille des morceaux"))?,
            error: (v["erreur"]["code"].as_str().unwrap_or("").into(), plain(&v["erreur"]["detail"])),
            duree_s: v["duree_s"].as_f64(),
            used_by: v["consomme_par"]["video"].as_u64().map(Consumer::Video).or_else(|| Some(Consumer::Work(v["consomme_par"]["travail"].as_str()?.into()))),
        })
    }
    fn read(r: &Response) -> Result<Envoi> {
        Envoi::new(&r.json()?)
    }
}

/// Envois du compte gardés sur DDD.
pub fn list(link: &Link, p: &Progress) -> Result<Vec<Envoi>> {
    let v = link.call(p, &|| Request::new("GET", "/envois"))?.json()?;
    v.as_array().ok_or_else(|| Error::unexpected("liste des envois"))?.iter().map(Envoi::new).collect()
}

/// Ce qu'un envoi a servi à créer, d'après DDD.
pub fn consumer(link: &Link, p: &Progress, envoi: &str) -> Result<Option<Consumer>> {
    if !valid_id(envoi) {
        return Ok(None);
    }
    match link.call(p, &|| Request::new("GET", format!("/envois/{envoi}"))) {
        Err(e) if e.status() == 404 => Ok(None),
        r => Ok(Envoi::read(&r?)?.used_by),
    }
}

impl<'a> Uploader<'a> {
    /// `cache` : dossier DDD du cache, où se gardent `envois.json` et `empreintes.json`.
    pub fn new(link: &'a Link<'a>, account: &str, cache: &Path) -> Uploader<'a> {
        Uploader { link, account: account.into(), store: Store { file: cache.join("envois.json") }, prints: Prints::new(cache), second: Duration::from_secs(1) }
    }

    fn site(&self) -> &str {
        self.link.site()
    }

    fn state(&self, p: &Progress, envoi: &str) -> Result<(Envoi, Option<u64>)> {
        let path = format!("/envois/{envoi}");
        let r = self.link.call(p, &|| Request::new("GET", path.clone()))?;
        Ok((Envoi::read(&r)?, r.header("Retry-After").and_then(delay)))
    }

    /// Ouvre l'envoi, ou le retrouve : la demande est idempotente.
    fn open(&self, p: &Progress, path: &Path, nature: Nature, f: &Facts, sha256: &str) -> Result<(Entry, Envoi)> {
        let body = json!({"nature": nature.code(), "nom": nature.name(path), "taille": f.size, "sha256": sha256});
        let x = Envoi::read(&self.link.call(p, &|| Request { body: Body::Json(body.clone()), ..Request::new("POST", "/envois") })?)?;
        if matches!(x.etat, Etat::Echoue | Etat::Consomme) {
            return Err(Error::unexpected("un envoi fini est rendu comme neuf"));
        }
        let e = Entry {
            site: self.site().into(), compte: self.account.clone(), envoi: x.id.clone(), chemin: path.into(), nature,
            taille: f.size, date: f.date, sha256: sha256.into(), taille_morceau: x.chunk,
        };
        self.store.put(&e)?;
        Ok((e, x))
    }

    fn known(&self, path: &Path, nature: Nature) -> Option<Entry> {
        self.store.all().into_iter().find(|e| e.site == self.site() && e.compte == self.account && e.chemin == path && e.nature == nature && valid_id(&e.envoi))
    }

    /// Envoie `path`, en reprenant un envoi commencé. Rend la main quand DDD l'a vérifié.
    pub fn send(&self, path: &Path, nature: Nature, p: &Progress) -> Result<Ready> {
        let (mut again, mut moved) = (false, 0);
        loop {
            let x = match self.attempt(path, nature, p) {
                Err(x) if x.code() == "morceau_different" => x,
                r => return r,
            };
            // Les octets de DDD ne sont pas les nôtres : le fichier a bougé, ou l'envoi est incohérent.
            let Some(e) = self.known(path, nature) else { return Err(x) };
            let changed = self.prints.read(path, p)? != e.sha256;
            self.abandon(&e.envoi)?;
            if changed && moved < 3 {
                moved += 1;
                p.set_note("Le fichier a changé : l'envoi recommence à zéro.");
            } else if !changed && !again {
                again = true;
                p.set_note("L'envoi était incohérent : il recommence à zéro.");
            } else {
                return Err(x);
            }
        }
    }

    fn attempt(&self, path: &Path, nature: Nature, p: &Progress) -> Result<Ready> {
        let mut file = File::open(path)?;
        let f = facts(&file)?;
        if f.size == 0 {
            return Err(Error::Invalid("Le fichier est vide.".into()));
        }
        let known = self.known(path, nature).filter(|e| e.taille == f.size && e.date == f.date);
        let sha256 = match &known {
            Some(e) => e.sha256.clone(),
            None => self.prints.of(path, p)?,
        };
        let mut current = None;
        if let Some(e) = known {
            match self.state(p, &e.envoi) {
                Ok((x, _)) if matches!(x.etat, Etat::Echoue | Etat::Consomme) => self.store.forget(self.site(), &e.envoi)?,
                Ok((x, _)) => current = Some((e, x)),
                // Effacé, ou à un autre compte.
                Err(x) if x.status() == 404 => self.store.forget(self.site(), &e.envoi)?,
                Err(x) => return Err(x),
            }
        }
        let (mut e, mut x) = match current {
            Some(c) => c,
            None => self.open(p, path, nature, &f, &sha256)?,
        };
        let mut again = 0;
        loop {
            match x.etat {
                Etat::Pret => return Ok(Ready { envoi: e.envoi, duree_s: x.duree_s }),
                Etat::Assemblage => return self.wait(p, &e),
                _ => {}
            }
            match self.chunks(p, &mut file, &f, &e, &x.recus).and_then(|_| self.finish(p, &e)) {
                // Mes morceaux ne sont pas les siens, ou l'envoi a expiré : on le rouvre, deux fois au plus.
                Err(err) if again < 2 && (err.code() == "morceau_invalide" || err.status() == 404) => {
                    again += 1;
                    if err.status() == 404 {
                        self.store.forget(self.site(), &e.envoi)?;
                    }
                    (e, x) = self.open(p, path, nature, &f, &sha256)?;
                }
                Err(err) => return Err(err),
                Ok(()) => return self.wait(p, &e),
            }
        }
    }

    fn chunks(&self, p: &Progress, file: &mut File, f: &Facts, e: &Entry, got: &HashSet<u64>) -> Result<()> {
        p.begin(Phase::Sending, f.size);
        let n = f.size.div_ceil(e.taille_morceau);
        let len = |k: u64| e.taille_morceau.min(f.size - k * e.taille_morceau);
        p.done.store((0..n).filter(|k| got.contains(k)).map(len).sum(), Relaxed);
        for k in (0..n).filter(|k| !got.contains(k)) {
            let mut buf = vec![0; len(k) as usize];
            file.seek(SeekFrom::Start(k * e.taille_morceau))?;
            file.read_exact(&mut buf).map_err(|_| Error::Changed)?;
            // Le chemin, et non le fichier ouvert : il a pu être remplacé.
            if facts(&File::open(&e.chemin)?)? != *f {
                return Err(Error::Changed);
            }
            let sum = hex(&Sha256::digest(&buf));
            let sent = self.link.call(p, &|| Request {
                headers: vec![("X-Sha256", sum.clone())],
                body: Body::Raw(buf.clone()),
                ..Request::new("PUT", format!("/envois/{}/morceaux/{k}", e.envoi))
            });
            match sent {
                // Déjà fini, par une autre fenêtre ou avant une coupure.
                Err(x) if x.code() == "envoi_en_assemblage" => return Ok(()),
                r => r?,
            };
            p.done.fetch_add(len(k), Relaxed);
        }
        Ok(())
    }

    fn finish(&self, p: &Progress, e: &Entry) -> Result<()> {
        p.set(Phase::Checking);
        match self.link.call(p, &|| Request::new("POST", format!("/envois/{}/finir", e.envoi))) {
            Err(x) if x.code() != "envoi_en_assemblage" => Err(x),
            _ => Ok(()),
        }
    }

    fn wait(&self, p: &Progress, e: &Entry) -> Result<Ready> {
        p.set(Phase::Checking);
        let begun = Instant::now();
        loop {
            let (x, retry) = match self.state(p, &e.envoi) {
                Err(x) if x.status() == 404 => {
                    self.store.forget(self.site(), &e.envoi)?;
                    return Err(x);
                }
                s => s?,
            };
            match x.etat {
                Etat::Pret => return Ok(Ready { envoi: x.id, duree_s: x.duree_s }),
                Etat::Assemblage => {
                    // Au rythme du serveur, sinon toutes les 2 s la première minute puis toutes les 10 s.
                    let s = retry.unwrap_or(if begun.elapsed() < self.second * 60 { 2 } else { 10 }).max(1);
                    p.sleep(self.second * s.min(600) as u32)?;
                }
                Etat::Echoue => {
                    self.store.forget(self.site(), &e.envoi)?;
                    return Err(rejected(x.error));
                }
                _ => return Err(Error::unexpected("état d'un envoi après sa fin")),
            }
        }
    }

    /// Renonce à un envoi, sur DDD et ici.
    pub fn abandon(&self, envoi: &str) -> Result<()> {
        if !valid_id(envoi) {
            return Err(Error::Invalid("Envoi inconnu.".into()));
        }
        match self.link.call(&Progress::default(), &|| Request::new("DELETE", format!("/envois/{envoi}"))) {
            Err(x) if x.status() != 404 => Err(x),
            _ => self.store.forget(self.site(), envoi),
        }
    }

    /// L'envoi a servi : il n'y a plus rien à reprendre.
    pub fn used(&self, envoi: &str) -> Result<()> {
        self.store.forget(self.site(), envoi)
    }
}

fn rejected((code, detail): (String, String)) -> Error {
    let detail = if detail.is_empty() { format!("DDD a refusé le fichier ({code}).") } else { detail };
    Error::Rejected { code, detail }
}

pub(crate) fn hash(file: &mut File, p: &Progress) -> Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let (mut h, mut buf) = (Sha256::new(), vec![0u8; 1 << 20]);
    loop {
        p.check()?;
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(hex(&h.finalize()));
        }
        h.update(&buf[..n]);
        p.done.fetch_add(n as u64, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{Answer, Seen, Server};
    use crate::http::Client;
    use crate::session::Tokens;
    use crate::{test_dir, Secret};
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    /// Jeton « vieux » refusé une fois, « neuf » ensuite.
    struct Renewing(Mutex<String>);
    impl Tokens for Renewing {
        fn access(&self) -> Result<Secret> {
            Ok(Secret::new(self.0.lock().unwrap().clone()))
        }
        fn rejected(&self, t: &Secret) -> Result<Secret> {
            assert_eq!(t.expose(), "vieux");
            *self.0.lock().unwrap() = "neuf".into();
            self.access()
        }
    }
    fn tokens(s: &str) -> Renewing {
        Renewing(Mutex::new(s.into()))
    }

    const CHUNK: u64 = 1000;

    #[derive(Default)]
    struct Sent {
        id: String,
        sha: String,
        size: u64,
        state: String,
        parts: BTreeMap<u64, Vec<u8>>,
        polls: usize,
    }
    impl Sent {
        fn json(&self) -> Value {
            let mut v = json!({"envoi": self.id, "nature": "video", "taille": self.size, "sha256": self.sha, "taille_morceau": CHUNK,
                "recus": self.parts.keys().collect::<Vec<_>>(), "etat": self.state, "expire_le": "x"});
            if self.state == "pret" {
                v["duree_s"] = json!(1.5);
            }
            if self.state == "echoue" {
                v["erreur"] = json!({"code": "format_refuse", "detail": "Format refusé."});
            }
            v
        }
    }
    /// Le côté DDD des envois, tel que le contrat le décrit.
    #[derive(Default)]
    struct Ddd {
        sent: Vec<Sent>,
        /// Plus un envoi n'existe sous cet identifiant.
        lost: bool,
    }

    impl Ddd {
        fn answer(&mut self, q: &Seen) -> Answer {
            if q.header("authorization") == Some("Bearer vieux") {
                return Answer::refusal(401, "x");
            }
            let path: Vec<&str> = q.path.trim_start_matches("/api/v1/envois").split('/').skip(1).collect();
            if path.is_empty() {
                let b = q.json();
                assert_eq!(b.as_object().unwrap().len(), 4);
                let (sha, size) = (b["sha256"].as_str().unwrap(), b["taille"].as_u64().unwrap());
                let live = |s: &Sent| s.sha == sha && s.size == size && ["ouvert", "assemblage", "pret"].contains(&s.state.as_str());
                if !self.sent.iter().any(live) {
                    self.sent.push(Sent { id: format!("e_{}", self.sent.len()), sha: sha.into(), size, state: "ouvert".into(), ..Default::default() });
                }
                let s = self.sent.iter().find(|s| live(s)).unwrap();
                return Answer::json(201, s.json());
            }
            let Some(s) = self.sent.iter_mut().find(|s| s.id == path[0]).filter(|_| !self.lost) else { return Answer::refusal(404, "introuvable") };
            match (q.method.as_str(), &path[1..]) {
                ("GET", []) => {
                    if s.state == "assemblage" {
                        s.polls += 1;
                        if s.polls > 1 {
                            let all: Vec<u8> = s.parts.values().flatten().copied().collect();
                            s.state = if hex(&Sha256::digest(&all)) == s.sha { "pret" } else { "echoue" }.into();
                        }
                    }
                    let a = Answer::json(200, s.json());
                    if s.state == "assemblage" { a.with("Retry-After", "1") } else { a }
                }
                ("PUT", ["morceaux", n]) => {
                    let n: u64 = n.parse().unwrap();
                    if s.state != "ouvert" {
                        return Answer::refusal(409, "envoi_en_assemblage");
                    }
                    if n * CHUNK >= s.size || q.body.len() as u64 != CHUNK.min(s.size - n * CHUNK) {
                        return Answer::refusal(400, "morceau_invalide");
                    }
                    assert_eq!(q.header("x-sha256"), Some(hex(&Sha256::digest(&q.body)).as_str()));
                    s.parts.insert(n, q.body.clone());
                    Answer::json(200, json!({}))
                }
                ("POST", ["finir"]) => {
                    s.state = "assemblage".into();
                    Answer::json(202, json!({"etat": "assemblage"}))
                }
                ("DELETE", []) => {
                    s.state = "efface".into();
                    Answer::json(200, json!({}))
                }
                x => panic!("{x:?}"),
            }
        }
    }

    struct Bench {
        dir: PathBuf,
        file: PathBuf,
        ddd: Arc<Mutex<Ddd>>,
        server: Server,
        client: Client,
    }

    /// `before` répond avant DDD, pour couper ou refuser.
    fn bench(name: &str, before: impl Fn(&Seen, usize) -> Option<Answer> + Send + Sync + 'static) -> Bench {
        let dir = test_dir(name);
        let file = dir.join("Mon film secret.MKV");
        std::fs::write(&file, (0..5300u32).map(|i| (i * i / 7) as u8).collect::<Vec<_>>()).unwrap();
        let ddd: Arc<Mutex<Ddd>> = Default::default();
        let d = ddd.clone();
        let server = Server::start(move |q, i| before(q, i).unwrap_or_else(|| d.lock().unwrap().answer(q)));
        let client = Client::new(server.origin(), &dir, "0.6.0", None).unwrap();
        Bench { dir, file, ddd, server, client }
    }

    impl Bench {
        fn send(&self, t: &Renewing, p: &Progress) -> Result<Ready> {
            let link = Link { pause: Duration::from_millis(2), ..Link::new(&self.client, t) };
            let mut u = Uploader::new(&link, "1", &self.dir);
            u.second = Duration::from_millis(2);
            u.send(&self.file, Nature::Video, p)
        }
        fn puts(&self) -> Vec<String> {
            self.server.seen().iter().filter(|q| q.method == "PUT").map(|q| q.path.rsplit('/').next().unwrap().to_string()).collect()
        }
        fn received(&self, i: usize) -> bool {
            let d = self.ddd.lock().unwrap();
            d.sent[i].parts.values().flatten().copied().collect::<Vec<u8>>() == std::fs::read(&self.file).unwrap()
        }
        fn kept(&self) -> Vec<Entry> {
            Store { file: self.dir.join("envois.json") }.all()
        }
        fn end(self) {
            assert_eq!(std::fs::read_dir(self.dir.join("tmp")).unwrap().count(), 0, "aucun morceau ne reste");
            std::fs::remove_dir_all(self.dir).unwrap();
        }
    }

    #[test]
    fn a_file_is_sent_in_order_under_a_neutral_name() {
        let b = bench("envoi", |_, _| None);
        let p = Progress::default();
        let r = b.send(&tokens("vieux"), &p).unwrap();
        assert_eq!(r, Ready { envoi: "e_0".into(), duree_s: Some(1.5) });
        assert!(b.received(0) && p.fraction() == 1.0 && p.phase() == Phase::Checking);
        assert_eq!(b.puts(), ["0", "1", "2", "3", "4", "5"]);
        let seen = b.server.seen();
        let open = seen.iter().find(|q| q.method == "POST" && q.header("authorization") == Some("Bearer neuf")).unwrap();
        assert_eq!((open.json()["nom"].as_str(), open.json()["nature"].as_str()), (Some("video.mkv"), Some("video")));
        assert!(seen.iter().all(|q| !String::from_utf8_lossy(&q.body).contains("secret")));
        // Prêt, il sert encore sans rien renvoyer, jusqu'à son emploi.
        let n = seen.len();
        assert_eq!(b.send(&tokens("neuf"), &p).unwrap().envoi, "e_0");
        assert_eq!(b.server.seen().len(), n + 1);
        let t = tokens("neuf");
        Uploader::new(&Link::new(&b.client, &t), "1", &b.dir).used("e_0").unwrap();
        assert!(b.kept().is_empty());
        b.end();
    }

    #[test]
    fn a_cut_upload_goes_on_where_it_stopped() {
        // Le réseau tombe pour de bon au quatrième morceau, puis revient.
        let down = Arc::new(AtomicBool::new(true));
        let k = down.clone();
        let b = bench("envoi-coupe", move |q, _| (k.load(Relaxed) && q.path.ends_with("morceaux/3")).then(Answer::cut));
        let p = Progress::default();
        match b.send(&tokens("neuf"), &p) {
            Err(Error::Network { .. }) => {}
            r => panic!("{r:?}"),
        }
        assert_eq!(b.puts().iter().filter(|n| *n == "3").count(), 6, "cinq nouveaux essais");
        assert_eq!(b.kept().len(), 1);
        down.store(false, Relaxed);
        let before = b.puts().len();
        // Nouvelle fenêtre : seul ce qui manque part, sans relire tout le fichier.
        b.send(&tokens("neuf"), &p).unwrap();
        assert_eq!(b.puts()[before..], ["3", "4", "5"]);
        assert_eq!(b.server.seen().iter().filter(|q| q.method == "POST" && q.path.ends_with("envois")).count(), 1);
        assert!(b.received(0));
        b.end();
    }

    #[test]
    fn short_cuts_pass_unnoticed() {
        let b = bench("hoquet", |_, i| match i {
            0 | 3 => Some(Answer::cut()),
            5 => Some(Answer::bare(502, b"<html>")),
            7 => Some(Answer::refusal(429, "").with("Retry-After", "0")),
            _ => None,
        });
        b.send(&tokens("neuf"), &Progress::default()).unwrap();
        assert!(b.received(0));
        b.end();
    }

    #[test]
    fn a_lost_id_is_found_again() {
        let down = Arc::new(AtomicBool::new(true));
        let k = down.clone();
        let b = bench("perdu", move |q, _| (k.load(Relaxed) && q.path.ends_with("morceaux/2")).then(Answer::cut));
        assert!(b.send(&tokens("neuf"), &Progress::default()).is_err());
        std::fs::remove_file(b.dir.join("envois.json")).unwrap();
        down.store(false, Relaxed);
        let before = b.puts().len();
        assert_eq!(b.send(&tokens("neuf"), &Progress::default()).unwrap().envoi, "e_0");
        assert_eq!(b.puts()[before..], ["2", "3", "4", "5"]);
        // Perdu après `finir` : rien ne repart.
        let before = b.puts().len();
        for state in ["assemblage", "pret"] {
            std::fs::remove_file(b.dir.join("envois.json")).unwrap();
            b.ddd.lock().unwrap().sent[0].state = state.into();
            assert_eq!(b.send(&tokens("neuf"), &Progress::default()).unwrap().envoi, "e_0");
        }
        assert_eq!(b.puts().len(), before);
        b.end();
    }

    #[test]
    fn an_expired_upload_starts_again() {
        let b = bench("expire", |_, _| None);
        b.send(&tokens("neuf"), &Progress::default()).unwrap();
        // DDD l'a effacé : l'identifiant est oublié, un autre est ouvert.
        b.ddd.lock().unwrap().sent[0].id = "e_autre".into();
        b.ddd.lock().unwrap().sent[0].state = "efface".into();
        assert_eq!(b.send(&tokens("neuf"), &Progress::default()).unwrap().envoi, "e_1");
        assert!(b.received(1) && b.kept().len() == 1);
        // Consommé : c'est aussi un nouvel envoi.
        b.ddd.lock().unwrap().sent[1].state = "consomme".into();
        assert_eq!(b.send(&tokens("neuf"), &Progress::default()).unwrap().envoi, "e_2");
        // Perdu pendant l'envoi, sans cesse : on s'arrête.
        std::fs::write(&b.file, vec![1; 2500]).unwrap();
        b.ddd.lock().unwrap().lost = true;
        assert_eq!(b.send(&tokens("neuf"), &Progress::default()).unwrap_err().status(), 404);
        b.end();
    }

    #[test]
    fn a_changed_file_is_never_mixed() {
        let file: Arc<Mutex<Option<PathBuf>>> = Default::default();
        let k = file.clone();
        let b = bench("change", move |q, _| {
            if q.path.ends_with("morceaux/1") {
                if let Some(f) = k.lock().unwrap().take() {
                    std::fs::write(f, vec![9; 5300]).unwrap();
                }
            }
            None
        });
        *file.lock().unwrap() = Some(b.file.clone());
        assert!(matches!(b.send(&tokens("neuf"), &Progress::default()), Err(Error::Changed)));
        // Le nouveau contenu part dans un autre envoi.
        assert_eq!(b.send(&tokens("neuf"), &Progress::default()).unwrap().envoi, "e_1");
        assert!(b.received(1));
        b.end();
    }

    #[test]
    fn refusals_and_stops_come_back_whole() {
        let b = bench("refus-envoi", |q, _| match (q.method.as_str(), q.path.as_str()) {
            ("POST", "/api/v1/envois") => Some(Answer::refusal(507, "stockage_plein")),
            _ => None,
        });
        let e = b.send(&tokens("neuf"), &Progress::default()).unwrap_err();
        assert!(e.status() == 507 && e.code() == "stockage_plein" && b.kept().is_empty());
        b.end();

        // Morceau différent : l'envoi est abandonné, refait une fois, puis l'erreur est rendue.
        let b = bench("different", |q, _| q.path.ends_with("morceaux/1").then(|| Answer::refusal(409, "morceau_different")));
        let p = Progress::default();
        assert_eq!(b.send(&tokens("neuf"), &p).unwrap_err().code(), "morceau_different");
        assert!(b.ddd.lock().unwrap().sent.len() == 2 && b.ddd.lock().unwrap().sent.iter().all(|s| s.state == "efface"));
        assert!(b.kept().is_empty() && p.note().contains("incohérent"));
        b.end();
        // Le fichier avait bougé sans que sa date le dise : il repart à zéro.
        let file: Arc<Mutex<Option<PathBuf>>> = Default::default();
        let k = file.clone();
        let b = bench("bouge", move |q, _| {
            let f = q.path.ends_with("morceaux/1").then(|| k.lock().unwrap().take()).flatten()?;
            let date = std::fs::metadata(&f).unwrap().modified().unwrap();
            std::fs::write(&f, vec![3; 5300]).unwrap();
            File::options().write(true).open(f).unwrap().set_modified(date).unwrap();
            Some(Answer::refusal(409, "morceau_different"))
        });
        *file.lock().unwrap() = Some(b.file.clone());
        let p = Progress::default();
        assert_eq!(b.send(&tokens("neuf"), &p).unwrap().envoi, "e_1");
        assert!(b.received(1) && p.note().contains("a changé") && b.ddd.lock().unwrap().sent[0].state == "efface");
        b.end();

        let b = bench("invalide", |q, _| (q.method == "PUT").then(|| Answer::refusal(400, "morceau_invalide")));
        assert_eq!(b.send(&tokens("neuf"), &Progress::default()).unwrap_err().code(), "morceau_invalide");
        assert_eq!(b.puts().len(), 3, "deux nouveaux calculs, pas plus");
        b.end();

        let b = bench("mauvais", |q, _| (q.method == "GET").then(|| Answer::json(200, json!({"envoi": "e_0", "etat": "echoue", "taille_morceau": 9, "erreur": {"code": "format_refuse", "detail": "Format refusé."}}))));
        assert!(matches!(b.send(&tokens("neuf"), &Progress::default()), Err(Error::Rejected { code, detail }) if code == "format_refuse" && detail == "Format refusé."));
        assert!(b.kept().is_empty());
        b.end();

        let b = bench("etat", |q, _| (q.method == "GET").then(|| Answer::json(200, json!({"envoi": "e_0", "etat": "nouveau", "taille_morceau": 9}))));
        assert!(matches!(b.send(&tokens("neuf"), &Progress::default()), Err(Error::Unexpected(_))));
        b.end();

        let b = bench("arret", |q, _| q.path.ends_with("morceaux/2").then(|| Answer::late(5000)));
        let p = Progress::default();
        std::thread::scope(|s| {
            s.spawn(|| {
                while p.done.load(Relaxed) < 2000 || p.phase() != Phase::Sending {
                    std::thread::sleep(Duration::from_millis(5));
                }
                p.stop.store(true, Relaxed);
            });
            assert!(matches!(b.send(&tokens("neuf"), &p), Err(Error::Cancelled)));
        });
        assert_eq!(b.kept().len(), 1, "à reprendre");
        let t = tokens("neuf");
        Uploader::new(&Link::new(&b.client, &t), "1", &b.dir).abandon("e_0").unwrap();
        assert!(b.kept().is_empty() && b.ddd.lock().unwrap().sent[0].state == "efface");
        b.end();
    }

    #[test]
    fn accounts_and_sites_are_not_mixed() {
        let e = |site: &str, compte: &str, envoi: &str| Entry {
            site: site.into(), compte: compte.into(), envoi: envoi.into(), chemin: "f".into(), nature: Nature::Audio, taille: 1, date: 2, sha256: "s".into(), taille_morceau: 3,
        };
        let d = test_dir("comptes");
        let s = Store { file: d.join("envois.json") };
        for x in [e("a", "1", "e_1"), e("a", "2", "e_2"), e("b", "1", "e_1"), e("a", "1", "e_3")] {
            s.put(&x).unwrap();
        }
        assert_eq!(s.all(), [e("a", "2", "e_2"), e("b", "1", "e_1"), e("a", "1", "e_3")]);
        s.forget("b", "e_1").unwrap();
        assert_eq!(s.all().len(), 2);
        std::fs::write(&s.file, "abîmé").unwrap();
        assert!(s.all().is_empty());
        for bad in ["", "e_", "x_1", "e_../x", "e_a/b", "e_a?b"] {
            assert!(!valid_id(bad), "{bad}");
        }
        assert_eq!(Nature::Audio.name(Path::new("x.FLAC")), "audio.flac");
        assert_eq!(Nature::Video.name(Path::new("x.l'été")), "video.bin");
        std::fs::remove_dir_all(d).unwrap();
    }
}
