//! Échanges HTTP par le curl du système, en sous-processus.
//!
//! L'adresse, les en-têtes et le corps JSON passent par l'entrée standard (`-K -`) : aucun secret n'apparaît
//! dans la liste des programmes. Aucune redirection n'est suivie.

use crate::{ApiError, Error, Origin, Result, Secret, CONTRACT};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::io::{Read, Seek, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, SystemTime};

pub(crate) const HEADER: &str = "X-DDD-Contrat-Rythmeo";
/// Langue de Rythmeo : DDD écrit ses phrases d'erreur dans celle-ci.
pub(crate) const LANGUAGE: &str = "fr";

/// Première version de curl essayée, celle de Windows 10.
const MIN_CURL: (u32, u32) = (7, 55);
/// Une réponse JSON plus longue que cela n'en est pas une.
const MAX_BODY: u64 = 32 << 20;

#[derive(Debug, Default)]
pub enum Body {
    #[default]
    None,
    Json(Value),
    /// Corps brut, écrit dans un fichier temporaire effacé ensuite.
    Raw(Vec<u8>),
    /// Formulaire : un fichier (champ, nom neutre, type, contenu), puis des champs de texte.
    Form { field: &'static str, name: &'static str, kind: &'static str, data: Vec<u8>, texts: Vec<(&'static str, String)> },
}

#[derive(Debug, Default)]
pub struct Request<'a> {
    pub method: &'static str,
    /// Chemin sous `/api/v1`.
    pub path: String,
    pub bearer: Option<&'a Secret>,
    pub headers: Vec<(&'static str, String)>,
    pub body: Body,
    pub cancel: Option<&'a AtomicBool>,
    /// Octets reçus d'un téléchargement.
    pub progress: Option<&'a AtomicU64>,
    /// Secret du corps, à ne jamais laisser dans un message.
    pub hide: Option<&'a Secret>,
    /// La réponse porte des jetons : elle ne passe pas par le disque.
    pub secret_reply: bool,
}

/// Où écrire un corps de réponse.
enum Sink {
    File,
    Memory,
    /// À la suite de ce fichier, qui a déjà tant d'octets.
    Append(PathBuf, u64),
}

impl<'a> Request<'a> {
    pub fn new(method: &'static str, path: impl Into<String>) -> Request<'a> {
        Request { method, path: path.into(), ..Default::default() }
    }
}

#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1.as_str())
    }
    pub fn json(&self) -> Result<Value> {
        serde_json::from_slice(&self.body).map_err(|_| Error::NotDdd)
    }
}

pub struct Client {
    curl: PathBuf,
    origin: Origin,
    agent: String,
    proxy: Option<String>,
    tmp: PathBuf,
}

impl Client {
    /// `cache` : dossier de travail de Rythmeo. `version` : celle de Rythmeo.
    pub fn new(origin: Origin, cache: &Path, version: &str, proxy: Option<&str>) -> Result<Client> {
        let curl = find_curl()?;
        check_curl(&curl)?;
        let proxy = proxy.map(str::trim).filter(|p| !p.is_empty()).map(check_proxy).transpose()?;
        let tmp = cache.join("tmp");
        clean_up(&tmp);
        Ok(Client { curl, origin, agent: format!("Rythmeo/{version} ({})", system()), proxy, tmp })
    }

    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    /// Réponse 2xx d'un serveur qui suit le contrat, ou une erreur.
    pub fn send(&self, r: &Request) -> Result<Response> {
        judge(self.exchange(r, if r.secret_reply { Sink::Memory } else { Sink::File })?)
    }

    /// Télécharge à la suite de `part`, déjà long de `have` octets. Une coupure garde ce qui est arrivé.
    pub fn fetch(&self, r: &Request, part: &Path, have: u64) -> Result<()> {
        judge(self.exchange(r, Sink::Append(part.into(), have))?).map(|_| ())
    }

