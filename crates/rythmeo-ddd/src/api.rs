//! Les routes du contrat : connexion, compte, projets et vidéos, détection, analyse d'une prise.

use crate::asks::Asks;
use crate::http::{Body, Client, Request};
use crate::link::{Link, Phase, Progress};
use crate::session::{Account, Fresh, Renew, Session};
use crate::upload::{self, Consumer};
use crate::vault::Vault;
use crate::{Error, Origin, Result, Secret};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Un site DDD, et la session ouverte sur lui s'il y en a une.
pub struct Site {
    pub client: Arc<Client>,
    pub session: Session,
    /// Dossier DDD du cache.
    pub cache: PathBuf,
    /// Attente après une coupure, raccourcie par les essais.
    pub pause: Duration,
}

impl Site {
    pub fn open(origin: Origin, cache: &Path, version: &str, proxy: Option<&str>, vault: Box<dyn Vault>) -> Result<Site> {
        let lock = cache.join(format!("{}.verrou", origin.file_name()));
        let client = Arc::new(Client::new(origin, cache, version, proxy)?);
        let session = Session::start(vault, lock, renew(client.clone()))?;
        Ok(Site { client, session, cache: cache.into(), pause: Duration::from_secs(2) })
    }

    pub fn link(&self) -> Link<'_> {
        Link { pause: self.pause, ..Link::new(&self.client, &self.session) }
    }

    pub fn asks(&self, account: &str) -> Asks {
        Asks::new(&self.link(), account, &self.cache)
    }

    /// Dossier des résultats de ce site.
    pub fn dir(&self) -> PathBuf {
        self.cache.join(self.client.origin().file_name())
    }

    /// Ferme la session sur DDD si possible, puis l'oublie ici quoi qu'il arrive. Une erreur du trousseau se dit après.
    pub fn disconnect(&self) -> Result<()> {
        let last = self.session.last();
        if let Ok(Some(t)) = &last {
            close(&self.client, t);
        }
        self.session.forget()?;
        last.map(|_| ())
    }
}

fn text(v: &Value, what: &str) -> Result<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string).ok_or_else(|| Error::unexpected(what))
}

fn id(v: &Value, what: &str) -> Result<u64> {
    v.as_u64().ok_or_else(|| Error::unexpected(what))
}

// ---- Connexion ---------------------------------------------------------

/// Demande de connexion en cours.
pub struct Device {
    code: Secret,
    pub user_code: String,
    /// Page à ouvrir, telle que DDD l'annonce.
    pub uri: String,
    /// Vrai si cette page est bien celle du site.
    pub safe: bool,
    interval: u64,
    end: Instant,
    /// Durée d'une seconde, raccourcie par les essais.
    pub second: Duration,
}

pub fn ask_device(client: &Client, version: &str, p: &Progress) -> Result<Device> {
    let body = json!({"client": "rythmeo", "version": version, "systeme": crate::http::system()});
    let r = Request { body: Body::Json(body), cancel: Some(&p.stop), secret_reply: true, ..Request::new("POST", "/appareils/demande") };
    let v = client.send(&r)?.json()?;
    let uri = text(&v["verification_uri"], "adresse de connexion")?;
    let code = text(&v["user_code"], "code à taper")?;
    if code.len() > 20 || !code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(Error::unexpected("code à taper"));
    }
    Ok(Device {
        code: Secret::new(text(&v["device_code"], "code de l'appareil")?),
        user_code: code,
        safe: client.origin().owns(&uri, "/appareil"),
        uri,
        interval: v["interval"].as_u64().unwrap_or(5).min(60),
        end: Instant::now() + Duration::from_secs(v["expires_in"].as_u64().unwrap_or(300).min(3600)),
        second: Duration::from_secs(1),
    })
}

/// Attend que la personne ait tapé le code. Les jetons ne sont pas encore rangés.
pub fn wait_device(client: &Client, d: &Device, p: &Progress) -> Result<(Fresh, Account)> {
    let mut interval = d.interval;
    // Une paire perdue en route est rendue de nouveau pendant une minute.
    let mut grace = Duration::ZERO;
    loop {
        p.sleep(d.second * interval as u32)?;
        if Instant::now() > d.end + grace {
            return Err(Error::Invalid("Le code n'est plus valable. Demandez-en un autre.".into()));
        }
        let body = json!({"device_code": d.code.expose()});
        let r = Request { body: Body::Json(body), cancel: Some(&p.stop), hide: Some(&d.code), secret_reply: true, ..Request::new("POST", "/appareils/jeton") };
        match client.send(&r) {
            Ok(a) => return pair(&a.json()?),
            Err(e) => match (e.status(), e.code()) {
                (400, "authorization_pending") => {}
                (400, "slow_down") => interval += 5,
                (429, _) => p.wait(d.second * e.api().and_then(|a| a.retry_after).unwrap_or(30).min(300) as u32)?,
                (502..=504, "") => grace = d.second * 60,
                _ if matches!(e, Error::Network { .. }) => grace = d.second * 60,
                _ => return Err(e),
            },
        }
    }
}

