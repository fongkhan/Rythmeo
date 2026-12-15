//! Travaux du serveur sur un son : séparation, transcription, sons de voix.
//!
//! Les résultats se rangent dans le cache, par empreinte du média et par piste : le même travail ne se paie
//! pas deux fois. Un travail lancé se retrouve après la fermeture de Rythmeo (`travaux.json`).

use crate::api::Site;
use crate::asks::{self, Asks};
use crate::http::Request;
use crate::link::{Link, Phase, Progress};
use crate::upload::{self, Consumer, Nature, Prints, Uploader};
use crate::{lock, write_atomic, Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Separation,
    Transcription,
    SonsDeVoix,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Separation, Kind::Transcription, Kind::SonsDeVoix];
    pub fn code(self) -> &'static str {
        match self {
            Kind::Separation => "separation",
            Kind::Transcription => "transcription",
            Kind::SonsDeVoix => "sons_de_voix",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Kind::Separation => "Séparer la voix et le fond",
            Kind::Transcription => "Transcrire mot à mot",
            Kind::SonsDeVoix => "Trouver les rires et les souffles",
        }
    }
    /// Résultats gardés : nom sur DDD, nom dans le cache.
    fn results(self, lang: &str) -> Vec<(&'static str, String)> {
        match self {
            Kind::Separation => vec![("voix.flac", "voix.flac".into()), ("fond.flac", "fond.flac".into())],
            Kind::Transcription => vec![("transcription.json", format!("transcription-{}.json", if lang.is_empty() { "auto" } else { lang }))],
            Kind::SonsDeVoix => vec![("sons.json", "sons.json".into())],
        }
    }
}

// ---- Types ---------------------------------------------------------------

/// Ce que DDD dit d'un type de travail.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub kind: Kind,
    pub available: bool,
    /// Le moteur de moindre qualité.
    pub fallback: bool,
    pub max_s: f64,
    /// Secondes de calcul par seconde d'audio.
    pub cost: f64,
    /// Poids d'une minute dans le quota.
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Offers {
    pub kinds: Vec<Offer>,
    /// Minutes pondérées qui restent au compte, et leur plafond.
    pub minutes: Option<(f64, f64)>,
}

pub fn offers(link: &Link, p: &Progress) -> Result<Offers> {
    let v = link.call(p, &|| Request::new("GET", "/travaux/types"))?.json()?;
    let types = v["types"].as_array().ok_or_else(|| Error::unexpected("types de travaux"))?;
    let kinds = types.iter().filter_map(|t| {
        // L'analyse d'une prise, synchrone, n'est pas un travail.
        let kind = Kind::ALL.into_iter().find(|k| t["type"] == k.code())?;
        Some(Offer {
            kind, available: t["disponible"] == true, fallback: t["moteur"] == "repli", max_s: t["duree_max_s"].as_f64().unwrap_or(f64::MAX),
            cost: t["cout"].as_f64().unwrap_or(0.0), weight: t["coefficient"].as_f64().unwrap_or(1.0),
        })
    }).collect();
    Ok(Offers { kinds, minutes: v["minutes_restantes"].as_f64().zip(v["minutes_plafond"].as_f64()) })
}

// ---- Un travail ------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Etat {
    EnFile,
    EnCours,
    Fini,
    Echoue,
    Annule,
}

#[derive(Debug, Clone)]
pub struct Work {
    pub id: String,
    pub kind: String,
    pub etat: Etat,
    /// Date de lancement, telle que DDD l'écrit.
    pub made: String,
    progress: f64,
    position: u64,
    estimate: u64,
    error: (String, String),
    /// Nom, taille, empreinte.
    results: Vec<(String, u64, String)>,
    fallback: bool,
}