    fn config(&self, r: &Request) -> Result<String> {
        let mut c = String::new();
        let mut put = |k: &str, v: &str| -> Result<()> {
            let _ = writeln!(c, "{k} = \"{}\"", quote(v)?);
            Ok(())
        };
        put("url", &format!("{}/api/v1{}", self.origin.as_str(), r.path))?;
        put("user-agent", &self.agent)?;
        put("header", "Accept: application/json")?;
        put("header", &format!("Accept-Language: {LANGUAGE}"))?;
        put("header", &format!("{HEADER}: {CONTRACT}"))?;
        if let Some(t) = r.bearer {
            put("header", &format!("Authorization: Bearer {}", t.expose()))?;
        }
        for (k, v) in &r.headers {
            put("header", &format!("{k}: {v}"))?;
        }
        if let Some(p) = &self.proxy {
            put("proxy", p)?;
        }
        match &r.body {
            Body::None => {}
            Body::Json(v) => {
                put("header", "Content-Type: application/json")?;
                put("data-raw", &ascii(&v.to_string()))?;
            }
            Body::Raw(_) => {
                put("header", "Content-Type: application/octet-stream")?;
                put("header", "Expect:")?;
                put("data-binary", "@morceau")?;
            }
            Body::Form { .. } => {
                put("header", &format!("Content-Type: multipart/form-data; boundary={}", form(&r.body).0))?;
                put("header", "Expect:")?;
                put("data-binary", "@morceau")?;
            }
        }
        Ok(c)
    }

