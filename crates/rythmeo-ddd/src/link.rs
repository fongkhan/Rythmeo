//! Requêtes d'une session : jeton renouvelé au besoin, nouveaux essais après une coupure, avancement.

use crate::http::{Client, Request, Response};
use crate::session::Tokens;
use crate::{asks, upload, Error, Result, Secret};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Starting,
    Hashing,
    Extracting,
    Sending,
    /// Le serveur vérifie le fichier.
    Checking,
    Creating,
    Queued,
    Working,
    Cancelling,
    Downloading,
    /// Nouvel essai dans quelques secondes.
    Waiting(u64),
}

/// Avancement, lu par la fenêtre ; `stop` interrompt sans rien effacer sur DDD.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub stop: AtomicBool,
    phase: Mutex<Phase>,
    note: Mutex<String>,
}

impl Progress {
    pub fn phase(&self) -> Phase {
        *self.phase.lock().unwrap()
    }
    pub fn fraction(&self) -> f32 {
        (self.done.load(Relaxed) as f64 / self.total.load(Relaxed).max(1) as f64).min(1.0) as f32
    }
    pub fn label(&self) -> String {
        match self.phase() {
            Phase::Starting => "Préparation".into(),
            Phase::Hashing => "Lecture du fichier".into(),
            Phase::Extracting => "Extraction du son".into(),
            Phase::Sending => "Envoi".into(),
            Phase::Checking => "Contrôle par DDD".into(),
            Phase::Creating => "Création sur DDD".into(),
            Phase::Queued => "En file sur DDD".into(),
            Phase::Working => "Traitement sur DDD".into(),
            Phase::Cancelling => "Annulation".into(),
            Phase::Downloading => "Réception".into(),
            Phase::Waiting(s) if s >= 120 => format!("DDD demande d'attendre {} min", s.div_ceil(60)),
            Phase::Waiting(s) => format!("Nouvel essai dans {s} s"),
        }
    }
    /// À dire en plus de l'étape.
    pub fn note(&self) -> String {
        self.note.lock().unwrap().clone()
    }
    pub fn set_note(&self, s: impl Into<String>) {
        *self.note.lock().unwrap() = s.into();
    }
    pub fn set(&self, p: Phase) {
        *self.phase.lock().unwrap() = p;
    }
    /// Étape mesurable, qui repart de zéro.
    pub fn begin(&self, p: Phase, total: u64) {
        self.done.store(0, Relaxed);
        self.total.store(total, Relaxed);
        self.set(p);
    }
    pub fn check(&self) -> Result<()> {
        if self.stop.load(Relaxed) { Err(Error::Cancelled) } else { Ok(()) }
    }
    pub fn sleep(&self, d: Duration) -> Result<()> {
        let t = Instant::now();
        while t.elapsed() < d {
            self.check()?;
            std::thread::sleep(Duration::from_millis(20).min(d));
        }
        self.check()
    }
    /// Attend en le montrant, puis revient à l'étape en cours.
    pub fn wait(&self, d: Duration) -> Result<()> {
        let phase = self.phase();
        let end = Instant::now() + d;
        while Instant::now() < end {
            let left = end - Instant::now();
            self.set(Phase::Waiting(left.as_secs() + 1));
            self.sleep(left.min(Duration::from_secs(1)))?;
        }
        self.set(phase);
        self.check()
    }
}

pub struct Link<'a> {
    pub client: &'a Client,
    pub tokens: &'a dyn Tokens,
    /// Attente avant le premier nouvel essai ; les suivantes doublent.
    pub pause: Duration,
}