fn valid_id(s: &str) -> bool {
    s.strip_prefix("t_").is_some_and(|r| (1..=128).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
}

impl Work {
    fn new(v: &Value, known: &str) -> Result<Work> {
        let id = v["travail"].as_str().unwrap_or(known);
        Ok(Work {
            id: Some(id).filter(|s| valid_id(s)).ok_or_else(|| Error::unexpected("identifiant d'un travail"))?.into(),
            kind: v["type"].as_str().unwrap_or("").into(),
            etat: match v["etat"].as_str() {
                Some("en_file") => Etat::EnFile,
                Some("en_cours") => Etat::EnCours,
                Some("fini") => Etat::Fini,
                Some("echoue") => Etat::Echoue,
                Some("annule") => Etat::Annule,
                _ => return Err(Error::unexpected("état d'un travail")),
            },
            made: crate::error::plain(&v["cree_le"]).chars().take(40).collect(),
            progress: v["progression"].as_f64().unwrap_or(0.0),
            position: v["position"].as_u64().unwrap_or(0),
            estimate: v["estimation_s"].as_f64().unwrap_or(0.0).max(0.0) as u64,
            error: (v["erreur"]["code"].as_str().unwrap_or("").into(), crate::error::plain(&v["erreur"]["detail"])),
            results: v["resultats"].as_array().into_iter().flatten().filter_map(|r| Some((r["nom"].as_str()?.to_string(), r["taille"].as_u64()?, r["sha256"].as_str().unwrap_or("").to_ascii_lowercase()))).collect(),
            fallback: v["moteur"] == "repli",
        })
    }
}

/// Travaux du compte gardés sur DDD.
pub fn list(link: &Link, p: &Progress) -> Result<Vec<Work>> {
    let v = link.call(p, &|| Request::new("GET", "/travaux"))?.json()?;
    v.as_array().ok_or_else(|| Error::unexpected("liste des travaux"))?.iter().map(|w| Work::new(w, "")).collect()
}

/// Un travail, tel que DDD le décrit.
pub fn get(link: &Link, p: &Progress, id: &str) -> Result<Work> {
    Work::new(&link.call(p, &|| Request::new("GET", format!("/travaux/{id}")))?.json()?, id)
}

/// Annule un travail, ou efface ses résultats de DDD.
pub fn delete(link: &Link, p: &Progress, id: &str) -> Result<()> {
    match link.call(p, &|| Request::new("DELETE", format!("/travaux/{id}"))) {
        Err(e) if e.status() != 404 => Err(e),
        _ => Ok(()),
    }
}

// ---- Cache ---------------------------------------------------------------

/// Travail lancé, à suivre jusqu'au bout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub compte: String,
    pub travail: String,
    pub kind: Kind,
    pub langue: String,
    /// Dossier des résultats, sous celui du site.
    dossier: String,
    pub origine_s: f64,
}

/// Séparation finie, que d'autres travaux peuvent reprendre sans renvoyer le son.
#[derive(Serialize, Deserialize)]
struct Separated {
    compte: String,
    travail: String,
    fini: u64,
    origine_s: f64,
    repli: bool,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn registry(site: &Site) -> PathBuf {
    site.dir().join("travaux.json")
}

fn all(site: &Site) -> Vec<Pending> {
    std::fs::read(registry(site)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn change(site: &Site, f: impl FnOnce(&mut Vec<Pending>)) -> Result<()> {
    let _lock = lock(&registry(site).with_extension("verrou"))?;
    let mut v = all(site);
    f(&mut v);
    let b = serde_json::to_vec_pretty(&v).map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(write_atomic(&registry(site), &b)?)
}

/// Travaux lancés par ce compte et pas encore rapportés.
pub fn pending(site: &Site, account: &str) -> Vec<Pending> {
    all(site).into_iter().filter(|w| w.compte == account && valid_id(&w.travail)).collect()
}

/// Dossier des résultats d'une piste d'un média, si son empreinte est connue.
pub fn folder(site_dir: &Path, cache: &Path, media: &Path, track: usize) -> Option<PathBuf> {
    Some(site_dir.join(Prints::new(cache).known(media)?).join(format!("piste{track}")))
}

/// Résultats déjà là, lisibles.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Found {
    /// Voix, fond, et secondes rognées du son de la vidéo.
    pub stems: Option<(PathBuf, PathBuf, f64)>,
    pub fallback: bool,
    /// Langue demandée (vide : devinée) et fichier.
    pub transcripts: Vec<(String, PathBuf)>,
    pub sounds: Option<PathBuf>,
}

impl Found {
    pub fn read(dir: &Path) -> Found {
        let mut f = Found::default();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(l) = name.strip_prefix("transcription-").and_then(|s| s.strip_suffix(".json")) {
                f.transcripts.push((if l == "auto" { String::new() } else { l.into() }, e.path()));
            }
        }
        f.transcripts.sort();
        f.sounds = Some(dir.join("sons.json")).filter(|p| p.is_file());
        let (voice, rest) = (dir.join("voix.flac"), dir.join("fond.flac"));
        if let Some(s) = separated(dir).filter(|_| voice.is_file() && rest.is_file()) {
            f.stems = Some((voice, rest, s.origine_s));
            f.fallback = s.repli;
        }
        f
    }
}

fn separated(dir: &Path) -> Option<Separated> {
    serde_json::from_slice(&std::fs::read(dir.join("separation.json")).ok()?).ok()
}

// ---- Lancer et suivre ------------------------------------------------------

/// Prépare le son à envoyer dans un fichier : d'une voix déjà séparée, ou du média.
pub type Extract<'a> = &'a (dyn Fn(Option<&Path>, &Path, &Progress) -> Result<()> + Sync);

pub struct Order<'a> {
    pub kind: Kind,
    pub media: &'a Path,
    pub track: usize,
    /// Code de langue, ou vide pour la laisser deviner.
    pub langue: &'a str,
    /// Secondes rognées au début du son.
    pub origine_s: f64,
    pub extract: Extract<'a>,
}