    fn exchange(&self, r: &Request, sink: Sink) -> Result<Response> {
        let config = self.config(r)?;
        let dir = TempDir::new(&self.tmp)?;
        match &r.body {
            Body::Raw(b) => std::fs::write(dir.0.join("morceau"), b)?,
            Body::Form { .. } => std::fs::write(dir.0.join("morceau"), form(&r.body).1)?,
            _ => {}
        }
        let mut c = command(&self.curl);
        // Noms courts dans un dossier propre à l'échange : aucun chemin personnel en argument.
        c.current_dir(&dir.0);
        c.args(["-q", "-sS", "-g", "--max-redirs", "0", "--tlsv1.2", "--connect-timeout", "20", "--proto"]);
        c.arg(if self.origin.is_https() { "=https" } else { "=http" });
        c.args(["-X", r.method, "-D", "tetes"]);
        // Le statut arrive en dernière ligne de la sortie, après le corps s'il y passe aussi.
        match sink {
            Sink::Memory => c.args(["-w", "\\n%{http_code}"]),
            _ => c.args(["-o", "corps", "-w", "\\n%{http_code}"]),
        };
        match (&r.body, &sink) {
            (Body::Raw(_), _) | (_, Sink::Append(..)) => c.args(["--speed-limit", "1", "--speed-time", "60"]),
            _ => c.args(["--max-time", "120"]),
        };
        c.args(["-K", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| Error::Curl(format!("curl n'a pas pu démarrer : {e}")))?;
        if let Some(mut i) = child.stdin.take() {
            let _ = i.write_all(config.as_bytes());
        }
        // Lues pendant l'échange : une réponse plus longue que le tuyau bloquerait curl.
        let reader = |s: Option<Box<dyn Read + Send>>, max: u64| std::thread::spawn(move || {
            let mut v = Vec::new();
            if let Some(mut s) = s {
                let _ = s.by_ref().take(max).read_to_end(&mut v);
                let _ = std::io::copy(&mut s, &mut std::io::sink());
            }
            v
        });
        let out = reader(child.stdout.take().map(|s| Box::new(s) as _), 1 << 20);
        let err = reader(child.stderr.take().map(|s| Box::new(s) as _), 20_000);
        let corps = dir.0.join("corps");
        let status = loop {
            if let Some(s) = child.try_wait()? {
                break s;
            }
            if r.cancel.is_some_and(|c| c.load(Relaxed)) {
                let _ = child.kill();
                let _ = child.wait();
                self.keep(&sink, &dir.0)?;
                return Err(Error::Cancelled);
            }
            if let (Sink::Append(_, have), Some(p)) = (&sink, r.progress) {
                p.store(have + std::fs::metadata(&corps).map_or(0, |m| m.len()), Relaxed);
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let (mut out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
        if !status.success() {
            self.keep(&sink, &dir.0)?;
            let secrets: Vec<&str> = r.bearer.iter().chain(&r.hide).map(|b| b.expose()).collect();
            return Err(Error::Network { code: status.code().unwrap_or(-1), text: mask(&String::from_utf8_lossy(&err), &secrets) });
        }
        let cut = out.iter().rposition(|b| *b == b'\n').ok_or(Error::NotDdd)?;
        let status = String::from_utf8_lossy(&out[cut + 1..]).trim().parse().map_err(|_| Error::NotDdd)?;
        out.truncate(cut);
        let mut body = out;
        match sink {
            Sink::Memory => {}
            Sink::Append(..) if (200..300).contains(&status) => self.keep(&sink, &dir.0)?,
            _ => if let Ok(f) = std::fs::File::open(&corps) {
                if f.metadata()?.len() > MAX_BODY {
                    return Err(Error::NotDdd);
                }
                f.take(MAX_BODY).read_to_end(&mut body)?;
            },
        }
        Ok(Response { status, headers: headers(&std::fs::read(dir.0.join("tetes")).unwrap_or_default()), body })
    }

    /// Ajoute au téléchargement ce qui est arrivé, si c'est bien la suite et qu'elle vient de DDD.
    fn keep(&self, sink: &Sink, dir: &Path) -> Result<()> {
        let Sink::Append(part, have) = sink else { return Ok(()) };
        let raw = std::fs::read(dir.join("tetes")).unwrap_or_default();
        let a = Response { status: status_line(&raw), headers: headers(&raw), body: vec![] };
        let Ok(mut corps) = std::fs::File::open(dir.join("corps")) else { return Ok(()) };
        if a.header(HEADER) != Some(CONTRACT) {
            return Ok(());
        }
        let range = a.header("Content-Range").and_then(|s| s.strip_prefix("bytes ")?.split('-').next()?.parse::<u64>().ok());
        let mut f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(part)?;
        match a.status {
            206 if range == Some(*have) => f.set_len(*have)?,
            // Le serveur reprend du début.
            200 => f.set_len(0)?,
            _ => return Ok(()),
        }
        f.seek(std::io::SeekFrom::End(0))?;
        std::io::copy(&mut corps, &mut f)?;
        Ok(())
    }
}

/// La règle du contrat : une réussite porte l'en-tête, une autre version est refusée, sauf « Mettez Rythmeo à jour ».
fn judge(a: Response) -> Result<Response> {
    let contract = a.header(HEADER).map(str::to_string);
    let refusal = || Err(Error::Api(Box::new(ApiError::new(&a))));
    match contract.as_deref() {
        // Une page d'erreur peut venir d'un relais placé devant DDD : elle n'est pas prise pour une réussite.
        None if a.status < 400 => Err(Error::NotDdd),
        Some(c) if c != CONTRACT && !(a.status == 426 && ApiError::new(&a).code == "contrat_perime") => Err(Error::Contract(c.chars().take(20).collect())),
        _ => match a.status {
            200..=299 => Ok(a),
            300..=399 => Err(Error::NotDdd),
            _ => refusal(),
        },
    }
}

/// Statut de la dernière réponse.
fn status_line(raw: &[u8]) -> u16 {
    String::from_utf8_lossy(raw).lines().rfind(|l| l.starts_with("HTTP/")).and_then(|l| l.split(' ').nth(1)?.parse().ok()).unwrap_or(0)
}

/// En-têtes de la dernière réponse : un relais ou un « 100 Continue » en ajoute avant elle.
fn headers(raw: &[u8]) -> Vec<(String, String)> {
    let mut v = Vec::new();
    for l in String::from_utf8_lossy(raw).lines() {
        if l.starts_with("HTTP/") {
            v.clear();
        } else if let Some((k, x)) = l.split_once(':') {
            v.push((k.trim().to_string(), x.trim().to_string()));
        }
    }
    v
}

/// Valeur entre guillemets d'un fichier de configuration de curl.
fn quote(v: &str) -> Result<String> {
    if v.chars().any(char::is_control) {
        return Err(Error::Invalid("Caractère interdit dans une requête.".into()));
    }
    Ok(v.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Limite et corps d'un formulaire. Le même formulaire donne toujours les mêmes octets.
fn form(body: &Body) -> (String, Vec<u8>) {
    let Body::Form { field, name, kind, data, texts } = body else { return Default::default() };
    let mut sum = Sha256::new();
    sum.update(data);
    texts.iter().for_each(|t| sum.update(t.1.as_bytes()));
    let mark = "rythmeo-".to_string() + &sum.finalize()[..16].iter().map(|b| format!("{b:02x}")).collect::<String>();
    let mut out = format!("--{mark}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: {kind}\r\n\r\n").into_bytes();
    out.extend_from_slice(data);
    for (k, v) in texts {
        out.extend(format!("\r\n--{mark}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{}", ascii(v)).into_bytes());
    }
    out.extend(format!("\r\n--{mark}--\r\n").into_bytes());
    (mark, out)
}

/// Le même JSON, en ASCII : l'encodage de curl n'entre plus en jeu.
fn ascii(json: &str) -> String {
    let mut o = String::with_capacity(json.len());
    for c in json.chars() {
        if c.is_ascii() && c != '\u{7f}' {
            o.push(c);
        } else {
            for u in c.encode_utf16(&mut [0; 2]) {
                let _ = write!(o, "\\u{u:04x}");
            }
        }
    }
    o
}

/// Texte de curl sans jeton, sur une ligne, limité.
fn mask(text: &str, secrets: &[&str]) -> String {
    let mut t = text.to_string();
    for s in secrets.iter().filter(|s| !s.is_empty()) {
        t = t.replace(s, "•••");
    }
    // Les jetons que cette requête ne connaît pas : « ddda_… » et les JWT.
    for start in ["ddda_", "eyJ"] {
        while let Some(i) = t.find(start) {
            let n = t[i..].find(|c: char| !(c.is_ascii_alphanumeric() || "_-.".contains(c))).unwrap_or(t.len() - i);
            t.replace_range(i..i + n, "•••");
        }
    }
    t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect()
}

fn check_proxy(p: &str) -> Result<String> {
    let ok = ["http://", "https://", "socks5://", "socks5h://"].iter().any(|s| p.starts_with(s)) && !p.contains('@') && !p.chars().any(char::is_control);
    if ok { Ok(p.into()) } else { Err(Error::Invalid("Proxy : adresse en http://, https:// ou socks5://, sans nom ni mot de passe.".into())) }
}

/// Système annoncé au serveur.
pub fn system() -> &'static str {
    #[cfg(windows)]
    {
        let build = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion").ok()
            .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber").ok()).and_then(|s| s.parse::<u32>().ok());
        if build.is_some_and(|b| b >= 22000) { "windows-11" } else { "windows-10" }
    }
    #[cfg(not(windows))]
    if cfg!(target_os = "macos") { "macos" } else { "linux" }
}

fn command(curl: &Path) -> Command {
    let mut c = Command::new(curl);
    // Écrirait les clés de chiffrement dans un fichier.
    c.env_remove("SSLKEYLOGFILE");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

/// Celui du système, par son chemin complet.
fn find_curl() -> Result<PathBuf> {
    let places: Vec<PathBuf> = if cfg!(windows) {
        vec![PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32").join("curl.exe")]
    } else {
        ["/usr/bin/curl", "/bin/curl", "/usr/local/bin/curl"].map(PathBuf::from).to_vec()
    };
    places.into_iter().find(|p| p.is_file()).ok_or_else(|| Error::Curl("curl est introuvable sur cet ordinateur.".into()))
}

fn check_curl(curl: &Path) -> Result<()> {
    let out = command(curl).args(["-q", "--version"]).stdin(Stdio::null()).stderr(Stdio::null()).output()
        .map_err(|e| Error::Curl(format!("curl n'a pas pu démarrer : {e}")))?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    if usable(&text) { Ok(()) } else { Err(Error::Curl("Le curl de cet ordinateur est trop ancien, ou ne connaît pas https.".into())) }
}

fn usable(version: &str) -> bool {
    let n: Vec<u32> = version.split_whitespace().nth(1).unwrap_or("").split('.').map_while(|s| s.parse().ok()).collect();
    let https = version.lines().any(|l| l.strip_prefix("Protocols:").is_some_and(|p| p.split_whitespace().any(|p| p == "https")));
    n.len() >= 2 && (n[0], n[1]) >= MIN_CURL && https
}

/// Dossier d'un échange, effacé avec ce qu'il contient.
struct TempDir(PathBuf);

impl TempDir {
    fn new(base: &Path) -> Result<TempDir> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(base)?;
        loop {
            let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
            let d = base.join(format!("{}-{}-{nanos:x}", std::process::id(), NEXT.fetch_add(1, Relaxed)));
            #[allow(unused_mut)]
            let mut b = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                b.mode(0o700);
            }
            match b.create(&d) {
                Ok(()) => return Ok(TempDir(d)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Restes d'un arrêt brutal. Les échanges des autres fenêtres sont plus récents.
fn clean_up(tmp: &Path) {
    for e in std::fs::read_dir(tmp).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d > Duration::from_secs(3600));
        if old {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{Answer, Server};
    use crate::test_dir;
    use serde_json::json;

    fn client(s: &Server, dir: &Path) -> Client {
        Client::new(s.origin(), dir, "0.6.0", None).unwrap()
    }

    #[test]
    fn requests_reach_the_server_whole() {
        let s = Server::start(|_, _| Answer::json(200, json!({"ok": "é"})));
        let d = test_dir("http");
        let c = client(&s, &d);
        let tok = Secret::new("ddda_se\"cret\\x");
        let r = Request {
            bearer: Some(&tok),
            headers: vec![("X-Sha256", "abc".into())],
            body: Body::Json(json!({"nom": "Zoé \"1\" \\ 🎬\n\t@x"})),
            ..Request::new("POST", "/envois")
        };
        let a = c.send(&r).unwrap();
        assert_eq!((a.status, a.json().unwrap()["ok"].as_str()), (200, Some("é")));
        let q = &s.seen()[0];
        assert_eq!((q.method.as_str(), q.path.as_str()), ("POST", "/api/v1/envois"));
        assert_eq!(q.header("authorization"), Some("Bearer ddda_se\"cret\\x"));
        assert_eq!((q.header("x-sha256"), q.header("content-type")), (Some("abc"), Some("application/json")));
        assert_eq!(q.header("user-agent"), Some(format!("Rythmeo/0.6.0 ({})", system()).as_str()));
        assert_eq!(serde_json::from_slice::<Value>(&q.body).unwrap(), json!({"nom": "Zoé \"1\" \\ 🎬\n\t@x"}));
        let raw: Vec<u8> = (0..300_000u32).map(|i| (i * 7) as u8).collect();
        c.send(&Request { body: Body::Raw(raw.clone()), ..Request::new("PUT", "/x[1]{a}") }).unwrap();
        let q = &s.seen()[1];
        assert!(q.method == "PUT" && q.body == raw && q.path.ends_with("/x[1]{a}"));
        for m in ["GET", "DELETE"] {
            c.send(&Request::new(m, "/y")).unwrap();
            assert_eq!(s.seen().last().unwrap().method, m);
        }
        assert_eq!(std::fs::read_dir(d.join("tmp")).unwrap().count(), 0, "rien ne reste sur le disque");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn refusals_are_read() {
        let s = Server::start(|q, _| match q.path.rsplit('/').next().unwrap() {
            "quota" => Answer::json(402, json!({"detail": "Plafond", "code": "x"})).with("X-Quota-Atteint", "travaux").with("X-Limite-De", "proprietaire"),
            "offre" => Answer::json(402, json!({"detail": "Offre"})).with("X-Fonctionnalite-Requise", "rythmeo"),
            "attente" => Answer::json(429, json!({"detail": "Trop"})).with("Retry-After", "7"),
            "relais" => Answer::bare(502, b"<html>"),
            "perime" => Answer::refusal(426, "contrat_perime").with(HEADER, "3"),
            "perime2" => Answer::bare(426, b"{\"code\":\"contrat_perime\",\"detail\":\"MAJ\"}").with(HEADER, "2"),
            "date" => Answer::bare(429, b"<html>").with("Retry-After", "Wed, 21 Oct 2065 07:28:00 GMT"),
            "menteur" => Answer::bare(403, b"{\"detail\":\"<b>html</b>\",\"code\":\"x\"}"),
            "liste" => Answer::json(422, json!({"detail": [{"loc": ["x"]}]})),
            "ailleurs" => Answer::bare(302, b"").with("Location", "/api/v1/ok"),
            "page" => Answer::bare(200, b"<html>"),
            "deux" => Answer::bare(200, b"{}").with("X-DDD-Contrat-Rythmeo", "2"),
            _ => Answer::json(200, json!({})),
        });
        let d = test_dir("refus");
        let c = client(&s, &d);
        let get = |p: &str| c.send(&Request::new("GET", format!("/{p}")));
        let e = get("quota").unwrap_err();
        let a = e.api().unwrap();
        assert!(a.status == 402 && a.code == "x" && a.owner_limit && a.quota.as_deref() == Some("travaux") && e.to_string() == "Plafond");
        assert_eq!(get("offre").unwrap_err().api().unwrap().feature.as_deref(), Some("rythmeo"));
        assert_eq!(get("attente").unwrap_err().api().unwrap().retry_after, Some(7));
        assert_eq!(get("relais").unwrap_err().to_string(), "DDD a répondu 502.");
        assert_eq!(get("liste").unwrap_err().status(), 422);
        for p in ["perime", "perime2"] {
            assert_eq!(get(p).unwrap_err().code(), "contrat_perime", "quelle que soit la version annoncée");
        }
        assert!(get("date").unwrap_err().api().unwrap().retry_after == Some(86_400));
        let e = get("menteur").unwrap_err();
        assert!(e.status() == 403 && e.code().is_empty() && e.to_string() == "DDD a répondu 403.", "son corps n'est pas lu");
        assert!(s.seen().iter().all(|q| q.header(HEADER) == Some(CONTRACT) && q.header("Accept-Language") == Some("fr")));
        assert!(matches!(get("ailleurs"), Err(Error::NotDdd)), "aucune redirection");
        assert_eq!(s.seen().last().unwrap().path, "/api/v1/ailleurs");
        assert!(matches!(get("page"), Err(Error::NotDdd)));
        assert!(matches!(get("deux"), Err(Error::Contract(v)) if v == "2"));
        assert!(get("ok").is_ok());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn tokens_stay_off_the_disk_and_forms_are_whole() {
        let d = test_dir("jetons");
        let tmp = d.join("tmp");
        let s = Server::start(move |_, _| {
            let names: Vec<String> = std::fs::read_dir(&tmp).unwrap().flatten().flat_map(|e| std::fs::read_dir(e.path()).unwrap().flatten())
                .map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            Answer::json(200, json!({"vu": names, "long": "x".repeat(200_000), "fin": "é\n"}))
        });
        let c = client(&s, &d);
        let a = c.send(&Request { secret_reply: true, ..Request::new("POST", "/appareils/jeton") }).unwrap().json().unwrap();
        assert!(a["long"].as_str().unwrap().len() == 200_000 && a["fin"] == "é\n");
        assert!(!a["vu"].as_array().unwrap().iter().any(|n| n == "corps"), "{}", a["vu"]);
        let body = || Body::Form { field: "prise", name: "prise.wav", kind: "audio/wav", data: vec![1, 2, 3, 10, 13, 0], texts: vec![("attendu", json!({"texte": "@é;\"x\\"}).to_string())] };
        for _ in 0..2 {
            c.send(&Request { body: body(), ..Request::new("POST", "/f") }).unwrap();
        }
        let seen = s.seen();
        let q = seen.last().unwrap();
        assert!(seen[seen.len() - 2].body == q.body && q.header("content-type").unwrap().starts_with("multipart/form-data; boundary=rythmeo-"), "toujours les mêmes octets");
        let part = |n: &str| crate::fake::part(q, n).unwrap();
        assert_eq!(part("prise"), (Some("prise.wav".into()), vec![1, 2, 3, 10, 13, 0]));
        assert_eq!(serde_json::from_slice::<Value>(&part("attendu").1).unwrap(), json!({"texte": "@é;\"x\\"}));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn downloads_go_on_where_they_stopped() {
        let whole: Vec<u8> = (0..50_000u32).map(|i| (i * 7 / 3) as u8).collect();
        let w = whole.clone();
        let s = Server::start(move |q, i| {
            let from = q.header("range").and_then(|r| r.strip_prefix("bytes=")?.strip_suffix('-')?.parse::<usize>().ok());
            match (i, from) {
                (0, _) => Answer::raw(200, &w).with(HEADER, "1").truncated(20_000),
                (1, Some(f)) => Answer::raw(206, &w[f..]).with(HEADER, "1").with("Content-Range", &format!("bytes {f}-49999/50000")).truncated(10_000),
                (2, _) => Answer::bare(502, b"<html>"),
                (3, _) => Answer::raw(206, &w[5..]).with(HEADER, "1").with("Content-Range", "bytes 5-49999/50000"),
                (4, Some(f)) => Answer::raw(206, &w[f..]).with(HEADER, "1").with("Content-Range", &format!("bytes {f}-49999/50000")),
                _ => Answer::raw(200, &w).with(HEADER, "1"),
            }
        });
        let d = test_dir("suite");
        let (c, part) = (client(&s, &d), d.join("x.part"));
        let len = || std::fs::metadata(&part).map_or(0, |m| m.len());
        let get = || {
            let have = len();
            let headers = if have > 0 { vec![("Range", format!("bytes={have}-"))] } else { vec![] };
            c.fetch(&Request { headers, ..Request::new("GET", "/r") }, &part, have)
        };
        assert!(matches!(get(), Err(Error::Network { .. })) && len() == 20_000);
        assert!(get().is_err() && len() == 30_000);
        assert!(get().is_err() && len() == 30_000, "une page d'erreur n'entre pas dans le fichier");
        get().unwrap();
        assert_eq!(len(), 30_000, "une suite qui n'est pas la bonne non plus");
        get().unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), whole);
        get().unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), whole, "envoyé en entier, il remplace");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn cuts_and_cancels_are_told() {
        let s = Server::start(|q, _| if q.path.ends_with("long") { Answer::late(10_000) } else { Answer::cut() });
        let d = test_dir("coupure");
        let c = client(&s, &d);
        let tok = Secret::new("ddda_tres-secret");
        match c.send(&Request { bearer: Some(&tok), ..Request::new("GET", "/coupe") }) {
            Err(Error::Network { text, .. }) => assert!(!text.contains("secret") && !text.is_empty(), "{text}"),
            r => panic!("{r:?}"),
        }
        let stop = AtomicBool::new(false);
        std::thread::scope(|x| {
            x.spawn(|| {
                std::thread::sleep(Duration::from_millis(400));
                stop.store(true, Relaxed);
            });
            let t = std::time::Instant::now();
            let r = c.send(&Request { cancel: Some(&stop), ..Request::new("GET", "/long") });
            assert!(matches!(r, Err(Error::Cancelled)) && t.elapsed() < Duration::from_secs(3));
        });
        assert_eq!(std::fs::read_dir(d.join("tmp")).unwrap().count(), 0);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn nothing_secret_in_arguments_or_messages() {
        assert_eq!(mask("curl: (6) ddda_ab-C.9, eyJhbGciOi.J9_x !\n fin X", &["X"]), "curl: (6) •••, ••• ! fin •••");
        assert!(quote("a\nurl = \"http://x\"").is_err(), "une valeur ne peut pas ajouter une option");
        assert_eq!(quote("a\"b\\").unwrap(), "a\\\"b\\\\");
        assert_eq!(format!("{:?}", Secret::new("abc")), "•••");
        let c = Client {
            curl: "x".into(), origin: Origin::parse("https://ddd.example").unwrap(), agent: "a".into(), proxy: Some("http://p:1".into()), tmp: "x".into(),
        };
        let t = Secret::new("jeton");
        let k = c.config(&Request { bearer: Some(&t), body: Body::Json(json!({"refresh_token": "é"})), ..Request::new("POST", "/a") }).unwrap();
        assert!(k.contains("url = \"https://ddd.example/api/v1/a\"\n") && k.contains("Bearer jeton") && k.contains("proxy = \"http://p:1\""), "{k}");
        assert!(k.contains("data-raw = \"{\\\"refresh_token\\\":\\\"\\\\u00e9\\\"}\"") && k.is_ascii(), "{k}");
        assert!(c.config(&Request { headers: vec![("X", "a\r\nY: b".into())], ..Request::new("GET", "/") }).is_err());
    }

    #[test]
    fn settings_are_checked() {
        assert!(check_proxy("http://proxy:3128").is_ok() && check_proxy("socks5h://p:1").is_ok());
        for bad in ["proxy:3128", "http://moi:mdp@proxy", "http://p\nurl=x", "file:///x"] {
            assert!(check_proxy(bad).is_err(), "{bad}");
        }
        assert!(usable("curl 8.22.0 (Windows) libcurl\nProtocols: file http https\n") && usable("curl 7.55.1 (x)\nProtocols: https"));
        for bad in ["", "curl 7.54.0 (x)\nProtocols: https", "curl 8.0.1\nProtocols: http", "wget 9.9\n"] {
            assert!(!usable(bad), "{bad}");
        }
        let h = headers(b"HTTP/1.1 100 Continue\r\nA: 1\r\n\r\nHTTP/2 200\r\nretry-after: 3\r\nX: a:b\r\n\r\n");
        assert_eq!(h, [("retry-after".into(), "3".into()), ("X".into(), "a:b".into())] as [(String, String); 2]);
    }
}