impl<'a> Link<'a> {
    pub fn new(client: &'a Client, tokens: &'a dyn Tokens) -> Link<'a> {
        Link { client, tokens, pause: Duration::from_secs(2) }
    }

    pub fn site(&self) -> &str {
        self.client.origin().as_str()
    }

    /// Requête qu'une coupure permet de refaire.
    pub fn call(&self, p: &Progress, make: &dyn Fn() -> Request<'static>) -> Result<Response> {
        self.run(p, 5, &|t, stop| self.client.send(&Request { bearer: Some(t), cancel: Some(stop), ..make() }))
    }

    /// Requête que DDD a peut-être exécutée même si la réponse s'est perdue : jamais refaite après une coupure.
    pub fn call_once(&self, p: &Progress, make: &dyn Fn() -> Request<'static>) -> Result<Response> {
        self.run(p, 0, &|t, stop| self.client.send(&Request { bearer: Some(t), cancel: Some(stop), ..make() }))
    }

    /// Requête que sa clé d'idempotence permet de refaire. `lost` devient vrai dès qu'une réponse se perd.
    /// Si la même demande s'exécute encore, attend sa réponse.
    pub fn call_key(&self, p: &Progress, key: &str, lost: &mut bool, make: &dyn Fn() -> Request<'static>) -> Result<Response> {
        let any = AtomicBool::new(*lost);
        let mut waits = 0;
        let r = loop {
            let r = self.call_key_once(p, key, &any, make);
            match &r {
                // DDD libère la clé au bout de 120 s ; au-delà, l'essai suivant reprendra la même.
                Err(e) if e.code() == asks::RUNNING => {
                    any.store(true, Relaxed);
                    if waits >= 90 {
                        break r;
                    }
                    waits += 1;
                    p.wait(Duration::from_secs(e.api().and_then(|a| a.retry_after).unwrap_or(2)))?;
                }
                _ => break r,
            }
        };
        *lost = any.into_inner();
        r
    }

    fn call_key_once(&self, p: &Progress, key: &str, any: &AtomicBool, make: &dyn Fn() -> Request<'static>) -> Result<Response> {
        self.run(p, 5, &|t, stop| {
            let mut q = make();
            q.headers.push((asks::KEY, key.into()));
            let r = self.client.send(&Request { bearer: Some(t), cancel: Some(stop), ..q });
            if r.as_ref().is_err_and(asks::lost) {
                any.store(true, Relaxed);
            }
            r
        })
    }

    /// Télécharge `path` dans `out`, qui n'existe qu'une fois complet et vérifié. `size` et `sha256` : ceux qu'annonce DDD.
    pub fn download(&self, p: &Progress, path: &str, out: &Path, size: u64, sha256: &str) -> Result<()> {
        let part = out.with_extension("part");
        self.receive(p, path, &part, size, sha256)?;
        if hash_file(&part)? != sha256 {
            // Une reprise a pu coudre deux fichiers : une seule nouvelle chance, depuis le début.
            std::fs::remove_file(&part)?;
            self.receive(p, path, &part, size, sha256)?;
            if hash_file(&part)? != sha256 {
                std::fs::remove_file(&part)?;
                return Err(Error::unexpected("empreinte d'un résultat"));
            }
        }
        Ok(std::fs::rename(&part, out)?)
    }

    fn receive(&self, p: &Progress, path: &str, part: &Path, size: u64, sha256: &str) -> Result<()> {
        let len = || std::fs::metadata(part).map_or(0, |m| m.len());
        p.total.store(size, Relaxed);
        if len() > size {
            std::fs::remove_file(part)?;
        }
        let mut dry = 0;
        while len() < size {
            let have = len();
            p.done.store(have, Relaxed);
            self.run(p, 5, &|t, stop| {
                let have = len();
                let mut r = Request { bearer: Some(t), cancel: Some(stop), progress: Some(&p.done), ..Request::new("GET", path) };
                if have > 0 {
                    r.headers.push(("Range", format!("bytes={have}-")));
                    // Si le fichier n'est plus le même, DDD le rend en entier.
                    r.headers.push(("If-Range", format!("\"{sha256}\"")));
                }
                self.client.fetch(&r, part, have)
            })?;
            dry = if len() > have { 0 } else { dry + 1 };
            if dry > 2 || len() > size {
                let _ = std::fs::remove_file(part);
                return Err(Error::unexpected("taille d'un résultat"));
            }
        }
        p.done.store(size, Relaxed);
        if size == 0 {
            std::fs::write(part, [])?;
        }
        Ok(())
    }

    fn authorized<T>(&self, p: &Progress, once: &dyn Fn(&Secret, &AtomicBool) -> Result<T>) -> Result<T> {
        let mut token = self.tokens.access()?;
        let mut r = once(&token, &p.stop);
        // D'abord le jeton d'une autre fenêtre, s'il y en a un, puis un neuf.
        for _ in 0..2 {
            if !matches!(&r, Err(e) if e.status() == 401) {
                break;
            }
            token = self.tokens.rejected(&token)?;
            r = once(&token, &p.stop);
        }
        r
    }

    fn run<T>(&self, p: &Progress, tries: u32, once: &dyn Fn(&Secret, &AtomicBool) -> Result<T>) -> Result<T> {
        let mut cuts = 0;
        loop {
            p.check()?;
            // Un renouvellement à refaire attend comme la requête.
            let r = self.authorized(p, once);
            let Err(e) = &r else { return r };
            let delay = match e {
                // Un relais placé devant DDD, et non DDD lui-même.
                e if matches!(e, Error::Network { .. }) || matches!(e.status(), 502..=504) && e.code().is_empty() => {
                    if cuts >= tries {
                        return r;
                    }
                    cuts += 1;
                    self.pause * (1 << (cuts - 1))
                }
                e if e.status() == 429 => asked_delay(e),
                _ => return r,
            };
            p.wait(delay)?;
        }
    }
}

/// Attente que DDD demande.
pub(crate) fn asked_delay(e: &Error) -> Duration {
    Duration::from_secs(e.api().and_then(|a| a.retry_after).unwrap_or(30))
}

fn hash_file(path: &Path) -> Result<String> {
    upload::hash(&mut std::fs::File::open(path)?, &Progress::default())
}