/// Attentes, raccourcies par les essais.
#[derive(Clone, Copy)]
pub struct Pace {
    pub pause: Duration,
    pub poll: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Pace { pause: Duration::from_secs(2), poll: Duration::from_secs(5) }
    }
}

/// Fait un travail, ou rend aussitôt ce qui est déjà là.
pub fn run(site: &Site, account: &str, o: &Order, p: &Progress, cancel: &AtomicBool, pace: Pace) -> Result<()> {
    let sha = Prints::new(&site.cache).of(o.media, p)?;
    let dossier = format!("{sha}/piste{}", o.track);
    let dir = site.dir().join(&sha).join(format!("piste{}", o.track));
    std::fs::create_dir_all(&dir)?;
    if o.kind.results(o.langue).iter().all(|r| dir.join(&r.1).is_file()) {
        return Ok(());
    }
    let known = pending(site, account).into_iter().find(|w| w.kind == o.kind && w.dossier == dossier && w.langue == o.langue);
    let w = match known {
        Some(w) => w,
        None => {
            let link = Link { pause: pace.pause, ..site.link() };
            let asks = Asks::new(&link, account, &site.cache);
            // Ce que le travail veut obtenir : une réponse perdue se retrouve par là, même après une fermeture.
            let quoi = format!("travail {} {dossier} {}", o.kind.code(), o.langue);
            let travail = match resume(&link, &asks, p, &quoi)? {
                Some(t) => t,
                None => launch(site, account, o, &dir, &link, &asks, &quoi, p)?,
            };
            let w = Pending { compte: account.into(), travail, kind: o.kind, langue: o.langue.into(), dossier, origine_s: o.origine_s };
            change(site, |v| v.push(w.clone()))?;
            asks.done(&quoi)?;
            w
        }
    };
    follow(site, &w, p, cancel, pace)
}

/// Reprend un lancement dont la réponse s'était perdue, s'il y en a un.
fn resume(link: &Link, asks: &Asks, p: &Progress, quoi: &str) -> Result<Option<String>> {
    let Some(body) = asks.unanswered(quoi) else { return Ok(None) };
    match ask(link, asks, p, quoi, &body) {
        // La clé ne vaut que 24 h : l'envoi, lui, dit ce qu'il est devenu.
        Err(e) if asks::refused(&e) => Ok(match upload::consumer(link, p, body["source"]["envoi"].as_str().unwrap_or(""))? {
            Some(Consumer::Work(t)) if valid_id(&t) => Some(t),
            _ => None,
        }),
        r => r.map(Some),
    }
}

#[allow(clippy::too_many_arguments)]
fn launch(site: &Site, account: &str, o: &Order, dir: &Path, link: &Link, asks: &Asks, quoi: &str, p: &Progress) -> Result<String> {
    let voice = if o.kind == Kind::Separation { None } else { separated(dir).filter(|_| dir.join("voix.flac").is_file()) };
    // La voix séparée est encore sur DDD, 72 h après la séparation : rien à renvoyer.
    if let Some(s) = voice.as_ref().filter(|s| s.compte == account && s.origine_s == o.origine_s && now() < s.fini + 70 * 3600) {
        match ask(link, asks, p, quoi, &body(o, json!({"travail": s.travail, "piste": "voix"}))) {
            Err(e) if matches!(e.status(), 404 | 409 | 422) && !matches!(e.code(), "travail_en_cours" | asks::RUNNING) => {}
            r => return r,
        }
    }
    let from = voice.filter(|s| s.origine_s == o.origine_s).map(|_| dir.join("voix.flac"));
    let file = dir.join(format!("envoi-{}.flac", o.kind.code()));
    if !file.is_file() {
        p.begin(Phase::Extracting, 0);
        let part = file.with_extension("part");
        (o.extract)(from.as_deref(), &part, p).inspect_err(|_| {
            let _ = std::fs::remove_file(&part);
        })?;
        std::fs::rename(&part, &file)?;
    }
    let up = Uploader::new(link, account, &site.cache);
    let ready = up.send(&file, Nature::Audio, p).inspect_err(|e| {
        if !matches!(e, Error::Cancelled | Error::Network { .. }) {
            let _ = std::fs::remove_file(&file);
        }
    })?;
    let id = match ask(link, asks, p, quoi, &body(o, json!({"envoi": ready.envoi}))) {
        // Un autre travail a pris l'envoi entre-temps : on en ouvre un autre, une fois.
        Err(e) if e.code() == "envoi_inutilisable" => {
            up.used(&ready.envoi)?;
            let again = up.send(&file, Nature::Audio, p)?;
            let id = ask(link, asks, p, quoi, &body(o, json!({"envoi": again.envoi})))?;
            up.used(&again.envoi)?;
            id
        }
        r => {
            let id = r?;
            up.used(&ready.envoi)?;
            id
        }
    };
    let _ = std::fs::remove_file(&file);
    Ok(id)
}