fn pair(v: &Value) -> Result<(Fresh, Account)> {
    let (access, refresh) = (text(&v["access_token"], "jeton d'accès")?, text(&v["refresh_token"], "jeton de renouvellement")?);
    if access.len() > 1024 || !access.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Error::unexpected("forme du jeton d'accès"));
    }
    let tail = refresh.strip_prefix("ddda_").unwrap_or("");
    if tail.len() != 43 || !tail.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err(Error::unexpected("forme du jeton de renouvellement"));
    }
    let who = &v["compte"];
    let account = Account {
        id: match &who["id"] {
            Value::Number(n) => n.to_string(),
            v => text(v, "compte")?,
        },
        username: crate::error::plain(&who["username"]),
    };
    let expires_in = id(&v["expires_in"], "durée du jeton")?.min(86_400);
    Ok((Fresh { access: Secret::new(access), refresh: Secret::new(refresh), expires_in }, account))
}

fn renew(client: Arc<Client>) -> Renew {
    Box::new(move |t| {
        let body = json!({"refresh_token": t.expose()});
        let r = Request { body: Body::Json(body), hide: Some(t), secret_reply: true, ..Request::new("POST", "/appareils/renouveler") };
        pair(&client.send(&r)?.json()?).map(|x| x.0)
    })
}

/// Ferme une session sur DDD. La réponse ne dit rien : il n'y a rien à en faire.
pub fn close(client: &Client, refresh: &Secret) {
    let body = json!({"refresh_token": refresh.expose()});
    let _ = client.send(&Request { body: Body::Json(body), hide: Some(refresh), ..Request::new("POST", "/appareils/fermer") });
}

// ---- Compte --------------------------------------------------------------

/// L'offre du compte.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub name: String,
    pub status: String,
    /// L'offre comprend Rythmeo, ou le site n'applique pas les offres.
    pub rythmeo: bool,
    /// Minutes de traitement qui restent, sur 30 jours glissants, et leur plafond.
    pub minutes: Option<(f64, f64)>,
    /// Durée la plus longue d'une vidéo, en minutes, quand l'offre en fixe une et que le site l'applique.
    pub video_minutes: Option<f64>,
}

pub fn plan(link: &Link, p: &Progress) -> Result<Plan> {
    let v = link.call(p, &|| Request::new("GET", "/users/me/subscription"))?.json()?;
    Ok(read_plan(&v))
}

fn read_plan(v: &Value) -> Plan {
    let plan = &v["plan"];
    Plan {
        name: crate::error::plain(&plan["name"]),
        status: crate::error::plain(&v["status"]),
        rythmeo: v["enforcement"] == false || plan["features"].as_array().is_some_and(|f| f.iter().any(|x| x == "rythmeo")),
        minutes: v["usage"]["travaux_minutes_restantes"].as_f64().zip(v["usage"]["travaux_minutes_plafond"].as_f64()),
        video_minutes: plan["limits"]["video_minutes"].as_f64().filter(|_| v["enforcement"] == true),
    }
}

// ---- Projets et vidéos -----------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub id: u64,
    pub name: String,
    pub videos: Vec<Video>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Video {
    pub id: u64,
    pub title: String,
    /// Répliques qu'elle a déjà.
    pub lines: Option<u64>,
}

pub fn projects(link: &Link, p: &Progress) -> Result<Vec<Project>> {
    let v = link.call(p, &|| Request::new("GET", "/projects"))?.json()?;
    v.as_array().ok_or_else(|| Error::unexpected("liste des projets"))?.iter().map(project).collect()
}

