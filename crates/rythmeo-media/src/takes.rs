//! Prises de voix : base de travail locale, jumelle à côté du document (voir `docs/prises.md`).

use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Row};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const VERSION: i32 = 1;
const APPLICATION: i32 = 0x5279_5072; // « RyPr »

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Proposed,
    Redo,
    Approved,
}

impl Status {
    pub const ALL: [Status; 3] = [Status::Proposed, Status::Redo, Status::Approved];
    pub fn label(self) -> &'static str {
        match self {
            Status::Proposed => "proposée",
            Status::Redo => "à reprendre",
            Status::Approved => "validée",
        }
    }
    fn code(self) -> i64 {
        self as i64
    }
    fn from_code(n: i64) -> Self {
        Self::ALL.get(n as usize).copied().unwrap_or(Status::Proposed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Recording,
    Ready,
    Trashed,
    /// Le son est effacé ; la ligne reste, pour que la jumelle l'efface aussi.
    Purged,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    pub id: String,
    pub role: String,
    pub role_name: String,
    pub number: i64,
    /// Instant du premier échantillon, en secondes depuis la première image du film.
    pub start: f64,
    /// Passage visé, sans l'élan.
    pub from: f64,
    pub to: f64,
    pub rate: u32,
    pub frames: u64,
    pub status: Status,
    pub kept: bool,
    /// Réglage fin, en millisecondes.
    pub nudge: i64,
    /// Phrases du rôle dans le passage.
    pub parts: Vec<(f64, f64)>,
    /// Défauts relevés, séparés par des virgules ; vide si rien ou pas encore analysé.
    pub issues: String,
    pub lufs: Option<f64>,
    pub peak: Option<f64>,
    pub created: i64,
    pub touched: i64,
    pub state: State,
}

/// Début du rôle d'une voix libre, enregistrée hors des phrases ; l'identifiant du rôle suit, s'il y en a un.
/// Aucun rôle d'un document ne commence par une étoile : aucune phrase ne prend ces voix pour les siennes.
pub const FREE: &str = "*libre";

/// Vrai pour un même passage : au moins la moitié du plus court. Deux voisines qui se mordent un peu restent deux passages.
fn same_place(a: (f64, f64), b: (f64, f64)) -> bool {
    a.0 < b.1 && b.0 < a.1 && 2.0 * (a.1.min(b.1) - a.0.max(b.0)) >= (a.1 - a.0).min(b.1 - b.0)
}

impl Take {
    pub fn overlaps(&self, from: f64, to: f64) -> bool {
        same_place((self.from, self.to), (from, to))
    }
    /// Vrai si une phrase à cet endroit est l'une de celles de la prise.
    pub fn covers(&self, from: f64, to: f64) -> bool {
        if self.parts.is_empty() { self.overlaps(from, to) } else { self.parts.iter().any(|p| same_place(*p, (from, to))) }
    }
    pub fn duration(&self) -> f64 {
        self.frames as f64 / self.rate.max(1) as f64
    }
    pub fn is_free(&self) -> bool {
        self.role.starts_with(FREE)
    }
    /// Une voix libre s'ouvre sans fin (`to` = `from`) : elle dure autant que son son.
    fn close(&mut self) {
        if self.to <= self.from {
            self.to = (self.start + self.duration()).max(self.from + 0.01);
        }
    }
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

const COLUMNS: &str = "id, role, role_name, number, start, t_from, t_to, rate, frames, status, kept, nudge, parts, issues, lufs, peak, created, touched, state";

fn read(r: &Row) -> rusqlite::Result<Take> {
    let parts: String = r.get(12)?;
    Ok(Take {
        id: r.get(0)?, role: r.get(1)?, role_name: r.get(2)?, number: r.get(3)?, start: r.get(4)?, from: r.get(5)?, to: r.get(6)?,
        rate: r.get(7)?, frames: r.get::<_, i64>(8)? as u64, status: Status::from_code(r.get(9)?), kept: r.get(10)?, nudge: r.get(11)?,
        parts: parts.split(';').filter_map(|p| p.split_once(':')).filter_map(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).collect(),
        issues: r.get(13)?, lufs: r.get(14)?, peak: r.get(15)?, created: r.get(16)?, touched: r.get(17)?,
        state: [State::Recording, State::Ready, State::Trashed, State::Purged].get(r.get::<_, i64>(18)? as usize).copied().unwrap_or(State::Trashed),
    })
}

fn parts_text(parts: &[(f64, f64)]) -> String {
    parts.iter().map(|(a, b)| format!("{a:.4}:{b:.4}")).collect::<Vec<_>>().join(";")
}

fn insert(db: &Connection, t: &Take) -> rusqlite::Result<()> {
    db.execute(&format!("insert into take ({COLUMNS}) values (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)"), params![
        t.id, t.role, t.role_name, t.number, t.start, t.from, t.to, t.rate, t.frames as i64, t.status.code(), t.kept, t.nudge,
        parts_text(&t.parts), t.issues, t.lufs, t.peak, t.created, t.touched, t.state as i64
    ])?;
    Ok(())
}

fn say(e: rusqlite::Error) -> String {
    e.to_string()
}

/// Ouvre une base, en la créant au besoin. `twin` : base du projet, écrite sans fichiers annexes.
fn connect(path: &Path, twin: bool) -> Result<Connection, String> {
    let db = Connection::open(path).map_err(say)?;
    let open = || -> rusqlite::Result<Option<String>> {
        db.busy_timeout(Duration::from_secs(15))?;
        let version: i32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > VERSION {
            return Ok(Some("Ces prises viennent d'une version plus récente de Rythmeo.".into()));
        }
        if version == 0 {
            let tables: i64 = db.query_row("select count(*) from sqlite_master", [], |r| r.get(0))?;
            let app: i32 = db.pragma_query_value(None, "application_id", |r| r.get(0))?;
            if tables > 0 && app != APPLICATION {
                return Ok(Some("Ce fichier n'est pas une base de prises.".into()));
            }
            db.pragma_update(None, "page_size", 16384)?;
        }
        db.pragma_update(None, "journal_mode", if twin { "delete" } else { "wal" })?;
        db.pragma_update(None, "synchronous", "full")?;
        if version == 0 {
            db.execute_batch(&format!("begin immediate;
                create table if not exists meta (key text primary key, value text not null);
                create table if not exists take (id text primary key, role text not null, role_name text not null, number integer not null, start real not null,
                    t_from real not null, t_to real not null, rate integer not null, frames integer not null, status integer not null, kept integer not null,
                    nudge integer not null, parts text not null, issues text not null, lufs real, peak real, created integer not null,
                    touched integer not null, state integer not null);
                create table if not exists chunk (take text not null, offset integer not null, frames integer not null, crc integer not null, sound blob not null);
                create unique index if not exists chunk_place on chunk (take, offset);
                pragma application_id = {APPLICATION}; pragma user_version = {VERSION}; commit;"))?;
        }
        // À part des prises : une version plus ancienne ne la voit pas.
        db.execute_batch("create table if not exists analysis (take text primary key, result text not null);
            create table if not exists actor (take text primary key, name text not null);
            create table if not exists said (take text primary key, text text not null)")?;
        Ok(None)
    };
    match open().map_err(say)? {
        Some(e) => Err(e),
        None => Ok(db),
    }
}

fn healthy(db: &Connection) -> bool {
    db.query_row("pragma quick_check(1)", [], |r| r.get::<_, String>(0)).is_ok_and(|s| s == "ok")
}

fn meta(db: &Connection, key: &str) -> Option<String> {
    db.query_row("select value from meta where key = ?1", [key], |r| r.get(0)).optional().ok().flatten()
}

fn set_meta(db: &Connection, key: &str, value: &str) -> Result<(), String> {
    db.execute("insert into meta (key, value) values (?1, ?2) on conflict (key) do update set value = excluded.value", [key, value]).map_err(say)?;
    Ok(())
}

pub fn new_id() -> String {
    Connection::open_in_memory().and_then(|d| d.query_row("select lower(hex(randomblob(16)))", [], |r| r.get(0))).unwrap_or_else(|_| format!("{:032x}", now()))
}

/// Prises d'une base, sans celles dont le son est effacé.
fn list(db: &Connection) -> rusqlite::Result<Vec<Take>> {
    let mut q = db.prepare(&format!("select {COLUMNS} from take where state < 3 order by t_from, number, created"))?;
    let v = q.query_map([], read)?.collect();
    v
}

/// Nombre d'échantillons réellement présents.
fn stored(db: &Connection, id: &str) -> rusqlite::Result<i64> {
    db.query_row("select coalesce(sum(frames), 0) from chunk where take = ?1", [id], |r| r.get(0))
}

/// Ajoute à `to` ce que `from` a de plus ou de plus récent. Une transaction par prise ; une prise illisible n'arrête pas les autres.
/// Renvoie le nombre de prises qui n'ont pas pu être copiées.
fn merge(from: &Connection, to: &mut Connection) -> Result<usize, String> {
    let mut q = from.prepare(&format!("select {COLUMNS} from take where state > 0")).map_err(say)?;
    let takes: Vec<Take> = q.query_map([], read).map_err(say)?.map_while(Result::ok).collect();
    let mut lost = 0;
    for t in takes {
        if let Err(e) = merge_take(from, to, &t) {
            // Une destination pleine ou débranchée n'est pas une prise abîmée.
            if to.execute_batch("begin immediate; rollback").is_err() {
                return Err(e);
            }
            lost += 1;
        }
    }
    let _ = merge_analyses(from, to);
    Ok(lost)
}

/// Analyses et comédiens que l'autre base n'a pas. De deux analyses, la plus longue : une boucle s'analyse ligne par ligne.
fn merge_analyses(from: &Connection, to: &Connection) -> rusqlite::Result<()> {
    let mut q = from.prepare("select take, result from analysis")?;
    let rows: Vec<(String, String)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    for (take, result) in rows {
        let same: Option<String> = to.query_row("select result from analysis where take = ?1", [&take], |r| r.get(0)).optional()?;
        if same.is_none_or(|s| s.len() < result.len()) {
            to.execute("insert or replace into analysis select ?1, ?2 where exists (select 1 from take where id = ?1 and state < 3)", [&take, &result])?;
        }
    }
    let mut q = from.prepare("select take, name from actor")?;
    let rows: Vec<(String, String)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    for (take, name) in rows {
        to.execute("insert or ignore into actor select ?1, ?2 where exists (select 1 from take where id = ?1 and state < 3)", [&take, &name])?;
    }
    // Le texte dit à la prise ; s'il a été confirmé des deux côtés, celui d'ici reste.
    let mut q = from.prepare("select take, text from said")?;
    let rows: Vec<(String, String)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    for (take, text) in rows {
        to.execute("insert or ignore into said select ?1, ?2 where exists (select 1 from take where id = ?1 and state < 3)", [&take, &text])?;
    }
    for table in ["analysis", "actor", "said"] {
        to.execute(&format!("delete from {table} where take in (select id from take where state = 3)"), [])?;
    }
    Ok(())
}

fn merge_take(from: &Connection, to: &mut Connection, t: &Take) -> Result<(), String> {
    let known: Option<i64> = to.query_row("select touched from take where id = ?1", [&t.id], |r| r.get(0)).optional().map_err(say)?;
    let sound = matches!(t.state, State::Ready | State::Trashed)
        && stored(to, &t.id).map_err(say)? < stored(from, &t.id).map_err(say)?
        // Effacée ici depuis : on ne la ressuscite pas.
        && !to.query_row("select state = 3 and touched >= ?2 from take where id = ?1", params![t.id, t.touched], |r| r.get::<_, bool>(0)).optional().map_err(say)?.unwrap_or(false);
    let newer = known.is_none_or(|k| k < t.touched);
    if !sound && !newer {
        return Ok(());
    }
    let tx = to.transaction().map_err(say)?;
    if newer {
        tx.execute("delete from take where id = ?1", [&t.id]).map_err(say)?;
        insert(&tx, t).map_err(say)?;
        if t.state == State::Purged {
            tx.execute("delete from chunk where take = ?1", [&t.id]).map_err(say)?;
        }
    }
    if sound {
        let mut q = from.prepare("select offset, frames, crc, sound from chunk where take = ?1 order by offset").map_err(say)?;
        let mut rows = q.query([&t.id]).map_err(say)?;
        while let Some(r) = rows.next().map_err(say)? {
            let (offset, frames, crc, b): (i64, i64, u32, Vec<u8>) = (r.get(0).map_err(say)?, r.get(1).map_err(say)?, r.get(2).map_err(say)?, r.get(3).map_err(say)?);
            // Un morceau abîmé ne remplace ni ne complète rien.
            if crc32fast::hash(&b) == crc {
                tx.execute("insert or ignore into chunk values (?1, ?2, ?3, ?4, ?5)", params![t.id, offset, frames, crc, b]).map_err(say)?;
            }
        }
    }
    tx.commit().map_err(say)
}

/// Une seule prise retenue par rôle et par instant : la plus récente l'emporte.
fn one_kept(db: &Connection) -> Result<(), String> {
    let mut kept: Vec<Take> = list(db).map_err(say)?.into_iter().filter(|t| t.kept && t.state == State::Ready).collect();
    kept.sort_by_key(|t| -t.touched);
    let mut done: Vec<Take> = Vec::new();
    for t in kept {
        if done.iter().any(|d| d.role == t.role && d.overlaps(t.from, t.to)) {
            db.execute("update take set kept = 0, touched = ?2 where id = ?1", params![t.id, now()]).map_err(say)?;
        } else {
            done.push(t);
        }
    }
    Ok(())
}

/// Nom libre voisin de `path`.
fn aside(path: &Path, word: &str) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    (1..).map(|n| path.with_file_name(if n == 1 { format!("{stem} ({word}).prises") } else { format!("{stem} ({word} {n}).prises") }))
        .find(|p| !p.exists()).unwrap()
}

fn set_aside(path: &Path, word: &str) -> Result<PathBuf, String> {
    let to = aside(path, word);
    std::fs::rename(path, &to).map_err(|e| e.to_string())?;
    // Le journal d'une base coupée l'accompagne, sans quoi il serait appliqué à la suivante.
    for s in ["-wal", "-journal", "-shm"] {
        let name = |p: &Path| PathBuf::from(format!("{}{s}", p.display()));
        if name(path).exists() {
            let _ = std::fs::rename(name(path), name(&to));
        }
    }
    Ok(to)
}

/// Dossier de secours quand celui des données refuse l'écriture.
fn last_resort() -> PathBuf {
    std::env::temp_dir().join("Rythmeo Secours")
}

/// Base du projet pour un document.
pub fn side_of(doc: &Path) -> PathBuf {
    doc.with_extension("prises")
}

/// Film déjà connu de cet ordinateur, quand la base du projet manque.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub film: String,
    pub doc: String,
    pub takes: i64,
    pub last: i64,
}

/// Dossiers de travail : bases locales et prises de secours.
#[derive(Debug, Clone)]
pub struct Places {
    pub bases: PathBuf,
    pub rescue: PathBuf,
}

impl Places {
    pub fn new(data: &Path) -> Self {
        Places { bases: data.join("Prises"), rescue: data.join("Secours") }
    }

    fn base(&self, film: &str) -> PathBuf {
        self.bases.join(format!("{film}.prises"))
    }

    /// Film dont les prises ont été enregistrées en dernier pour ce document.
    fn known(&self, doc: &Path) -> Option<String> {
        let doc = doc.display().to_string();
        std::fs::read_dir(&self.bases).ok()?.flatten().filter_map(|e| {
            let p = e.path();
            p.extension().filter(|x| *x == "prises")?;
            let db = Connection::open_with_flags(&p, OpenFlags::SQLITE_OPEN_READ_WRITE).ok()?;
            let film = meta(&db, "film").filter(|f| self.base(f) == p)?;
            let last: i64 = db.query_row("select coalesce(max(touched), 0) from take", [], |r| r.get(0)).ok()?;
            (meta(&db, "doc")? == doc).then_some((last, film))
        }).max().map(|f| f.1)
    }

    /// Films de cet ordinateur faits pour la même vidéo, dont le document a disparu.
    pub fn search(&self, doc: Option<&Path>, video: &str) -> Vec<Found> {
        let mut v = Vec::new();
        for e in std::fs::read_dir(&self.bases).into_iter().flatten().flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "prises") {
                continue;
            }
            let Ok(db) = Connection::open_with_flags(&p, OpenFlags::SQLITE_OPEN_READ_WRITE) else { continue };
            let (d, f) = (meta(&db, "doc").unwrap_or_default(), meta(&db, "film").unwrap_or_default());
            let same = doc.is_some_and(|x| Path::new(&d) == x) || !video.is_empty() && meta(&db, "video").is_some_and(|x| x == video);
            // Le document d'origine existe toujours avec ses prises : ce film n'est pas perdu.
            let elsewhere = doc.is_none_or(|x| Path::new(&d) != x) && side_of(Path::new(&d)).exists();
            if !same || elsewhere || f.is_empty() {
                continue;
            }
            let count = db.query_row("select count(*), coalesce(max(touched), 0) from take where state = 1", [], |r| Ok((r.get(0)?, r.get(1)?)));
            if let Ok((takes, last)) = count {
                if takes > 0 {
                    v.push(Found { film: f, doc: d, takes, last });
                }
            }
        }
        v.sort_by_key(|f| -f.last);
        v
    }
}

/// Prises d'un film.
pub struct Store {
    db: Connection,
    pub film: String,
    base: PathBuf,
    side: Option<PathBuf>,
    places: Places,
    worker: Option<Worker>,
    /// Prises qui ont suivi leur phrase, en secondes : écrit seulement quand le document l'est.
    moved: HashMap<String, f64>,
    /// À dire à l'utilisateur après l'ouverture : réparations, prises retrouvées.
    pub notes: Vec<String>,
}

struct Worker {
    tx: Sender<()>,
    handle: std::thread::JoinHandle<()>,
    error: Arc<Mutex<Option<String>>>,
}

impl Store {
    /// Ouvre les prises d'un document. `film` : film choisi parmi ceux de l'ordinateur ; `create` : en commencer un s'il n'y en a pas.
    pub fn open(places: &Places, doc: Option<&Path>, video: &str, film: Option<&str>, create: bool) -> Result<Option<Store>, String> {
        std::fs::create_dir_all(&places.bases).map_err(|e| format!("Impossible de créer le dossier des prises : {e}"))?;
        let side = doc.map(side_of);
        let mut notes = Vec::new();
        let mut twin = None;
        if let Some(p) = side.as_ref().filter(|p| p.exists()) {
            match connect(p, true) {
                Ok(db) if healthy(&db) => twin = Some(db),
                Err(e) if e.contains("plus récente") => return Err(e),
                other => {
                    // Ce que la base abîmée laisse lire sera repris plus bas.
                    drop(other);
                    let old = set_aside(p, "abîmée")?;
                    notes.push(format!("Les prises du projet étaient abîmées. Elles ont été refaites ; l'ancien fichier est gardé : {}", old.display()));
                    twin = Connection::open(&old).ok();
                }
            }
        }
        let mut id = twin.as_ref().and_then(|d| meta(d, "film")).filter(|f| f.len() == 32 && f.bytes().all(|b| b.is_ascii_hexdigit()));
        if id.is_none() {
            id = film.map(str::to_string);
        }
        if id.is_none() {
            // Base du projet perdue, illisible ou pas encore écrite : la locale se reconnaît au document.
            id = doc.and_then(|d| places.known(d)).or_else(|| (create || twin.is_some()).then(new_id));
        }
        let Some(mut film) = id else { return Ok(None) };

        // Copie d'un projet : le document d'origine existe encore, avec le même film.
        let former = Connection::open_with_flags(places.base(&film), OpenFlags::SQLITE_OPEN_READ_WRITE).ok().and_then(|d| meta(&d, "doc")).unwrap_or_default();
        if let (Some(d), Some(t)) = (doc, &twin) {
            let other = Path::new(&former);
            let moved = !former.is_empty() && other != d && side.as_deref() != Some(side_of(other).as_path());
            if moved && Connection::open_with_flags(side_of(other), OpenFlags::SQLITE_OPEN_READ_ONLY).is_ok_and(|o| meta(&o, "film").as_deref() == Some(&film)) {
                film = new_id();
                let _ = set_meta(t, "film", &film);
            }
        }

        let base = places.base(&film);
        let mut damaged = None;
        let mut db = match connect(&base, false) {
            Ok(db) if healthy(&db) => db,
            Err(e) if e.contains("plus récente") => return Err(e),
            other => {
                drop(other);
                let old = set_aside(&base, "abîmée")?;
                notes.push(format!("La base de travail des prises était abîmée. Elle a été refaite ; l'ancienne est gardée : {}", old.display()));
                damaged = Connection::open(&old).ok();
                connect(&base, false)?
            }
        };
        let mut lost = 0;
        for other in [twin.as_ref(), damaged.as_ref()].into_iter().flatten() {
            lost += merge(other, &mut db).unwrap_or(0);
        }
        if lost > 0 {
            notes.push(format!("Prises qui n'ont pas pu être relues entièrement : {lost}."));
        }
        drop(twin);
        set_meta(&db, "film", &film)?;
        let mut s = Store { db, film, base, side, places: places.clone(), worker: None, moved: HashMap::new(), notes };
        s.describe(doc, video)?;
        s.recover()?;
        s.take_back()?;
        one_kept(&s.db)?;
        s.start_worker();
        s.changed();
        Ok(Some(s))
    }

    /// Retient à quel document et à quelle vidéo appartiennent ces prises.
    pub fn describe(&self, doc: Option<&Path>, video: &str) -> Result<(), String> {
        if let Some(d) = doc {
            set_meta(&self.db, "doc", &d.display().to_string())?;
        }
        if !video.is_empty() {
            set_meta(&self.db, "video", video)?;
        }
        Ok(())
    }

    fn start_worker(&mut self) {
        let Some(side) = self.side.clone() else { return };
        let (base, film) = (self.base.clone(), self.film.clone());
        let error = Arc::new(Mutex::new(None));
        let (e2, (tx, rx)) = (error.clone(), channel::<()>());
        let handle = std::thread::Builder::new().name("prises".into()).spawn(move || {
            let mut due = false;
            loop {
                let wait = if due { Duration::from_millis(700) } else { Duration::from_secs(3600) };
                let last = match rx.recv_timeout(wait) {
                    Ok(()) => {
                        // Plusieurs changements rapprochés : une seule copie.
                        due = true;
                        continue;
                    }
                    Err(RecvTimeoutError::Timeout) => false,
                    Err(RecvTimeoutError::Disconnected) => true,
                };
                if due {
                    let r = mirror(&base, &side, &film);
                    // Un échec sera retenté au prochain changement, à la fermeture et à l'ouverture suivante.
                    due = false;
                    *e2.lock().unwrap() = r.err();
                }
                if last {
                    break;
                }
            }
        });
        if let Ok(handle) = handle {
            self.worker = Some(Worker { tx, handle, error });
        }
    }

    fn changed(&self) {
        if let Some(w) = &self.worker {
            let _ = w.tx.send(());
        }
    }

    /// Pourquoi la base du projet n'est pas à jour.
    pub fn mirror_error(&self) -> Option<String> {
        self.worker.as_ref()?.error.lock().unwrap().clone()
    }

    pub fn base(&self) -> &Path {
        &self.base
    }
    pub fn side(&self) -> Option<&Path> {
        self.side.as_deref()
    }

    /// Le document vient d'être enregistré sous `doc`. S'il avait déjà un nom, les prises sont copiées : ce sont désormais deux films.
    pub fn saved_as(mut self, doc: &Path, video: &str) -> Result<Store, (Box<Store>, String)> {
        let side = side_of(doc);
        if self.side.as_ref() == Some(&side) {
            return Ok(self);
        }
        let r = (|| -> Result<Option<String>, String> {
            // Des prises d'un autre film à cet endroit : mises de côté, jamais écrasées.
            if side.exists() {
                set_aside(&side, "ancien film")?;
            }
            if self.side.is_none() {
                return Ok(None);
            }
            let film = new_id();
            let copy = self.places.base(&film);
            let mut to = Connection::open(&copy).map_err(say)?;
            rusqlite::backup::Backup::new(&self.db, &mut to).and_then(|b| b.run_to_completion(512, Duration::ZERO, None)).map_err(say)?;
            set_meta(&to, "film", &film)?;
            set_meta(&to, "doc", &doc.display().to_string())?;
            Ok(Some(film))
        })();
        match r {
            Err(e) => Err((Box::new(self), e)),
            Ok(film) => {
                self.stop_worker();
                if let Some(film) = film {
                    let base = self.places.base(&film);
                    match connect(&base, false) {
                        Ok(db) => {
                            self.db = db;
                            self.base = base;
                            self.film = film;
                        }
                        Err(e) => {
                            self.start_worker();
                            return Err((Box::new(self), e));
                        }
                    }
                }
                self.side = Some(side);
                let _ = self.describe(Some(doc), video);
                self.start_worker();
                self.changed();
                Ok(self)
            }
        }
    }

    fn stop_worker(&mut self) {
        if let Some(w) = self.worker.take() {
            drop(w.tx);
            let _ = w.handle.join();
        }
    }

    pub fn takes(&self) -> Vec<Take> {
        let mut v = list(&self.db).unwrap_or_default();
        if !self.moved.is_empty() {
            for t in &mut v {
                if let Some(d) = self.moved.get(&t.id) {
                    for x in [&mut t.start, &mut t.from, &mut t.to].into_iter().chain(t.parts.iter_mut().flat_map(|p| [&mut p.0, &mut p.1])) {
                        *x += d;
                    }
                }
            }
            v.sort_by(|a, b| a.from.total_cmp(&b.from).then(a.number.cmp(&b.number)).then(a.created.cmp(&b.created)));
        }
        v
    }

    /// Déplace des prises dans le film, en attendant `settle`.
    pub fn shift(&mut self, ids: &[String], seconds: f64) {
        for id in ids {
            *self.moved.entry(id.clone()).or_default() += seconds;
        }
        self.moved.retain(|_, d| d.abs() > 1e-6);
    }

    /// Le document vient d'être enregistré : les déplacements le sont aussi.
    pub fn settle(&mut self) -> Result<(), String> {
        if self.moved.is_empty() {
            return Ok(());
        }
        let moved: Vec<Take> = self.takes().into_iter().filter(|t| self.moved.contains_key(&t.id)).collect();
        let tx = self.db.transaction().map_err(say)?;
        for t in moved {
            tx.execute("update take set start = ?2, t_from = ?3, t_to = ?4, parts = ?5, touched = ?6 where id = ?1",
                params![t.id, t.start, t.from, t.to, parts_text(&t.parts), now()]).map_err(say)?;
        }
        tx.commit().map_err(say)?;
        self.moved.clear();
        self.changed();
        Ok(())
    }

    /// Numéro de la prochaine prise de ce rôle sur ce passage. Les voix libres se suivent, où qu'elles soient.
    pub fn next_number(&self, role: &str, from: f64, to: f64) -> i64 {
        let free = role.starts_with(FREE);
        1 + self.takes().iter().filter(|t| if free { t.is_free() } else { t.role == role && t.overlaps(from, to) }).map(|t| t.number).max().unwrap_or(0)
    }

    fn update(&self, sql: &str, p: impl rusqlite::Params) -> Result<(), String> {
        self.db.execute(sql, p).map_err(say)?;
        self.changed();
        Ok(())
    }

    pub fn set_status(&self, id: &str, s: Status) -> Result<(), String> {
        self.update("update take set status = ?2, touched = ?3 where id = ?1", params![id, s.code(), now()])
    }

    pub fn set_nudge(&self, id: &str, ms: i64) -> Result<(), String> {
        self.update("update take set nudge = ?2, touched = ?3 where id = ?1", params![id, ms.clamp(-5000, 5000), now()])
    }

    pub fn set_quality(&self, id: &str, issues: &str, lufs: Option<f64>, peak: Option<f64>) -> Result<(), String> {
        self.update("update take set issues = ?2, lufs = ?3, peak = ?4, touched = ?5 where id = ?1", params![id, issues, lufs, peak, now()])
    }

    /// Résultats d'analyse gardés, par prise.
    pub fn analyses(&self) -> std::collections::HashMap<String, String> {
        self.by_take("select take, result from analysis")
    }

    /// Comédien de chaque prise, quand il est connu.
    pub fn actors(&self) -> std::collections::HashMap<String, String> {
        self.by_take("select take, name from actor")
    }

    pub fn set_actor(&self, id: &str, name: &str) -> Result<(), String> {
        self.update("insert or replace into actor values (?1, ?2)", [id, name])
    }

    /// Texte des phrases au moment de chaque prise, quand il est connu.
    pub fn said(&self) -> std::collections::HashMap<String, String> {
        self.by_take("select take, text from said")
    }

    pub fn set_said(&self, id: &str, text: &str) -> Result<(), String> {
        self.update("insert or replace into said values (?1, ?2)", [id, text])
    }

    fn by_take(&self, sql: &str) -> std::collections::HashMap<String, String> {
        let read = || -> rusqlite::Result<_> {
            let mut q = self.db.prepare(sql)?;
            let v = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect();
            v
        };
        read().unwrap_or_default()
    }

    pub fn set_analysis(&self, id: &str, result: &str) -> Result<(), String> {
        self.update("insert or replace into analysis values (?1, ?2)", [id, result])
    }

    /// Retient cette prise, et elle seule, pour son rôle et son passage.
    pub fn keep(&self, id: &str, kept: bool) -> Result<(), String> {
        let takes = self.takes();
        let Some(t) = takes.iter().find(|t| t.id == id) else { return Ok(()) };
        let at = now();
        self.db.execute_batch("begin immediate").map_err(say)?;
        let r = (|| {
            if kept {
                for o in takes.iter().filter(|o| o.kept && o.id != id && o.role == t.role && o.overlaps(t.from, t.to)) {
                    self.db.execute("update take set kept = 0, touched = ?2 where id = ?1", params![o.id, at])?;
                }
            }
            self.db.execute("update take set kept = ?2, touched = ?3 where id = ?1", params![id, kept, at])
        })();
        self.db.execute_batch(if r.is_ok() { "commit" } else { "rollback" }).map_err(say)?;
        r.map_err(say)?;
        self.changed();
        Ok(())
    }

    pub fn trash(&self, id: &str, gone: bool) -> Result<(), String> {
        self.update("update take set state = ?2, kept = 0, touched = ?3 where id = ?1 and state in (1, 2)", params![id, if gone { 2 } else { 1 }, now()])
    }

    /// Efface le son des prises à la corbeille. Renvoie leur nombre.
    pub fn empty_trash(&mut self) -> Result<usize, String> {
        let tx = self.db.transaction().map_err(say)?;
        for table in ["chunk", "analysis", "actor", "said"] {
            tx.execute(&format!("delete from {table} where take in (select id from take where state = 2)"), []).map_err(say)?;
        }
        let n = tx.execute("update take set state = 3, touched = ?1 where state = 2", [now()]).map_err(say)?;
        tx.commit().map_err(say)?;
        self.changed();
        Ok(n)
    }

    /// Ajoute les prises d'un autre fichier. Renvoie le nombre de nouvelles prises.
    pub fn import(&mut self, path: &Path) -> Result<usize, String> {
        let before = self.takes().len();
        let other = connect(path, true)?;
        if !healthy(&other) {
            return Err("Ce fichier de prises est abîmé.".into());
        }
        merge(&other, &mut self.db)?;
        one_kept(&self.db)?;
        self.changed();
        Ok(self.takes().len().saturating_sub(before))
    }

    /// Termine les prises laissées ouvertes par un plantage. Une prise encore écrite par une autre fenêtre est laissée tranquille.
    fn recover(&mut self) -> Result<(), String> {
        let open: Vec<String> = self.db.prepare("select id from take where state = 0 and touched < ?1").and_then(|mut q| {
            q.query_map([now() - 8000], |r| r.get(0))?.collect()
        }).map_err(say)?;
        let mut n = 0;
        for id in open {
            let frames = stored(&self.db, &id).map_err(say)?;
            // Rien n'a été capté : il n'y a rien à garder.
            let state = if frames == 0 { 3 } else { 1 };
            self.db.execute("update take set state = ?2, frames = ?3, touched = ?4, t_to = case when t_to > t_from then t_to else max(t_from + 0.01, start + ?3 * 1.0 / rate) end where id = ?1",
                params![id, state, frames, now()]).map_err(say)?;
            n += (frames > 0) as usize;
        }
        if n > 0 {
            self.notes.push(format!("Prises interrompues retrouvées : {n}."));
        }
        Ok(())
    }

    /// Réintègre les prises de secours de ce film.
    fn take_back(&mut self) -> Result<(), String> {
        let doc = meta(&self.db, "doc").unwrap_or_default();
        let mut n = 0;
        let dirs = [self.places.rescue.clone(), last_resort()];
        for e in dirs.iter().flat_map(std::fs::read_dir).flatten().flatten() {
            let note = e.path();
            if note.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let Some(v) = std::fs::read(&note).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { continue };
            let same_doc = !doc.is_empty() && v["doc"].as_str() == Some(&doc);
            if v["film"].as_str() != Some(&self.film) && !same_doc {
                continue;
            }
            let wav = note.with_extension("wav");
            let Some((t, pcm)) = from_json(&v).zip(std::fs::read(&wav).ok().and_then(|b| b.get(44..).map(<[u8]>::to_vec))) else { continue };
            if restore(&mut self.db, t, &pcm).is_ok() {
                let _ = std::fs::remove_file(&wav);
                let _ = std::fs::remove_file(&note);
                n += 1;
            }
        }
        if n > 0 {
            self.notes.push(format!("Prises de secours réintégrées : {n}."));
        }
        Ok(())
    }

    /// Son entier d'une prise. Les passages perdus sont rendus par du silence.
    pub fn sound(&self, t: &Take) -> Vec<f32> {
        let mut r = Reader::open(&self.base, self.side.as_deref());
        let mut v = vec![0.0; t.frames as usize];
        r.read(&t.id, 0, &mut v);
        v
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.stop_worker();
        let _ = self.db.execute_batch("pragma wal_checkpoint(truncate)");
    }
}

/// Met à jour la base du projet d'après celle de travail.
fn mirror(base: &Path, side: &Path, film: &str) -> Result<(), String> {
    let from = Connection::open(base).map_err(say)?;
    from.busy_timeout(Duration::from_secs(15)).map_err(say)?;
    // Sans prise, le dossier du projet reste tel quel.
    let any: i64 = from.query_row("select count(*) from take where state > 0", [], |r| r.get(0)).map_err(say)?;
    if any == 0 && !side.exists() {
        return Ok(());
    }
    let mut to = connect(side, true)?;
    if meta(&to, "film").is_some_and(|f| f != film) {
        return Err("Le fichier .prises placé à côté du document appartient à un autre film.".into());
    }
    set_meta(&to, "film", film)?;
    for k in ["doc", "video"] {
        if let Some(v) = meta(&from, k).filter(|v| meta(&to, k).as_ref() != Some(v)) {
            set_meta(&to, k, &v)?;
        }
    }
    merge(&from, &mut to)?;
    Ok(())
}

// ---- Lecture du son --------------------------------------------------------

/// Lit le son des prises, morceau par morceau, en recourant à la jumelle pour un morceau abîmé.
pub struct Reader {
    db: Option<Connection>,
    twin: Option<Connection>,
    cache: Vec<(String, i64, Vec<f32>)>,
}

impl Reader {
    pub fn open(base: &Path, side: Option<&Path>) -> Self {
        let open = |p: &Path| {
            let c = Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_WRITE).ok()?;
            c.busy_timeout(Duration::from_secs(2)).ok()?;
            Some(c)
        };
        Reader { db: open(base), twin: side.filter(|p| p.exists()).and_then(open), cache: Vec::new() }
    }

    /// Remplit `out` à partir de l'échantillon `at` (négatif admis) ; silence là où il n'y a rien.
    pub fn read(&mut self, take: &str, at: i64, out: &mut [f32]) {
        out.fill(0.0);
        let end = at + out.len() as i64;
        let mut pos = at.max(0);
        while pos < end {
            let Some(i) = self.chunk(take, pos) else {
                // Trou : on saute au morceau suivant.
                match self.next(take, pos) {
                    Some(n) if n < end => {
                        pos = n;
                        continue;
                    }
                    _ => break,
                }
            };
            let (_, offset, data) = &self.cache[i];
            let n = (offset + data.len() as i64).min(end) - pos;
            let (from, to) = ((pos - offset) as usize, (pos - at) as usize);
            out[to..to + n as usize].copy_from_slice(&data[from..from + n as usize]);
            pos += n;
        }
    }

    fn next(&self, take: &str, pos: i64) -> Option<i64> {
        [&self.db, &self.twin].into_iter().flatten().filter_map(|d| {
            d.query_row("select min(offset) from chunk where take = ?1 and offset > ?2", params![take, pos], |r| r.get::<_, Option<i64>>(0)).ok().flatten()
        }).min()
    }

    fn chunk(&mut self, take: &str, pos: i64) -> Option<usize> {
        if let Some(i) = self.cache.iter().position(|(t, o, d)| t == take && *o <= pos && pos < o + d.len() as i64) {
            return Some(i);
        }
        let found = [&self.db, &self.twin].into_iter().flatten().find_map(|d| {
            let (offset, crc, b): (i64, u32, Vec<u8>) = d.query_row(
                "select offset, crc, sound from chunk where take = ?1 and offset <= ?2 order by offset desc limit 1", params![take, pos],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).ok()?;
            (crc32fast::hash(&b) == crc && pos < offset + b.len() as i64 / 3).then(|| (offset, decode(&b)))
        })?;
        if self.cache.len() >= 8 {
            self.cache.remove(0);
        }
        self.cache.push((take.to_string(), found.0, found.1));
        Some(self.cache.len() - 1)
    }
}