fn body(o: &Order, source: Value) -> Value {
    let mut options = json!({});
    match o.kind {
        Kind::Separation => options["qualite"] = json!("normale"),
        _ => options["origine_s"] = json!(o.origine_s),
    }
    if o.kind == Kind::Transcription && !o.langue.is_empty() {
        options["langue"] = json!(o.langue);
    }
    json!({"type": o.kind.code(), "source": source, "options": options})
}

fn ask(link: &Link, asks: &Asks, p: &Progress, quoi: &str, body: &Value) -> Result<String> {
    p.set(Phase::Creating);
    Ok(Work::new(&asks.post(link, p, quoi, "/travaux", body)?.json()?, "")?.id)
}

/// Suit un travail jusqu'au bout et range ses résultats.
pub fn follow(site: &Site, w: &Pending, p: &Progress, cancel: &AtomicBool, pace: Pace) -> Result<()> {
    let link = Link { pause: pace.pause, ..site.link() };
    let path = format!("/travaux/{}", w.travail);
    let forget = || change(site, |v| v.retain(|o| o.travail != w.travail));
    let mut asked = false;
    // DDD a refusé l'annulation : le travail ira au bout, et on le suit comme avant.
    let mut refused = false;
    p.begin(Phase::Queued, 1000);
    loop {
        if cancel.load(Relaxed) && !asked {
            asked = true;
            p.set(Phase::Cancelling);
            // Même si la fenêtre se ferme : l'annulation doit partir.
            match delete(&link, &Progress::default(), &w.travail) {
                Err(e) if e.code() == "annulations_epuisees" => refused = true,
                r => r?,
            }
        }
        let stopping = asked && !refused;
        let refusal = if refused { "DDD n'accepte plus d'annulation pour l'instant : le traitement ira au bout. " } else { "" };
        let r = match link.call(p, &|| Request::new("GET", path.clone())) {
            Err(e) if e.status() == 404 => {
                forget()?;
                return Err(if asked { Error::Cancelled } else { e });
            }
            // Interrompu par la demande d'annulation elle-même.
            Err(Error::Cancelled) if cancel.load(Relaxed) && !asked => continue,
            r => r?,
        };
        let x = Work::new(&r.json()?, &w.travail)?;
        match x.etat {
            Etat::EnFile if !stopping => {
                p.set(Phase::Queued);
                p.set_note(refusal.to_string() + &match (x.position, x.estimate) {
                    (0, 0) => String::new(),
                    (0, s) => format!("environ {}", minutes(s)),
                    (n, 0) => format!("place {n}"),
                    (n, s) => format!("place {n}, environ {}", minutes(s)),
                });
            }
            Etat::EnCours if !stopping => {
                p.set(Phase::Working);
                p.done.store((x.progress.clamp(0.0, 1.0) * 1000.0) as u64, Relaxed);
                p.set_note(refusal.to_string() + &if x.estimate > 0 { format!("encore {}", minutes(x.estimate)) } else { String::new() });
            }
            Etat::EnFile | Etat::EnCours => {}
            Etat::Annule => {
                forget()?;
                return Err(Error::Cancelled);
            }
            Etat::Echoue => {
                forget()?;
                let (code, detail) = x.error;
                let detail = if detail.is_empty() { format!("Le traitement a échoué sur DDD ({code}).") } else { detail };
                return Err(Error::Rejected { code, detail });
            }
            Etat::Fini => {
                p.set_note("");
                collect(site, &link, w, &x, p)?;
                return forget();
            }
        }
        let retry = r.header("Retry-After").and_then(crate::error::delay).map_or(pace.poll, |s| pace.poll.max(Duration::from_secs(s.min(600))));
        // L'annulation n'attend pas la prochaine question.
        let mut left = retry;
        while left > Duration::ZERO && !(cancel.load(Relaxed) && !asked) {
            let d = left.min(Duration::from_millis(100));
            p.sleep(d).or_else(|e| if cancel.load(Relaxed) && !asked { Ok(()) } else { Err(e) })?;
            left -= d;
        }
    }
}

fn collect(site: &Site, link: &Link, w: &Pending, x: &Work, p: &Progress) -> Result<()> {
    let dir = w.dossier.split('/').fold(site.dir(), |d, s| d.join(s));
    std::fs::create_dir_all(&dir)?;
    for (name, local) in w.kind.results(&w.langue) {
        let (_, size, sha) = x.results.iter().find(|r| r.0 == name).ok_or_else(|| Error::unexpected("un résultat manque"))?;
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::unexpected("empreinte d'un résultat"));
        }
        p.begin(Phase::Downloading, *size);
        link.download(p, &format!("/travaux/{}/resultats/{name}", w.travail), &dir.join(local), *size, sha)?;
    }
    if w.kind == Kind::Separation {
        let s = Separated { compte: w.compte.clone(), travail: w.travail.clone(), fini: now(), origine_s: w.origine_s, repli: x.fallback };
        write_atomic(&dir.join("separation.json"), &serde_json::to_vec(&s).map_err(|e| Error::Invalid(e.to_string()))?)?;
    }
    Ok(())
}