fn project(v: &Value) -> Result<Project> {
    Ok(Project {
        id: id(&v["id"], "projet")?,
        name: crate::error::plain(&v["name"]),
        videos: v["videos"].as_array().into_iter().flatten().filter_map(|x| {
            let title = x["title"].as_str().filter(|s| !s.is_empty()).or(x["filename"].as_str()).unwrap_or("");
            Some(Video { id: x["id"].as_u64()?, title: title.chars().filter(|c| !c.is_control()).take(100).collect(), lines: x["repliques"].as_u64() })
        }).collect(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Created {
    Video(u64),
    /// Le projet a déjà une vidéo de même empreinte ; l'envoi n'est pas consommé.
    Already(u64),
}

/// Vidéo à créer : le projet, l'empreinte du fichier, et vrai pour une seconde vidéo du même fichier.
#[derive(Debug, Clone, Copy)]
pub struct Wanted<'a> {
    pub project: u64,
    pub sha: &'a str,
    pub double: bool,
}

impl Wanted<'_> {
    fn name(&self) -> String {
        format!("video {} {} {}", self.project, self.sha, self.double)
    }
}

/// Crée la vidéo. Une coupure n'en crée pas une seconde. Une fois le résultat rangé, `created` oublie la demande.
pub fn create_video(link: &Link, asks: &Asks, p: &Progress, w: Wanted, envoi: &str) -> Result<Created> {
    let mut body = json!({"projet": w.project, "envoi": envoi, "kind": "dubbing"});
    if w.double {
        body["doublon"] = json!(true);
    }
    ask_video(link, asks, p, w, &body)
}

fn ask_video(link: &Link, asks: &Asks, p: &Progress, w: Wanted, body: &Value) -> Result<Created> {
    p.set(Phase::Creating);
    match asks.post(link, p, &w.name(), "/videos/depuis-envoi", body) {
        Ok(r) => Ok(Created::Video(id(&r.json()?["id"], "vidéo")?)),
        Err(e) if e.code() == "video_deja_la" => Ok(Created::Already(id(&e.api().map(|a| a.body["deja"].clone()).unwrap_or_default(), "vidéo déjà là")?)),
        Err(e) => Err(e),
    }
}

/// Reprend une création dont la réponse s'était perdue, s'il y en a une.
pub fn resume_video(link: &Link, asks: &Asks, p: &Progress, w: Wanted) -> Result<Option<Created>> {
    let Some(body) = asks.unanswered(&w.name()) else { return Ok(None) };
    let other = match ask_video(link, asks, p, w, &body) {
        Ok(Created::Already(v)) => Some(Created::Already(v)),
        Err(e) if crate::asks::refused(&e) => None,
        r => return r.map(Some),
    };
    // La clé ne vaut que 24 h, et le doublon peut être notre vidéo : l'envoi dit ce qu'il est devenu.
    Ok(match upload::consumer(link, p, body["envoi"].as_str().unwrap_or(""))? {
        Some(Consumer::Video(v)) => Some(Created::Video(v)),
        _ => other,
    })
}

/// Le numéro de la vidéo est rangé.
pub fn created(asks: &Asks, w: Wanted) -> Result<()> {
    asks.done(&w.name())
}

/// Ce que dit l'aperçu d'un envoi de détection.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Preview {
    /// Cadence, en images par seconde, et vrai si DDD l'a devinée.
    pub fps: Option<f64>,
    pub drop: bool,
    pub guessed: bool,
    /// TC de départ : du DetX, de la vidéo, et celui que la vidéo prendra du DetX.
    pub tc_detx: Option<String>,
    pub tc_video: Option<String>,
    pub tc_adopted: Option<String>,
    pub tc_differs: bool,
    /// Comptes, dans l'ordre à montrer : nom, nombre.
    pub counts: Vec<(&'static str, u64)>,
    /// Ce que l'import laisse de côté : code, nombre.
    pub losses: Vec<(String, u64)>,
    /// Répliques de la préparation du site, qui seraient effacées.
    pub erase: u64,
    /// Rôles déjà dans le projet, repris tels quels.
    pub reused: u64,
    /// Répliques que l'import supprimerait, celles d'`erase` comprises.
    pub removed: u64,
}

fn read_preview(v: &Value) -> Preview {
    let tc = |k: &str| v[k].as_str().map(|s| s.chars().filter(|c| c.is_ascii_digit() || ":;".contains(*c)).take(12).collect());
    let counts = [("personnages_crees", "rôle(s)"), ("repliques", "réplique(s)"), ("signes", "signe(s)"), ("boucles", "boucle(s), sans la première"), ("plans", "plan(s)"), ("chevauchements", "chevauchement(s)"), ("doublons", "doublon(s)")];
    let losses = v["pertes"].as_object().into_iter().flatten().filter_map(|(k, n)| Some((k.chars().filter(|c| !c.is_control()).take(60).collect(), n.as_u64().filter(|n| *n > 0)?)));
    Preview {
        fps: v["cadence"]["fps"].as_f64(), drop: v["cadence"]["drop"] == true, guessed: v["cadence"]["source"] == "devinee",
        tc_detx: tc("tc_detx"), tc_video: tc("tc_video"), tc_adopted: tc("tc_adopte"), tc_differs: v["ecart_tc"] == true,
        counts: counts.into_iter().filter_map(|(k, n)| Some((n, v[k].as_u64()?))).filter(|(n, x)| *x > 0 || *n == "réplique(s)").collect(),
        losses: losses.collect(), erase: v["a_effacer"].as_u64().unwrap_or(0),
        reused: v["personnages_repris"].as_u64().unwrap_or(0), removed: v["repliques_supprimees"].as_u64().unwrap_or(0),
    }
}

fn import<'a>(video: u64, detx: &str, preview: bool, erase: u64) -> Request<'a> {
    let mode = if erase > 0 && !preview { format!("&mode=remplacer&confirmer_effacement={erase}") } else { String::new() };
    let body = Body::Form { field: "file", name: "detection.detx", kind: "application/xml", data: detx.as_bytes().into(), texts: vec![] };
    Request { body, ..Request::new("POST", format!("/videos/{video}/import-detx?apercu={preview}{mode}")) }
}

pub fn preview_detection(link: &Link, p: &Progress, video: u64, detx: &str) -> Result<Preview> {
    Ok(read_preview(&link.call(p, &|| import(video, detx, true, 0))?.json()?))
}

/// Identifiants rendus par le premier envoi.
#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    pub export: String,
    /// De la marque temporaire à l'identifiant.
    pub ids: HashMap<String, String>,
}

/// Envoie la détection. `erase` : nombre de répliques que l'aperçu annonçait effacer.
/// `key` : la même après une réponse perdue, avec le même fichier, rend les mêmes identifiants. `lost` : une réponse s'est perdue.
pub fn send_detection(link: &Link, p: &Progress, video: u64, detx: &str, erase: u64, key: &str, lost: &mut bool) -> Result<Sent> {
    sent(&link.call_key(p, key, lost, &|| import(video, detx, false, erase))?.json()?)
}

/// Lit la réponse du premier envoi.
pub fn sent(v: &Value) -> Result<Sent> {
    let valid = |s: &str, start: &str| s.strip_prefix(start).is_some_and(|r| r.len() == 22 && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'));
    let export = text(&v["export"], "identifiant de l'envoi")?;
    let lines = v["lignes"].as_object().ok_or_else(|| Error::unexpected("identifiants des répliques"))?;
    let ids: HashMap<String, String> = lines.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect();
    let distinct: std::collections::HashSet<&String> = ids.values().collect();
    if !valid(&export, "x_") || ids.len() != lines.len() || distinct.len() != ids.len() || !ids.values().all(|s| valid(s, "d_")) {
        return Err(Error::unexpected("forme des identifiants"));
    }
    Ok(Sent { export, ids })
}

/// Lance la préparation des médias. Déjà en cours : c'est fait.
pub fn prepare_media(link: &Link, p: &Progress, video: u64, separate: bool) -> Result<()> {
    match link.call(p, &|| Request { body: Body::Json(json!({"separer": separate})), ..Request::new("POST", format!("/videos/{video}/preparer-medias")) }) {
        Err(e) if !matches!(e.code(), "preparation_en_cours" | "deja_preparee") => Err(e),
        _ => Ok(()),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoState {
    pub status: String,
    pub busy: bool,
    /// De 0 à 100.
    pub progress: f64,
    /// Après un échec de la préparation des médias, la phrase de DDD, si elle est là.
    pub failure: Option<String>,
}

pub fn video_state(link: &Link, p: &Progress, video: u64) -> Result<VideoState> {
    let v = link.call(p, &|| Request::new("GET", format!("/videos/{video}/status")))?.json()?;
    let failure = v["medias_erreur"]["detail"].as_str().map(|d| crate::error::plain(&json!(d))).filter(|d| !d.is_empty());
    Ok(VideoState { status: text(&v["status"], "état de la vidéo")?, busy: v["medias_en_cours"] == true, progress: v["progress"].as_f64().unwrap_or(0.0), failure })
}

// ---- Analyse d'une prise -----------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Analysis {
    /// Positif quand l'attaque est en retard.
    pub decalage_attaque_s: f64,
    /// De 0 à 100.
    pub score: f64,
    pub duree_parole_s: f64,
}

/// Plus longue prise que DDD analyse, en secondes.
pub const MAX_TAKE: f64 = 60.0;

/// Analyse une prise, en WAV. Rien n'en est gardé sur DDD.
pub fn analyse(link: &Link, p: &Progress, wav: &[u8], duration: f64, words: &str) -> Result<Analysis> {
    let mut expected = json!({"duree_s": (duration * 1000.0).round() / 1000.0});
    let words: String = words.trim().chars().take(500).collect();
    if !words.is_empty() {
        expected["texte"] = json!(words);
    }
    let body = || Body::Form { field: "prise", name: "prise.wav", kind: "audio/wav", data: wav.into(), texts: vec![("attendu", expected.to_string())] };
    let mut tries = 0;
    let v = loop {
        match link.call_once(p, &|| Request { body: body(), ..Request::new("POST", "/analyses-de-prise") }) {
            // Une autre fenêtre analyse une prise.
            Err(e) if e.code() == "analyse_en_cours" && tries < 10 => {
                tries += 1;
                p.sleep(link.pause * 2)?;
            }
            r => break r?.json()?,
        }
    };
    let number = |k: &str| v[k].as_f64().ok_or_else(|| Error::unexpected("résultat de l'analyse"));
    Ok(Analysis { decalage_attaque_s: number("decalage_attaque_s")?, score: number("score")?, duree_parole_s: number("duree_parole_s")? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_video_limit_counts_only_when_the_site_applies_it() {
        let limit = |limits: Value, enforcement: bool| read_plan(&json!({"plan": {"name": "Studio", "features": [], "limits": limits}, "enforcement": enforcement})).video_minutes;
        assert_eq!(limit(json!({"video_minutes": 90}), true), Some(90.0));
        assert_eq!(limit(json!({"video_minutes": null}), true), None, "null : pas de limite");
        assert_eq!(limit(json!({}), true), None);
        assert_eq!(limit(json!({"video_minutes": 90}), false), None, "sans enforcement, aucune");
    }
    use crate::fake::{Answer, Server};
    use crate::vault::Memory;
    use crate::{test_dir, session::Tokens};

    fn tokens(n: u32) -> Value {
        json!({"access_token": format!("jwt{n}"), "refresh_token": format!("ddda_{n:043}"), "expires_in": 3600, "compte": {"id": 7, "username": "alba"}})
    }

    #[test]
    fn a_code_opens_a_session_that_renews_and_closes() {
        let s = Server::start(|q, i| match (q.path.as_str(), i) {
            ("/api/v1/appareils/demande", _) => {
                let b = q.json();
                assert!(b["client"] == "rythmeo" && b["version"] == "0.6.0" && b["systeme"].is_string() && b.as_object().unwrap().len() == 3);
                Answer::json(200, json!({"device_code": "dev", "user_code": "BDFH-KMPR", "verification_uri": "http://localhost/appareil", "expires_in": 300, "interval": 1}))
            }
            ("/api/v1/appareils/jeton", 1) => Answer::json(400, json!({"error": "authorization_pending", "code": "authorization_pending", "detail": "x"})),
            ("/api/v1/appareils/jeton", 2) => Answer::json(400, json!({"error": "slow_down", "code": "slow_down", "detail": "x"})),
            ("/api/v1/appareils/jeton", 3) => Answer::cut(),
            ("/api/v1/appareils/jeton", 4) => Answer::bare(502, b"<html>"),
            ("/api/v1/appareils/jeton", _) => {
                assert_eq!(q.json(), json!({"device_code": "dev"}));
                Answer::json(200, tokens(1))
            }
            ("/api/v1/users/me/subscription", _) if q.header("authorization") != Some("Bearer jwt2") => Answer::refusal(401, "x"),
            ("/api/v1/users/me/subscription", _) => Answer::json(200, json!({"plan": {"name": "Studio", "features": ["studio", "rythmeo"], "limits": {"travaux_minutes_par_mois": 600, "video_minutes": 120}}, "status": "active", "enforcement": true, "usage": {"travaux_minutes_restantes": 250, "travaux_minutes_plafond": 300}})),
            ("/api/v1/appareils/renouveler", _) => {
                assert!(q.json() == json!({"refresh_token": format!("ddda_{:043}", 1)}) && q.header("authorization").is_none());
                Answer::json(200, tokens(2))
            }
            ("/api/v1/appareils/fermer", _) => {
                assert!(q.json() == json!({"refresh_token": format!("ddda_{:043}", 2)}) && q.header("authorization").is_none());
                Answer::raw(204, b"").with(crate::http::HEADER, "1")
            }
            x => panic!("{x:?}"),
        });
        let d = test_dir("connexion");
        let site = Site::open(s.origin(), &d, "0.6.0", None, Box::new(Memory::default())).unwrap();
        let p = Progress::default();
        let mut dev = ask_device(&site.client, "0.6.0", &p).unwrap();
        assert!(dev.user_code == "BDFH-KMPR" && !dev.safe, "une page qui n'est pas celle du site ne s'ouvre pas");
        dev.second = Duration::from_millis(1);
        let (fresh, who) = wait_device(&site.client, &dev, &p).unwrap();
        assert_eq!(who, Account { id: "7".into(), username: "alba".into() });
        assert!(site.session.account().unwrap().is_none(), "rien n'est rangé avant l'accord");
        site.session.open(fresh, who).unwrap();
        let plan = plan(&site.link(), &p).unwrap();
        assert!(plan.rythmeo && plan.name == "Studio" && plan.minutes == Some((250.0, 300.0)) && plan.video_minutes == Some(120.0));
        site.disconnect().unwrap();
        assert!(site.session.account().unwrap().is_none() && matches!(site.session.access(), Err(Error::Disconnected)));
        assert!(s.seen().last().unwrap().path.ends_with("fermer"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_session_is_forgotten_even_when_ddd_is_away() {
        let s = Server::start(|_, _| Answer::cut());
        let d = test_dir("loin");
        let site = Site::open(s.origin(), &d, "0.6.0", None, Box::new(Memory::default())).unwrap();
        let (f, a) = pair(&tokens(1)).unwrap();
        site.session.open(f, a).unwrap();
        site.disconnect().unwrap();
        assert!(site.session.account().unwrap().is_none());
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Trousseau qui se met à tout refuser.
    struct Stuck(Memory, std::sync::Arc<std::sync::atomic::AtomicBool>);
    impl Vault for Stuck {
        fn get(&self) -> Result<Option<Vec<u8>>> {
            if self.1.load(std::sync::atomic::Ordering::SeqCst) { Err(Error::Vault("verrouillé".into())) } else { self.0.get() }
        }
        fn set(&self, s: &[u8]) -> Result<()> {
            self.0.set(s)
        }
        fn delete(&self) -> Result<()> {
            if self.1.load(std::sync::atomic::Ordering::SeqCst) { Err(Error::Vault("verrouillé".into())) } else { self.0.delete() }
        }
        fn kept(&self) -> bool {
            true
        }
    }

    #[test]
    fn a_stuck_vault_does_not_keep_the_session_open() {
        let s = Server::start(|q, _| {
            assert!(q.path.ends_with("fermer") && q.json() == json!({"refresh_token": format!("ddda_{:043}", 1)}));
            Answer::raw(204, b"").with(crate::http::HEADER, "1")
        });
        let d = test_dir("bloque");
        let stuck = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let site = Site::open(s.origin(), &d, "0.6.0", None, Box::new(Stuck(Memory::default(), stuck.clone()))).unwrap();
        let (f, a) = pair(&tokens(1)).unwrap();
        site.session.open(f, a).unwrap();
        stuck.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(matches!(site.disconnect(), Err(Error::Vault(_))), "l'erreur se dit après coup");
        assert_eq!(s.seen().len(), 1, "la session est fermée sur DDD");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_wait_during_the_connection_is_shown() {
        let s = Server::start(|_, i| if i == 0 { Answer::refusal(429, "trop").with("Retry-After", "1") } else { Answer::json(200, tokens(1)) });
        let d = test_dir("attente-connexion");
        let c = Client::new(s.origin(), &d, "0.6.0", None).unwrap();
        let dev = Device { code: Secret::new("x"), user_code: "A".into(), uri: "".into(), safe: false, interval: 0, end: Instant::now() + Duration::from_secs(60), second: Duration::from_secs(1) };
        let p = Progress::default();
        std::thread::scope(|x| {
            let w = x.spawn(|| wait_device(&c, &dev, &p).is_ok());
            let t = Instant::now();
            while !matches!(p.phase(), Phase::Waiting(_)) {
                assert!(t.elapsed() < Duration::from_secs(20) && !w.is_finished());
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(w.join().unwrap());
        });
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_renewal_waits_when_asked() {
        let s = Server::start(|q, i| match (q.path.as_str(), i) {
            ("/api/v1/appareils/renouveler", 0) => Answer::refusal(429, "trop").with("Retry-After", "1"),
            ("/api/v1/appareils/renouveler", _) => Answer::json(200, tokens(2)),
            _ => Answer::json(200, json!({"id": 3, "status": "ready"})),
        });
        let d = test_dir("attente-jeton");
        let site = Site::open(s.origin(), &d, "0.6.0", None, Box::new(Memory::default())).unwrap();
        let (mut f, a) = pair(&tokens(1)).unwrap();
        f.expires_in = 10;
        site.session.open(f, a).unwrap();
        let t = Instant::now();
        assert!(video_state(&site.link(), &Progress::default(), 3).is_ok() && t.elapsed() >= Duration::from_secs(1));
        assert_eq!(s.seen().iter().filter(|q| q.path.ends_with("renouveler")).count(), 2);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn refused_or_malformed_connections_stop() {
        for code in ["access_denied", "expired_token"] {
            let s = Server::start(move |_, _| Answer::refusal(400, code));
            let d = test_dir(code);
            let c = Client::new(s.origin(), &d, "0.6.0", None).unwrap();
            let dev = Device { code: Secret::new("x"), user_code: "A".into(), uri: "".into(), safe: false, interval: 0, end: Instant::now() + Duration::from_secs(9), second: Duration::ZERO };
            assert_eq!(wait_device(&c, &dev, &Progress::default()).err().unwrap().code(), code);
            std::fs::remove_dir_all(d).unwrap();
        }
        let set = |k: &str, v: Value| {
            let mut t = tokens(1);
            t[k] = v;
            pair(&t)
        };
        assert!(set("access_token", json!("x".repeat(1024))).is_ok());
        for (k, v) in [("access_token", json!("x".repeat(1025))), ("access_token", json!("é")), ("refresh_token", json!("ddda_court")), ("refresh_token", json!("x".repeat(48))), ("compte", json!({})), ("expires_in", json!("1"))] {
            assert!(matches!(set(k, v), Err(Error::Unexpected(_))), "{k}");
        }
    }

    fn with_link<T>(name: &str, f: impl Fn(&crate::fake::Seen, usize) -> Answer + Send + Sync + 'static, g: impl FnOnce(&Link, &Server) -> T) -> T {
        struct T1;
        impl Tokens for T1 {
            fn access(&self) -> Result<Secret> {
                Ok(Secret::new("jwt"))
            }
            fn rejected(&self, _: &Secret) -> Result<Secret> {
                Err(Error::Disconnected)
            }
        }
        let s = Server::start(f);
        let d = test_dir(name);
        let c = Client::new(s.origin(), &d, "0.6.0", None).unwrap();
        let r = g(&Link { pause: Duration::from_millis(2), ..Link::new(&c, &T1) }, &s);
        std::fs::remove_dir_all(d).unwrap();
        r
    }

    #[test]
    fn a_video_is_created_once() {
        use crate::fake::{Ddd, FakeSend, ACCESS};
        struct T2;
        impl Tokens for T2 {
            fn access(&self) -> Result<Secret> {
                Ok(Secret::new(ACCESS))
            }
            fn rejected(&self, _: &Secret) -> Result<Secret> {
                Err(Error::Disconnected)
            }
        }
        let (s, ddd) = Ddd::start();
        let send = |id: &str, sha: &str| FakeSend { id: id.into(), sha: sha.into(), nature: "video".into(), state: "pret".into(), size: 1, ..Default::default() };
        ddd.lock().unwrap().sends = vec![send("e_1", "a"), send("e_2", "a"), send("e_3", "b")];
        let d = test_dir("creer");
        let c = Client::new(s.origin(), &d, "0.6.0", None).unwrap();
        let l = Link { pause: Duration::from_millis(2), ..Link::new(&c, &T2) };
        let asks = Asks::new(&l, "7", &d);
        let p = Progress::default();
        let w = |sha, double| Wanted { project: 5, sha, double };
        let keys = || s.seen().iter().filter(|q| q.method == "POST").map(|q| q.header("idempotency-key").unwrap().to_string()).collect::<Vec<_>>();
        // Une coupure : la même demande, la même clé, une seule vidéo.
        ddd.lock().unwrap().lose = vec!["depuis-envoi"];
        assert_eq!(create_video(&l, &asks, &p, w("a", false), "e_1").unwrap(), Created::Video(812));
        assert!(keys().len() == 2 && keys()[0] == keys()[1] && ddd.lock().unwrap().videos.len() == 1);
        // Fermé avant d'avoir rangé le numéro : il se retrouve.
        let again = Asks::new(&l, "7", &d);
        assert!(Asks::new(&l, "8", &d).unanswered("video 5 a false").is_none());
        assert_eq!(resume_video(&l, &again, &p, w("a", false)).unwrap(), Some(Created::Video(812)));
        // Même la clé oubliée : l'envoi dit à quoi il a servi.
        ddd.lock().unwrap().forget_keys();
        assert_eq!(resume_video(&l, &again, &p, w("a", false)).unwrap(), Some(Created::Video(812)), "le doublon est notre vidéo");
        created(&asks, w("a", false)).unwrap();
        assert_eq!(resume_video(&l, &asks, &p, w("a", false)).unwrap(), None);
        assert_eq!(upload::consumer(&l, &p, "e_1").unwrap(), Some(Consumer::Video(812)));
        // Un refus ne laisse rien à reprendre, et « quand même » est une autre demande.
        assert_eq!(create_video(&l, &asks, &p, w("a", false), "e_2").unwrap(), Created::Already(812));
        assert!(asks.unanswered("video 5 a false").is_none());
        assert_eq!(create_video(&l, &asks, &p, w("a", true), "e_2").unwrap(), Created::Video(813));
        // Six réponses perdues de suite : la demande reste, puis aboutit.
        ddd.lock().unwrap().lose = vec!["depuis-envoi"; 6];
        assert!(matches!(create_video(&l, &asks, &p, w("b", false), "e_3"), Err(Error::Network { .. })));
        assert_eq!(resume_video(&l, &asks, &p, w("b", false)).unwrap(), Some(Created::Video(814)));
        assert_eq!(ddd.lock().unwrap().videos.len(), 3);
        // La même demande s'exécute encore : Rythmeo attend le temps demandé, puis réessaie sous la même clé.
        ddd.lock().unwrap().sends.push(send("e_4", "c"));
        ddd.lock().unwrap().running = (1, 1);
        let (n, t) = (keys().len(), Instant::now());
        assert_eq!(create_video(&l, &asks, &p, w("c", false), "e_4").unwrap(), Created::Video(815));
        assert!(t.elapsed() >= Duration::from_secs(1) && keys().len() == n + 2 && keys()[n] == keys()[n + 1]);
        // Sans fin : la demande reste, sous la même clé.
        created(&asks, w("c", false)).unwrap();
        ddd.lock().unwrap().sends.push(send("e_5", "d"));
        ddd.lock().unwrap().running = (91, 0);
        let n = keys().len();
        assert_eq!(create_video(&l, &asks, &p, w("d", false), "e_5").unwrap_err().code(), "cle_en_cours");
        assert_eq!(resume_video(&l, &asks, &p, w("d", false)).unwrap(), Some(Created::Video(816)));
        assert!(keys()[n..].iter().all(|k| *k == keys()[n]));
        // Une clé ne sert qu'à un contenu.
        let k = keys().pop().unwrap();
        let reuse = l.call_key(&p, &k, &mut false, &|| Request { body: Body::Json(json!({"projet": 6})), ..Request::new("POST", "/videos/depuis-envoi") });
        assert!(reuse.unwrap_err().advice().contains("erreur de Rythmeo"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_detection_is_previewed_then_sent() {
        const SENT: &str = include_str!("../../rythmeo-core/tests/contrat/exemple-envoi.detx");
        const REPLY: &str = include_str!("../../rythmeo-core/tests/contrat/exemple-reponse.json");
        let p = Progress::default();
        with_link("detection", |q, _| {
            let (name, data) = crate::fake::part(q, "file").unwrap();
            assert!(name.as_deref() == Some("detection.detx") && data == SENT.as_bytes());
            assert_eq!(q.header("idempotency-key"), if q.path.contains("apercu=true") { None } else { Some("cle-de-vingt-deux-caracteres") });
            match q.path.split_once('?').unwrap().1 {
                "apercu=true" => {
                    let mut v: Value = serde_json::from_str(REPLY).unwrap();
                    (v["apercu"], v["a_effacer"], v["pertes"]["ancres"], v["tc_video"]) = (json!(true), json!(3), json!(2), json!(null));
                    Answer::json(200, v)
                }
                "apercu=false&mode=remplacer&confirmer_effacement=3" | "apercu=false" => Answer::json(200, serde_json::from_str(REPLY).unwrap()),
                x => panic!("{x}"),
            }
        }, |l, _| {
            let v = preview_detection(l, &p, 8, SENT).unwrap();
            assert!(v.erase == 3 && v.fps == Some(25.0) && v.guessed && !v.drop && !v.tc_differs && v.tc_detx.as_deref() == Some("10:00:00:00") && v.tc_video.is_none());
            assert_eq!(v.losses, [("ancres".to_string(), 2)]);
            assert_eq!(v.counts, [("rôle(s)", 2), ("réplique(s)", 4), ("signe(s)", 3), ("boucle(s), sans la première", 1), ("plan(s)", 1)]);
            assert_eq!(read_preview(&json!({})), Preview::default());
            let v = read_preview(&json!({"roles": 3, "personnages_crees": 1, "personnages_repris": 2, "repliques": 4, "repliques_supprimees": 5}));
            assert!(v.counts == [("rôle(s)", 1), ("réplique(s)", 4)] && v.reused == 2 && v.removed == 5 && v.erase == 0, "seuls les rôles neufs sont créés");
            let key = "cle-de-vingt-deux-caracteres";
            let s = send_detection(l, &p, 8, SENT, 3, key, &mut false).unwrap();
            assert!(s.export == "x_Lm4w1TlN4HGkPA6zzK-ikw" && s.ids.len() == 4 && s.ids["t1"] == "d_MHsj4G5JOc-8quDoXbANPA");
            assert_eq!(send_detection(l, &p, 8, SENT, 0, key, &mut false).unwrap(), s);
        });
        let ok = "x_Lm4w1TlN4HGkPA6zzK-ikw";
        let d = "d_MHsj4G5JOc-8quDoXbANPA";
        for bad in [json!({}), json!({"export": "x_1", "lignes": {}}), json!({"export": ok, "lignes": {"t": "640"}}), json!({"export": ok, "lignes": {"t": d, "u": d}}), json!({"export": ok, "lignes": []})] {
            assert!(matches!(sent(&bad), Err(Error::Unexpected(_))), "{bad}");
        }
    }

    #[test]
    fn media_preparation_is_not_asked_twice() {
        let p = Progress::default();
        for (code, ok) in [("preparation_en_cours", true), ("deja_preparee", true), ("autre", false)] {
            assert_eq!(with_link(code, move |_, _| Answer::refusal(409, code), |l, _| prepare_media(l, &p, 3, true)).is_ok(), ok);
        }
        let v = with_link("etat", |q, _| match q.method.as_str() {
            "POST" => Answer::json(202, json!({"separer": q.json()["separer"]})),
            _ => Answer::json(200, json!({"id": 3, "status": "uploaded", "progress": 12.5, "medias_en_cours": true})),
        }, |l, _| {
            prepare_media(l, &p, 3, true).unwrap();
            video_state(l, &p, 3).unwrap()
        });
        assert_eq!(v, VideoState { status: "uploaded".into(), busy: true, progress: 12.5, failure: None });
        let v = with_link("echec", |_, _| Answer::json(200, json!({"id": 3, "status": "uploaded", "progress": 40, "medias_en_cours": false,
            "medias_erreur": {"code": "separation_echouee", "detail": "La séparation de la voix et du fond a échoué."}})), |l, _| video_state(l, &p, 3).unwrap());
        assert_eq!(v, VideoState { status: "uploaded".into(), busy: false, progress: 40.0, failure: Some("La séparation de la voix et du fond a échoué.".into()) });
    }

    #[test]
    fn a_take_is_analysed_once() {
        let p = Progress::default();
        let a = with_link("analyse", |q, i| {
            if i == 0 {
                return Answer::refusal(409, "analyse_en_cours");
            }
            let (name, data) = crate::fake::part(q, "prise").unwrap();
            let (none, e) = crate::fake::part(q, "attendu").unwrap();
            let e: Value = serde_json::from_slice(&e).unwrap();
            assert!(name.as_deref() == Some("prise.wav") && data == b"RIFF" && none.is_none());
            assert!(e["duree_s"] == 2.4 && e["texte"].as_str().unwrap().chars().count() == 500, "{e}");
            Answer::json(200, json!({"decalage_attaque_s": 0.12, "score": 88.0, "duree_parole_s": 2.31}))
        }, |l, _| analyse(l, &p, b"RIFF", 2.4, &"é".repeat(600)).unwrap());
        assert_eq!(a, Analysis { decalage_attaque_s: 0.12, score: 88.0, duree_parole_s: 2.31 });
        for (status, code) in [(422, "aucune_parole"), (503, "moteur_indisponible"), (413, "duree_max")] {
            let (e, n) = with_link(code, move |_, _| Answer::refusal(status, code), |l, s| (analyse(l, &p, b"x", 1.0, "").unwrap_err(), s.seen().len()));
            assert!(e.code() == code && n == 1);
        }
        let n = with_link("coupe-analyse", |_, _| Answer::cut(), |l, s| {
            assert!(analyse(l, &p, b"x", 1.0, "").is_err());
            s.seen().len()
        });
        assert_eq!(n, 1, "jamais payée deux fois");
    }
}