pub fn encode(s: &[f32]) -> Vec<u8> {
    let mut b = Vec::with_capacity(s.len() * 3);
    for x in s {
        let n = (x.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
        b.extend_from_slice(&n.to_le_bytes()[..3]);
    }
    b
}

pub fn decode(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<3>().0.iter().map(|c| (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8_388_607.0).collect()
}

// ---- Écriture d'une prise --------------------------------------------------

/// Écrit une prise au fil de l'eau. Si la base s'y refuse, la suite et le début passent dans un WAV de secours.
pub struct Writer {
    db: Option<Connection>,
    take: Take,
    film: String,
    doc: String,
    rescue: PathBuf,
    pending: Vec<f32>,
    /// Fichier de secours.
    wav: Option<std::fs::File>,
    written: u64,
}

impl Writer {
    pub fn new(base: Option<&Path>, places: &Places, film: &str, doc: &str, mut take: Take) -> Self {
        take.state = State::Recording;
        take.frames = 0;
        take.touched = now();
        let db = base.and_then(|b| connect(b, false).ok()).filter(|d| insert(d, &take).is_ok());
        let mut w = Writer { db, take, film: film.into(), doc: doc.into(), rescue: places.rescue.clone(), pending: Vec::new(), wav: None, written: 0 };
        if w.db.is_none() {
            w.switch_to_rescue();
        }
        w
    }

    pub fn push(&mut self, s: &[f32]) {
        self.pending.extend_from_slice(s);
        if self.pending.len() >= self.take.rate as usize / 2 {
            self.flush();
        }
    }

    pub fn frames(&self) -> u64 {
        self.written + self.pending.len() as u64
    }

    fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let b = encode(&std::mem::take(&mut self.pending));
        let n = b.len() as u64 / 3;
        if let Some(db) = &mut self.db {
            let r = (|| -> rusqlite::Result<()> {
                let tx = db.transaction()?;
                tx.execute("insert into chunk values (?1, ?2, ?3, ?4, ?5)", params![self.take.id, self.written as i64, n as i64, crc32fast::hash(&b), b])?;
                tx.execute("update take set frames = ?2, touched = ?3 where id = ?1", params![self.take.id, (self.written + n) as i64, now()])?;
                tx.commit()
            })();
            if r.is_ok() {
                self.written += n;
                return;
            }
            self.switch_to_rescue();
        }
        if let Some(f) = &mut self.wav {
            use std::io::Write;
            if f.write_all(&b).and_then(|_| f.flush()).is_ok() {
                self.written += n;
            }
        }
    }

    /// Passe en secours, en reprenant ce que la base contient déjà.
    fn switch_to_rescue(&mut self) {
        use std::io::Write;
        let before = self.written;
        let mut start = Vec::new();
        if let Some(db) = self.db.take() {
            if let Ok(mut q) = db.prepare("select sound from chunk where take = ?1 order by offset") {
                if let Ok(rows) = q.query_map([&self.take.id], |r| r.get::<_, Vec<u8>>(0)) {
                    start = rows.map_while(Result::ok).flatten().collect();
                }
            }
            start.resize(before as usize * 3, 0);
        }
        let dirs = [self.rescue.clone(), last_resort()];
        for d in dirs {
            let path = d.join(format!("{}.wav", self.take.id));
            let Ok(mut f) = std::fs::create_dir_all(&d).and_then(|_| std::fs::File::create(&path)) else { continue };
            if f.write_all(&wav_header(self.take.rate, 0)).and_then(|_| f.write_all(&start)).is_ok() {
                self.rescue = d;
                self.wav = Some(f);
                self.note();
                return;
            }
        }
    }

    fn note(&self) {
        let t = &self.take;
        let v = json!({
            "film": self.film, "doc": self.doc, "id": t.id, "role": t.role, "role_name": t.role_name, "number": t.number, "start": t.start, "from": t.from,
            "to": t.to, "rate": t.rate, "nudge": t.nudge, "parts": parts_text(&t.parts), "created": t.created,
        });
        let _ = std::fs::write(self.rescue.join(format!("{}.json", t.id)), v.to_string());
    }

    /// Termine la prise. `start` : instant exact du premier échantillon, une fois mesuré.
    pub fn finish(mut self, start: Option<f64>) -> Finished {
        self.flush();
        self.take.start = start.unwrap_or(self.take.start);
        self.take.frames = self.written;
        self.take.close();
        if let Some(db) = &self.db {
            let state = if self.written == 0 { 3 } else { 1 };
            let done = db.execute("update take set state = ?2, frames = ?3, start = ?4, touched = ?5, t_to = ?6 where id = ?1",
                params![self.take.id, state, self.written as i64, self.take.start, now(), self.take.to]);
            if done.is_ok() {
                return if self.written == 0 { Finished::Empty } else { Finished::Stored(self.take.id) };
            }
            self.switch_to_rescue();
        }
        use std::io::{Seek, SeekFrom, Write};
        match self.wav.take() {
            Some(mut f) if self.written > 0 => {
                let _ = f.seek(SeekFrom::Start(0)).and_then(|_| f.write_all(&wav_header(self.take.rate, self.written))).and_then(|_| f.sync_all());
                self.note();
                Finished::Rescued(self.rescue.join(format!("{}.wav", self.take.id)))
            }
            Some(_) => Finished::Empty,
            None => Finished::Lost,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Finished {
    Stored(String),
    /// La base a refusé : prise gardée en WAV.
    Rescued(PathBuf),
    Empty,
    /// Ni la base ni les dossiers de secours n'ont accepté le son.
    Lost,
}

/// En-tête WAV mono 24 bits.
fn wav_header(rate: u32, frames: u64) -> Vec<u8> {
    let data = (frames * 3).min(u32::MAX as u64 - 64) as u32;
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data + (data & 1)).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    for n in [1u16, 1] {
        h.extend_from_slice(&n.to_le_bytes());
    }
    h.extend_from_slice(&rate.to_le_bytes());
    h.extend_from_slice(&(rate * 3).to_le_bytes());
    for n in [3u16, 24] {
        h.extend_from_slice(&n.to_le_bytes());
    }
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data.to_le_bytes());
    h
}

fn from_json(v: &Value) -> Option<Take> {
    let s = |k: &str| Some(v[k].as_str()?.to_string());
    Some(Take {
        id: s("id")?, role: s("role")?, role_name: s("role_name")?, number: v["number"].as_i64()?, start: v["start"].as_f64()?, from: v["from"].as_f64()?,
        to: v["to"].as_f64()?, rate: v["rate"].as_u64().filter(|r| (8000..=768_000).contains(r))? as u32, frames: 0, status: Status::Proposed, kept: false,
        nudge: v["nudge"].as_i64()?,
        parts: s("parts")?.split(';').filter_map(|p| p.split_once(':')).filter_map(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).collect(),
        issues: String::new(), lufs: None, peak: None, created: v["created"].as_i64()?, touched: now(), state: State::Ready,
    })
}

/// Écrit dans la base une prise de secours.
fn restore(db: &mut Connection, mut t: Take, pcm: &[u8]) -> Result<(), String> {
    let pcm = &pcm[..pcm.len() / 3 * 3];
    t.frames = pcm.len() as u64 / 3;
    if t.frames == 0 {
        return Err("vide".into());
    }
    t.close();
    let tx = db.transaction().map_err(say)?;
    tx.execute("delete from chunk where take = ?1", [&t.id]).map_err(say)?;
    tx.execute("delete from take where id = ?1", [&t.id]).map_err(say)?;
    insert(&tx, &t).map_err(say)?;
    let step = t.rate as usize / 2 * 3;
    for (k, b) in pcm.chunks(step).enumerate() {
        tx.execute("insert into chunk values (?1, ?2, ?3, ?4, ?5)", params![t.id, (k * step / 3) as i64, (b.len() / 3) as i64, crc32fast::hash(b), b]).map_err(say)?;
    }
    tx.commit().map_err(say)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rythmeo-prises-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn take(role: &str, from: f64, to: f64) -> Take {
        Take {
            id: new_id(), role: role.into(), role_name: role.into(), number: 1, start: from - 2.0, from, to, rate: 48000, frames: 0, status: Status::Proposed, kept: false,
            nudge: 0, parts: vec![(from, to)], issues: String::new(), lufs: None, peak: None, created: now(), touched: now(), state: State::Recording,
        }
    }

    fn ramp(n: usize) -> Vec<f32> {
        (0..n).map(|i| (i % 1000) as f32 / 1000.0 - 0.5).collect()
    }

    fn record(s: &Store, p: &Places, t: &Take, n: usize) -> String {
        let mut w = Writer::new(Some(s.base()), p, &s.film, "", t.clone());
        for c in ramp(n).chunks(777) {
            w.push(c);
        }
        match w.finish(Some(t.start + 0.01)) {
            Finished::Stored(id) => {
                s.changed();
                id
            }
            f => panic!("{f:?}"),
        }
    }

    #[test]
    fn a_slight_overlap_is_another_passage() {
        let t = take("a", 2.0, 3.0);
        assert!(t.overlaps(2.0, 3.0) && t.overlaps(2.4, 3.4) && t.overlaps(0.0, 9.0) && t.overlaps(2.5, 2.5));
        assert!(!t.overlaps(2.9, 4.0) && !t.overlaps(3.0, 4.0) && !t.overlaps(1.0, 2.0000001));
        let mut t = take("a", 0.0, 10.0);
        t.parts = vec![(1.0, 2.0), (6.0, 7.0)];
        assert!(t.covers(1.0, 2.2) && t.covers(6.0, 7.0) && !t.covers(3.0, 4.0) && !t.covers(1.9, 3.0));
    }

    /// Un déplacement ne s'écrit qu'avec le document.
    #[test]
    fn moves_wait_for_the_document() {
        let d = dir("deplacees");
        let p = Places::new(&d.join("data"));
        let doc = d.join("film.detx");
        let mut s = open(&p, &doc);
        let id = record(&s, &p, &take("a", 4.0, 5.0), 48000);
        s.keep(&id, true).unwrap();
        let start = s.takes()[0].start;
        s.shift(std::slice::from_ref(&id), 2.0);
        let t = s.takes().remove(0);
        assert_eq!((t.start, t.from, t.to, t.parts[0]), (start + 2.0, 6.0, 7.0, (6.0, 7.0)));
        drop(s);
        let mut s = open(&p, &doc);
        assert_eq!(s.takes()[0].from, 4.0, "document abandonné : la prise aussi");
        s.shift(std::slice::from_ref(&id), 2.0);
        s.settle().unwrap();
        s.settle().unwrap();
        assert_eq!(s.takes()[0].from, 6.0, "une seule fois");
        drop(s);
        // Le fichier du projet suit aussi.
        std::fs::remove_dir_all(d.join("data")).unwrap();
        let s = open(&p, &doc);
        let t = s.takes().remove(0);
        assert_eq!((t.start, t.from, t.to, t.parts[0], t.kept), (start + 2.0, 6.0, 7.0, (6.0, 7.0), true));
        drop(s);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn open(p: &Places, doc: &Path) -> Store {
        Store::open(p, Some(doc), "film.mp4", None, true).unwrap().unwrap()
    }

    #[test]
    fn takes_survive_and_twin_follows() {
        let d = dir("suite");
        let (p, doc) = (Places::new(&d.join("data")), d.join("film.detx"));
        let s = open(&p, &doc);
        assert!(!side_of(&doc).exists(), "rien à côté du document sans prise");
        let t = take("zoe", 10.0, 12.0);
        let id = record(&s, &p, &t, 100_000);
        s.keep(&id, true).unwrap();
        let back = s.sound(&s.takes()[0]);
        assert_eq!(back.len(), 100_000);
        assert!(back.iter().zip(ramp(100_000)).all(|(a, b)| (a - b).abs() < 1e-6));
        assert!((s.takes()[0].start - (t.start + 0.01)).abs() < 1e-9);
        drop(s);
        assert!(side_of(&doc).exists() && !d.join("film.prises-wal").exists() && !d.join("film.prises-journal").exists());
        // Un autre ordinateur : seul le projet y est.
        let q = Places::new(&d.join("autre"));
        let s = open(&q, &doc);
        assert_eq!(s.takes().len(), 1);
        assert!(s.takes()[0].kept && s.notes.is_empty());
        assert_eq!(s.sound(&s.takes()[0]).len(), 100_000);
        // Base du projet perdue : la locale la refait.
        drop(s);
        std::fs::remove_file(side_of(&doc)).unwrap();
        let f = p.search(Some(&doc), "");
        assert_eq!((f.len(), f[0].takes), (1, 1));
        let s = Store::open(&p, Some(&doc), "", None, false).unwrap().unwrap();
        drop(s);
        assert!(side_of(&doc).exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn one_take_kept_per_role_and_moment() {
        let d = dir("retenue");
        let (p, doc) = (Places::new(&d.join("data")), d.join("film.detx"));
        let s = open(&p, &doc);
        let a = record(&s, &p, &take("zoe", 10.0, 12.0), 5000);
        let b = record(&s, &p, &take("zoe", 11.0, 13.0), 5000);
        let c = record(&s, &p, &take("malo", 10.0, 12.0), 5000);
        for id in [&a, &c, &b] {
            s.keep(id, true).unwrap();
        }
        let kept: Vec<String> = s.takes().into_iter().filter(|t| t.kept).map(|t| t.id).collect();
        assert!(kept.contains(&b) && kept.contains(&c) && !kept.contains(&a));
        assert_eq!(s.next_number("zoe", 11.5, 11.6), 2);
        drop(s);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn interrupted_take_is_found_again() {
        let d = dir("coupure");
        let (p, doc) = (Places::new(&d.join("data")), d.join("film.detx"));
        let s = open(&p, &doc);
        let t = take("zoe", 10.0, 12.0);
        let mut w = Writer::new(Some(s.base()), &p, &s.film, "", t.clone());
        w.push(&ramp(60_000));
        // Le programme disparaît sans finir.
        std::mem::forget(w.db.take());
        drop(w);
        assert_eq!(s.takes()[0].state, State::Recording, "pas encore terminée");
        s.db.execute("update take set touched = touched - 20000", []).unwrap();
        drop(s);
        let s = open(&p, &doc);
        let t = &s.takes()[0];
        assert_eq!((t.state, t.frames), (State::Ready, 60_000));
        assert!(s.notes[0].contains("retrouvées"), "{:?}", s.notes);
        drop(s);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn free_takes_last_as_long_as_their_sound() {
        let d = dir("libre");
        let (p, doc) = (Places::new(&d.join("data")), d.join("film.detx"));
        let free = |from: f64| Take { role: FREE.into(), to: from, parts: Vec::new(), ..take("", from, from) };
        let s = open(&p, &doc);
        let a = record(&s, &p, &free(10.0), 5 * 48_000);
        let t = s.takes().into_iter().find(|t| t.id == a).unwrap();
        assert!((t.to - 13.01).abs() < 1e-6, "{t:?}");
        assert_eq!(s.next_number(&format!("{FREE}:zoe"), 500.0, f64::INFINITY), 2, "numérotées à la suite, partout");
        assert_eq!(s.next_number("zoe", 10.0, 12.0), 1);
        // Plantage pendant une voix libre.
        let mut w = Writer::new(Some(s.base()), &p, &s.film, "", free(20.0));
        w.push(&ramp(4 * 48_000));
        std::mem::forget(w.db.take());
        drop(w);
        s.db.execute("update take set touched = touched - 20000 where state = 0", []).unwrap();
        // Base refusée pendant une autre.
        let mut w = Writer::new(Some(s.base()), &p, &s.film, "", free(30.0));
        w.push(&ramp(30_000));
        w.db.as_ref().unwrap().execute_batch("pragma query_only = 1").unwrap();
        w.push(&ramp(3 * 48_000 - 30_000));
        assert!(matches!(w.finish(None), Finished::Rescued(_)));
        drop(s);
        let s = open(&p, &doc);
        let ends: Vec<f64> = s.takes().iter().map(|t| (t.to * 100.0).round() / 100.0).collect();
        assert_eq!(ends, [13.01, 22.0, 31.0]);
        drop(s);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn damaged_bases_are_rebuilt() {
        let d = dir("abimee");
        let (p, doc) = (Places::new(&d.join("data")), d.join("film.detx"));
        let s = open(&p, &doc);
        record(&s, &p, &take("zoe", 10.0, 12.0), 100_000);
        let base = s.base().to_path_buf();
        drop(s);
        for damaged in [side_of(&doc), base.clone()] {
            std::fs::write(&damaged, vec![7u8; 50_000]).unwrap();
            let s = open(&p, &doc);
            assert_eq!(s.takes().len(), 1);
            assert_eq!(s.sound(&s.takes()[0]).len(), 100_000);
            assert!(s.notes.iter().any(|n| n.contains("abîmée")), "{:?}", s.notes);
            drop(s);
        }
        assert!(d.join("film (abîmée).prises").exists(), "l'ancienne est gardée");
        // Un morceau abîmé se lit dans la jumelle.
        let s = open(&p, &doc);
        s.db.execute("update chunk set sound = zeroblob(length(sound)) where offset > 0", []).unwrap();
        let back = s.sound(&s.takes()[0]);
        assert!(back.iter().zip(ramp(100_000)).all(|(a, b)| (a - b).abs() < 1e-6));
        drop(s);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn rescued_take_comes_back() {
        let d = dir("secours");
        let (p, doc) = (Places::new(&d.join("data")), d.join("film.detx"));
        let s = open(&p, &doc);
        let (film, t) = (s.film.clone(), take("zoe", 10.0, 12.0));
        // Base refusée en cours de prise.
        let mut w = Writer::new(Some(s.base()), &p, &film, "", t.clone());
        w.push(&ramp(30_000));
        w.db.as_ref().unwrap().execute_batch("pragma query_only = 1").unwrap();
        w.push(&ramp(30_000));
        let Finished::Rescued(wav) = w.finish(Some(8.25)) else { panic!() };
        assert_eq!(std::fs::metadata(&wav).unwrap().len(), 44 + 180_000);
        drop(s);
        let s = open(&p, &doc);
        let t = &s.takes()[0];
        assert_eq!((t.state, t.frames, t.start), (State::Ready, 60_000, 8.25));
        assert!(!wav.exists() && s.notes.iter().any(|n| n.contains("secours")));
        let back = s.sound(t);
        assert!((back[45_000] - ramp(30_000)[15_000]).abs() < 1e-6);
        drop(s);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn trash_is_shared_and_never_comes_back() {
        let d = dir("corbeille");
        let (p, doc) = (Places::new(&d.join("data")), d.join("film.detx"));
        let mut s = open(&p, &doc);
        let a = record(&s, &p, &take("zoe", 10.0, 12.0), 30_000);
        record(&s, &p, &take("zoe", 20.0, 22.0), 30_000);
        s.trash(&a, true).unwrap();
        s.trash(&a, false).unwrap();
        assert!(s.takes().iter().all(|t| t.state == State::Ready), "la corbeille se rend");
        s.trash(&a, true).unwrap();
        assert_eq!(s.empty_trash().unwrap(), 1);
        assert_eq!(s.takes().len(), 1);
        // Une copie ancienne du projet ne la ramène pas.
        drop(s);
        let s = open(&p, &doc);
        assert_eq!(s.takes().len(), 1);
        let left: i64 = Connection::open(side_of(&doc)).unwrap().query_row("select count(*) from chunk where take = ?1", [&a], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
        drop(s);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn analyses_follow_their_takes() {
        let d = dir("analyses");
        let (p, doc) = (Places::new(&d.join("data")), d.join("film.detx"));
        let mut s = open(&p, &doc);
        let ids = [10.0, 20.0].map(|t| record(&s, &p, &take("zoe", t, t + 2.0), 30_000));
        s.set_analysis(&ids[0], "a").unwrap();
        s.set_analysis(&ids[1], "b").unwrap();
        s.set_analysis(&ids[1], "c").unwrap();
        ids.iter().for_each(|i| s.set_actor(i, "Zoé").unwrap());
        ids.iter().for_each(|i| s.set_said(i, "Bonjour").unwrap());
        s.trash(&ids[0], true).unwrap();
        s.empty_trash().unwrap();
        assert!(s.analyses().len() == 1 && s.analyses()[&ids[1]] == "c");
        assert!(s.actors().len() == 1 && s.actors()[&ids[1]] == "Zoé");
        assert!(s.said().len() == 1 && s.said()[&ids[1]] == "Bonjour");
        let base = s.base().to_path_buf();
        drop(s);
        // La base locale perdue, la jumelle les rend.
        std::fs::remove_file(base).unwrap();
        let s = open(&p, &doc);
        assert!(s.analyses().len() == 1 && s.analyses()[&ids[1]] == "c");
        assert!(s.actors().len() == 1 && s.actors()[&ids[1]] == "Zoé");
        assert!(s.said().len() == 1 && s.said()[&ids[1]] == "Bonjour");
        // Une boucle analysée plus avant complète la jumelle.
        s.set_analysis(&ids[1], "c, d").unwrap();
        drop(s);
        let side = Connection::open(side_of(&doc)).unwrap();
        assert_eq!(side.query_row("select result from analysis", [], |r| r.get::<_, String>(0)).unwrap(), "c, d");
        drop(side);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn copies_and_save_as_are_separate_films() {
        let d = dir("copies");
        let (p, doc) = (Places::new(&d.join("data")), d.join("film.detx"));
        std::fs::write(&doc, "x").unwrap();
        // Document sans nom, puis enregistré : même film.
        let s = Store::open(&p, None, "film.mp4", None, true).unwrap().unwrap();
        let film = s.film.clone();
        record(&s, &p, &take("zoe", 10.0, 12.0), 30_000);
        let s = s.saved_as(&doc, "film.mp4").ok().unwrap();
        assert_eq!(s.film, film);
        // Enregistrer sous : deux films, et un ancien fichier mis de côté.
        let v2 = d.join("v2.detx");
        drop(open(&Places::new(&d.join("x")), &v2));
        std::fs::write(side_of(&v2), "autre").unwrap();
        let s = s.saved_as(&v2, "film.mp4").ok().unwrap();
        assert!(s.film != film && d.join("v2 (ancien film).prises").exists());
        record(&s, &p, &take("zoe", 20.0, 22.0), 30_000);
        drop(s);
        assert_eq!(open(&p, &doc).takes().len(), 1);
        assert_eq!(open(&p, &v2).takes().len(), 2);
        // Copie faite dans l'explorateur.
        std::fs::create_dir(d.join("copie")).unwrap();
        let c = d.join("copie/film.detx");
        std::fs::copy(side_of(&doc), side_of(&c)).unwrap();
        let s = open(&p, &c);
        assert!(s.film != film);
        s.trash(&s.takes()[0].id, true).unwrap();
        drop(s);
        assert_eq!(open(&p, &doc).takes()[0].state, State::Ready, "l'original n'a pas bougé");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn renamed_document_finds_its_takes_by_video() {
        let d = dir("renomme");
        let (p, doc, new) = (Places::new(&d.join("data")), d.join("film.detx"), d.join("autre nom.detx"));
        let s = open(&p, &doc);
        record(&s, &p, &take("zoe", 10.0, 12.0), 30_000);
        drop(s);
        assert!(p.search(Some(&new), "film.mp4").is_empty(), "l'original est toujours là");
        std::fs::remove_file(side_of(&doc)).unwrap();
        assert!(Store::open(&p, Some(&new), "film.mp4", None, false).unwrap().is_none());
        let f = p.search(Some(&new), "film.mp4");
        let s = Store::open(&p, Some(&new), "film.mp4", Some(&f[0].film), false).unwrap().unwrap();
        assert_eq!(s.takes().len(), 1);
        drop(s);
        assert!(side_of(&new).exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn foreign_files_are_refused() {
        let d = dir("etranger");
        let f = d.join("a.prises");
        Connection::open(&f).unwrap().execute_batch("create table t (x)").unwrap();
        assert!(connect(&f, true).is_err());
        let g = d.join("b.prises");
        connect(&g, true).unwrap().pragma_update(None, "user_version", 99).unwrap();
        let e = Store::open(&Places::new(&d.join("data")), Some(&d.join("b.detx")), "", None, true).err().unwrap();
        assert!(e.contains("plus récente") && g.exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn pcm_round_trip() {
        let s = [0.0, 1.0, -1.0, 0.5, -0.25];
        assert!(decode(&encode(&s)).iter().zip(s).all(|(a, b)| (a - b).abs() < 2e-7));
    }
}