pub fn minutes(s: u64) -> String {
    match s {
        0..=89 => format!("{s} s"),
        90..=5399 => format!("{} min", s.div_ceil(60)),
        _ => format!("{} h {:02}", s / 3600, s % 3600 / 60),
    }
}

// ---- Résultats -----------------------------------------------------------

/// Passage rendu par un travail, en secondes depuis la première image du film.
#[derive(Debug, Clone, PartialEq)]
pub struct Passage {
    pub from: f64,
    pub to: f64,
    pub text: String,
    /// Rire ou souffle.
    pub reaction: bool,
}

/// Lit une transcription ou des sons. `trim` : retard de l'image sur le son du fichier lu ; sans lui, le film est déjà rogné.
pub fn passages(file: &Path, trim: Option<f64>) -> Result<Vec<Passage>> {
    let v: Value = serde_json::from_slice(&std::fs::read(file)?).map_err(|_| Error::unexpected("résultat illisible"))?;
    // Les bornes partent du son envoyé, rogné de `origine_s`.
    let shift = v["origine_s"].as_f64().zip(trim).map_or(0.0, |(o, t)| o - t);
    let spot = |x: &Value| Some((x["debut"].as_f64()? + shift, x["fin"].as_f64()? + shift)).filter(|(a, b)| a.is_finite() && b.is_finite() && a < b && *b > 0.0);
    let mut out = Vec::new();
    for s in v["segments"].as_array().into_iter().flatten() {
        if let Some((from, to)) = spot(s) {
            let text = s["texte"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
            out.push(Passage { from: from.max(0.0), to, text, reaction: false });
        }
    }
    for s in v["sons"].as_array().into_iter().flatten() {
        let text = match s["type"].as_str() {
            Some("rire") => "(rire)",
            Some("souffle") => "hhh",
            _ => continue,
        };
        if let Some((from, to)) = spot(s) {
            out.push(Passage { from: from.max(0.0), to, text: text.into(), reaction: true });
        }
    }
    out.retain(|p| !p.text.is_empty());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{Answer, Ddd, Server};
    use crate::session::{Account, Fresh};
    use crate::vault::Memory;
    use crate::{test_dir, Secret};
    use std::sync::{Arc, Mutex};

    const QUICK: Pace = Pace { pause: Duration::from_millis(2), poll: Duration::from_millis(5) };

    struct Bench {
        dir: PathBuf,
        media: PathBuf,
        ddd: Arc<Mutex<Ddd>>,
        server: Server,
        site: Site,
    }

    fn site(server: &Server, dir: &Path) -> Site {
        let site = Site::open(server.origin(), dir, "0.6.0", None, Box::new(Memory::default())).unwrap();
        site.session.open(Fresh { access: Secret::new(crate::fake::ACCESS), refresh: Secret::new("ddda_x"), expires_in: 3600 }, Account { id: "7".into(), username: "alba".into() }).unwrap();
        site
    }

    fn bench(name: &str, before: impl Fn(&crate::fake::Seen, usize) -> Option<Answer> + Send + Sync + 'static) -> Bench {
        let dir = test_dir(name);
        let media = dir.join("film.mkv");
        std::fs::write(&media, "film").unwrap();
        let ddd = Arc::new(Mutex::new(Ddd::default()));
        let d = ddd.clone();
        let server = Server::start(move |q, i| before(q, i).unwrap_or_else(|| d.lock().unwrap().answer(q)));
        let site = site(&server, &dir);
        Bench { dir, media, ddd, server, site }
    }

    impl Bench {
        fn run(&self, kind: Kind, p: &Progress, cancel: &AtomicBool) -> Result<Vec<Option<PathBuf>>> {
            let used = Mutex::new(Vec::new());
            let extract = |voice: Option<&Path>, out: &Path, _: &Progress| {
                used.lock().unwrap().push(voice.map(Path::to_path_buf));
                Ok(std::fs::write(out, vec![7u8; 9000])?)
            };
            run(&self.site, "7", &Order { kind, media: &self.media, track: 1, langue: "", origine_s: 0.08, extract: &extract }, p, cancel, QUICK)?;
            Ok(used.into_inner().unwrap())
        }
        fn found(&self) -> Found {
            Found::read(&folder(&self.site.dir(), &self.dir, &self.media, 1).unwrap())
        }
        fn count(&self, method: &str, path: &str) -> usize {
            self.server.seen().iter().filter(|q| q.method == method && q.path == format!("/api/v1{path}")).count()
        }
        fn end(self) {
            std::fs::remove_dir_all(self.dir).unwrap();
        }
    }

    #[test]
    fn works_are_done_kept_and_chained() {
        let b = bench("travaux", |_, _| None);
        let (p, no) = (Progress::default(), AtomicBool::new(false));
        assert_eq!(b.run(Kind::Separation, &p, &no).unwrap(), [None]);
        let f = b.found();
        let (voice, rest, trim) = f.stems.clone().unwrap();
        assert!(trim == 0.08 && std::fs::read(voice).unwrap() == crate::fake::VOICE && std::fs::read(rest).unwrap() == crate::fake::REST);
        assert!(pending(&b.site, "7").is_empty());
        // Deux fois le même travail : rien ne part.
        let n = b.server.seen().len();
        assert!(b.run(Kind::Separation, &p, &no).unwrap().is_empty());
        assert_eq!(b.server.seen().len(), n);
        // La voix séparée sert sans être renvoyée.
        assert!(b.run(Kind::Transcription, &p, &no).unwrap().is_empty());
        assert!(b.run(Kind::SonsDeVoix, &p, &no).unwrap().is_empty());
        assert_eq!(b.count("POST", "/envois"), 1);
        let launched: Vec<Value> = b.server.seen().iter().filter(|q| q.method == "POST" && q.path == "/api/v1/travaux").map(|q| q.json()).collect();
        assert_eq!(launched[0]["options"], json!({"qualite": "normale"}));
        assert!(launched[1]["source"]["piste"] == "voix" && launched[1]["options"] == json!({"origine_s": 0.08}), "{}", launched[1]);
        let f = b.found();
        let lines = passages(&f.transcripts[0].1, Some(0.08)).unwrap();
        assert_eq!(lines[0], Passage { from: 1.0, to: 2.5, text: "Tu entends ce bruit ?".into(), reaction: false });
        let sounds = passages(f.sounds.as_ref().unwrap(), Some(0.0)).unwrap();
        assert_eq!(sounds.iter().map(|s| (s.text.as_str(), s.reaction)).collect::<Vec<_>>(), [("(rire)", true), ("hhh", true)]);
        assert!((sounds[0].from - 4.08).abs() < 1e-9, "recalé d'après `origine_s`");
        b.end();
    }

    #[test]
    fn without_the_voice_on_ddd_the_local_one_is_sent() {
        let b = bench("voix-locale", |_, _| None);
        let (p, no) = (Progress::default(), AtomicBool::new(false));
        b.run(Kind::Separation, &p, &no).unwrap();
        // Effacée de DDD.
        b.ddd.lock().unwrap().works.clear();
        let used = b.run(Kind::SonsDeVoix, &p, &no).unwrap();
        assert!(used.len() == 1 && used[0].as_ref().is_some_and(|f| f.ends_with("voix.flac")));
        b.end();
    }

    #[test]
    fn a_launched_work_is_found_again() {
        // La réponse au lancement se perd, puis Rythmeo se ferme pendant le travail.
        let b = bench("retrouve", |_, _| None);
        b.ddd.lock().unwrap().lose = vec!["/travaux"];
        b.ddd.lock().unwrap().slow = true;
        let p = Progress::default();
        std::thread::scope(|s| {
            s.spawn(|| {
                while p.phase() != Phase::Working {
                    std::thread::sleep(Duration::from_millis(2));
                }
                p.stop.store(true, Relaxed);
            });
            assert!(matches!(b.run(Kind::Separation, &p, &AtomicBool::new(false)), Err(Error::Cancelled)));
        });
        assert!(b.count("POST", "/travaux") == 2 && b.ddd.lock().unwrap().works.len() == 1 && pending(&b.site, "7").len() == 1 && pending(&b.site, "8").is_empty());
        b.ddd.lock().unwrap().slow = false;
        let w = pending(&b.site, "7").remove(0);
        follow(&b.site, &w, &Progress::default(), &AtomicBool::new(false), QUICK).unwrap();
        assert!(b.found().stems.is_some() && b.ddd.lock().unwrap().works.len() == 1 && b.count("DELETE", &format!("/travaux/{}", w.travail)) == 0);
        b.end();
    }

    #[test]
    fn a_lost_launch_is_paid_once() {
        for (name, forget) in [("lancement", false), ("lancement-oublie", true)] {
            let b = bench(name, |_, _| None);
            let no = AtomicBool::new(false);
            b.ddd.lock().unwrap().lose = vec!["/travaux"; 6];
            assert!(matches!(b.run(Kind::Separation, &Progress::default(), &no), Err(Error::Network { .. })));
            assert!(pending(&b.site, "7").is_empty() && b.ddd.lock().unwrap().works.len() == 1);
            if forget {
                // Plus de 24 h après : l'envoi consommé dit à quel travail il a servi.
                b.ddd.lock().unwrap().forget_keys();
            }
            assert!(b.run(Kind::Separation, &Progress::default(), &no).unwrap().is_empty(), "le son n'est ni extrait ni renvoyé");
            assert!(b.ddd.lock().unwrap().works.len() == 1 && b.count("POST", "/envois") == 1 && b.found().stems.is_some());
            assert_eq!(std::fs::read_to_string(b.dir.join("demandes.json")).unwrap().trim(), "[]");
            b.end();
        }
        // Places prises : le refus revient, et rien n'est relancé tout seul.
        let b = bench("places", |_, _| None);
        b.ddd.lock().unwrap().crowded = true;
        let no = AtomicBool::new(false);
        assert_eq!(b.run(Kind::Separation, &Progress::default(), &no).unwrap_err().code(), "travail_en_cours");
        assert_eq!(b.count("POST", "/travaux"), 1);
        b.ddd.lock().unwrap().crowded = false;
        b.run(Kind::Separation, &Progress::default(), &no).unwrap();
        assert_eq!(b.count("POST", "/envois"), 1);
        b.end();
    }

    #[test]
    fn a_damaged_result_is_never_kept() {
        // Un relais abîme le premier octet : une fois, puis toujours.
        for (name, bad, ok) in [("abime", 1, true), ("abime-toujours", 99, false)] {
            let left = Mutex::new(bad);
            let b = bench(name, move |q, _| {
                let mut n = left.lock().unwrap();
                (q.path.ends_with("voix.flac") && *n > 0).then(|| {
                    *n -= 1;
                    Answer::raw(200, &[b"X", &crate::fake::VOICE[1..]].concat()).with(crate::http::HEADER, "1")
                })
            });
            let r = b.run(Kind::Separation, &Progress::default(), &AtomicBool::new(false));
            assert_eq!(r.is_ok(), ok, "{r:?}");
            assert_eq!(b.found().stems.is_some(), ok);
            if !ok {
                assert!(matches!(r, Err(Error::Unexpected(_))) && !folder(&b.site.dir(), &b.dir, &b.media, 1).unwrap().join("voix.flac").exists());
            }
            b.end();
        }
        // Reprise : la suite est demandée pour ce fichier-là, sinon il revient en entier.
        let b = bench("suite-travail", |_, _| None);
        b.run(Kind::Separation, &Progress::default(), &AtomicBool::new(false)).unwrap();
        let w = list(&b.site.link(), &Progress::default()).unwrap().remove(0);
        assert!(w.made.starts_with("2026-12-01"));
        let (path, out) = (format!("/travaux/{}/resultats/voix.flac", w.id), b.dir.join("x.flac"));
        let sum = crate::upload::hash(&mut std::fs::File::open(b.found().stems.unwrap().0).unwrap(), &Progress::default()).unwrap();
        for start in [&crate::fake::VOICE[..5], b"fLaX-"] {
            std::fs::write(out.with_extension("part"), start).unwrap();
            b.site.link().download(&Progress::default(), &path, &out, crate::fake::VOICE.len() as u64, &sum).unwrap();
            assert_eq!(std::fs::read(&out).unwrap(), crate::fake::VOICE);
        }
        assert!(b.server.seen().iter().filter(|q| q.header("range").is_some()).all(|q| q.header("if-range") == Some(&format!("\"{sum}\""))));
        b.end();
    }

    #[test]
    fn a_work_is_cancelled_or_fails() {
        let b = bench("annule", |_, _| None);
        b.ddd.lock().unwrap().slow = true;
        let (p, cancel) = (Progress::default(), AtomicBool::new(false));
        std::thread::scope(|s| {
            s.spawn(|| {
                while p.phase() != Phase::Working {
                    std::thread::sleep(Duration::from_millis(2));
                }
                cancel.store(true, Relaxed);
                p.stop.store(true, Relaxed);
            });
            assert!(matches!(b.run(Kind::Separation, &p, &cancel), Err(Error::Cancelled)));
        });
        assert_eq!(b.server.seen().iter().filter(|q| q.method == "DELETE").count(), 1, "l'annulation part même à la fermeture");
        b.ddd.lock().unwrap().slow = false;
        b.ddd.lock().unwrap().fail = Some("moteur_indisponible");
        let p = Progress::default();
        // Le travail annulé est retrouvé, puis oublié ; le suivant échoue.
        assert!(matches!(b.run(Kind::Separation, &p, &AtomicBool::new(false)), Err(Error::Cancelled)));
        assert!(matches!(b.run(Kind::Separation, &p, &AtomicBool::new(false)), Err(Error::Rejected { code, .. }) if code == "moteur_indisponible"));
        assert!(pending(&b.site, "7").is_empty() && b.found() == Found::default());
        b.end();
    }

    #[test]
    fn a_refused_cancel_lets_the_work_finish() {
        let b = bench("annulation-refusee", |_, _| None);
        // Lent : le travail attend l'annulation, même sur une machine lente, puis finit une fois refusée.
        {
            let mut d = b.ddd.lock().unwrap();
            (d.no_cancel, d.slow) = (true, true);
        }
        let (p, cancel) = (Progress::default(), AtomicBool::new(false));
        std::thread::scope(|s| {
            s.spawn(|| {
                while p.phase() != Phase::Working {
                    std::thread::sleep(Duration::from_millis(2));
                }
                cancel.store(true, Relaxed);
            });
            b.run(Kind::Separation, &p, &cancel).unwrap();
        });
        assert_eq!(b.count("DELETE", "/travaux/t_0"), 1, "une seule demande d'annulation");
        assert!(b.found().stems.is_some(), "le travail est allé au bout, et ses résultats sont là");
        b.end();
    }

    #[test]
    fn an_audio_send_taken_by_another_work_is_sent_again_once() {
        let b = bench("envoi-pris", |_, _| None);
        b.ddd.lock().unwrap().taken = 1;
        b.run(Kind::Separation, &Progress::default(), &AtomicBool::new(false)).unwrap();
        assert_eq!((b.count("POST", "/envois"), b.count("POST", "/travaux")), (2, 2));
        let b2 = bench("envoi-pris-deux-fois", |_, _| None);
        b2.ddd.lock().unwrap().taken = 2;
        assert_eq!(b2.run(Kind::Separation, &Progress::default(), &AtomicBool::new(false)).unwrap_err().code(), "envoi_inutilisable", "une fois seulement");
        b.end();
        b2.end();
    }

    #[test]
    fn the_fake_describes_a_work_as_the_contract_says() {
        let b = bench("forme", |_, _| None);
        b.ddd.lock().unwrap().slow = true;
        let (p, cancel) = (Progress::default(), AtomicBool::new(false));
        std::thread::scope(|s| {
            s.spawn(|| {
                while p.phase() != Phase::Working {
                    std::thread::sleep(Duration::from_millis(2));
                }
                cancel.store(true, Relaxed);
            });
            let _ = b.run(Kind::Separation, &p, &cancel);
        });
        let link = b.site.link();
        let w = get(&link, &Progress::default(), "t_0").unwrap();
        assert_eq!(w.etat, Etat::Annule);
        b.ddd.lock().unwrap().slow = false;
        b.run(Kind::Separation, &Progress::default(), &AtomicBool::new(false)).unwrap();
        let d = b.ddd.lock().unwrap();
        let v = Ddd::work_json(d.works.last().unwrap(), &d.results(d.works.last().unwrap()), None);
        assert!(v["etat"] == "fini" && v["position"].is_null() && v["estimation_s"].is_null() && v.get("erreur").is_none(), "{v}");
        assert!(v["resultats"].as_array().unwrap().iter().all(|r| r["type"] == "audio/flac"), "{v}");
        drop(d);
        b.end();
    }

    #[test]
    fn refusals_come_back_and_full_queues_are_waited() {
        let b = bench("refus-travail", |q, _| (q.method == "POST" && q.path == "/api/v1/travaux").then(|| Answer::refusal(503, "taches_indisponibles")));
        assert_eq!(b.run(Kind::Separation, &Progress::default(), &AtomicBool::new(false)).unwrap_err().code(), "taches_indisponibles");
        b.end();
        let full = Mutex::new(2);
        let b = bench("file-pleine", move |q, _| {
            let mut n = full.lock().unwrap();
            (q.method == "POST" && q.path == "/api/v1/travaux" && *n > 0).then(|| {
                *n -= 1;
                Answer::refusal(503, "file_pleine").with("Retry-After", "0")
            })
        });
        b.run(Kind::Separation, &Progress::default(), &AtomicBool::new(false)).unwrap();
        assert!(b.count("POST", "/travaux") == 3);
        let keys: std::collections::HashSet<String> = b.server.seen().iter().filter(|q| q.method == "POST" && q.path == "/api/v1/travaux").map(|q| q.header("idempotency-key").unwrap().into()).collect();
        assert_eq!(keys.len(), 1, "un refus laisse la clé libre");
        let o = offers(&b.site.link(), &Progress::default()).unwrap();
        assert!(o.kinds.len() == 3 && o.minutes == Some((250.0, 300.0)) && o.kinds[0].max_s == 3600.0 && !o.kinds[0].fallback);
        assert_eq!(list(&b.site.link(), &Progress::default()).unwrap().len(), 1);
        b.end();
    }

    #[test]
    fn odd_results_are_left_out() {
        let d = test_dir("bizarre");
        let f = d.join("x.json");
        std::fs::write(&f, r#"{"origine_s": 0, "segments": [{"debut": 2, "fin": 1, "texte": "à l'envers"}, {"debut": "x"}, {"debut": -1, "fin": 1, "texte": " deux \n mots "}, {"debut": 1, "fin": 2, "texte": " "}], "sons": [{"debut": 1, "fin": 2, "type": "toux"}]}"#).unwrap();
        assert_eq!(passages(&f, None).unwrap(), [Passage { from: 0.0, to: 1.0, text: "deux mots".into(), reaction: false }]);
        std::fs::write(&f, "{").unwrap();
        assert!(passages(&f, None).is_err());
        assert_eq!((minutes(40), minutes(600), minutes(7500)), ("40 s".into(), "10 min".into(), "2 h 05".into()));
        std::fs::remove_dir_all(d).unwrap();
    }
}
