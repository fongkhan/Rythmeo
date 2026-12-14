//! Session : un seul fil possède les jetons, un seul renouvellement à la fois.
//!
//! Le jeton de renouvellement ne quitte jamais ce fil. Un verrou de fichier couvre les autres fenêtres.
//! Une paire neuve est écrite dans le trousseau puis relue avant de servir.

use crate::vault::Vault;
use crate::{lock, Error, Result, Secret};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{SystemTime, UNIX_EPOCH};

/// Un jeton est renouvelé un peu avant sa fin, en secondes.
const MARGIN: u64 = 60;

/// Paire rendue par le serveur.
#[derive(Debug, Clone)]
pub struct Fresh {
    pub access: Secret,
    pub refresh: Secret,
    pub expires_in: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub username: String,
}

/// Échange le jeton de renouvellement contre une paire neuve.
pub type Renew = Box<dyn FnMut(&Secret) -> Result<Fresh> + Send>;

/// Ce que garde le trousseau.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Stored {
    access: String,
    refresh: String,
    /// Fin du jeton d'accès, en secondes Unix.
    expires: u64,
    account: Account,
}

impl Stored {
    fn new(f: &Fresh, account: Account) -> Stored {
        Stored { access: f.access.expose().into(), refresh: f.refresh.expose().into(), expires: now() + f.expires_in, account }
    }
}

enum Ask {
    /// Jeton valable, autre que celui que le serveur vient de refuser.
    Access(Option<Secret>, Sender<Result<Secret>>),
    Open(Fresh, Account, Sender<Result<()>>),
    Account(Sender<Result<Option<Account>>>),
    Last(Sender<Result<Option<Secret>>>),
    Forget(Sender<Result<()>>),
}

/// Où prendre le jeton d'une requête.
pub trait Tokens {
    fn access(&self) -> Result<Secret>;
    /// Le serveur a refusé `t` (401) : en rend un autre, renouvelé au besoin.
    fn rejected(&self, t: &Secret) -> Result<Secret>;
}

/// Poignée vers le fil des jetons, qui s'arrête avec la dernière.
#[derive(Clone)]
pub struct Session {
    tx: Sender<Ask>,
    kept: bool,
}

impl Session {
    /// `lock` : fichier de verrou propre à l'adresse du site.
    pub fn start(vault: Box<dyn Vault>, lock: PathBuf, renew: Renew) -> Result<Session> {
        let (tx, rx) = channel();
        let kept = vault.kept();
        let keeper = Keeper { vault, lock, renew, pair: None, unwritten: None };
        std::thread::Builder::new().name("jetons".into()).spawn(move || keeper.run(rx))?;
        Ok(Session { tx, kept })
    }

    /// Faux si la session s'oublie à la fermeture de la fenêtre.
    pub fn kept(&self) -> bool {
        self.kept
    }

    fn ask<T>(&self, f: impl FnOnce(Sender<Result<T>>) -> Ask) -> Result<T> {
        let (tx, rx) = channel();
        self.tx.send(f(tx)).map_err(|_| Error::Disconnected)?;
        rx.recv().map_err(|_| Error::Disconnected)?
    }

    /// Range une session neuve.
    pub fn open(&self, f: Fresh, account: Account) -> Result<()> {
        self.ask(|tx| Ask::Open(f, account, tx))
    }

    pub fn account(&self) -> Result<Option<Account>> {
        self.ask(Ask::Account)
    }

    /// Dernier jeton de renouvellement connu, pour fermer la session sur le serveur.
    pub fn last(&self) -> Result<Option<Secret>> {
        self.ask(Ask::Last)
    }

    /// Oublie la session ici.
    pub fn forget(&self) -> Result<()> {
        self.ask(Ask::Forget)
    }
}

impl Tokens for Session {
    fn access(&self) -> Result<Secret> {
        self.ask(|tx| Ask::Access(None, tx))
    }
    fn rejected(&self, t: &Secret) -> Result<Secret> {
        self.ask(|tx| Ask::Access(Some(t.clone()), tx))
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

struct Keeper {
    vault: Box<dyn Vault>,
    lock: PathBuf,
    renew: Renew,
    /// Dernière paire lue ou écrite.
    pair: Option<Stored>,
    /// Paire reçue que le trousseau n'a pas encore acceptée : elle ne sert pas, mais n'est pas perdue.
    unwritten: Option<Stored>,
}

impl Keeper {
    fn run(mut self, rx: Receiver<Ask>) {
        for a in rx {
            match a {
                Ask::Access(no, tx) => {
                    let _ = tx.send(self.access(no));
                }
                Ask::Open(f, account, tx) => {
                    let _ = tx.send(self.open(f, account));
                }
                Ask::Account(tx) => {
                    let r = match &self.pair {
                        Some(p) => Ok(Some(p.account.clone())),
                        None => self.read().map(|_| self.pair.as_ref().map(|p| p.account.clone())),
                    };
                    let _ = tx.send(r);
                }
                Ask::Last(tx) => {
                    let _ = tx.send(self.last());
                }
                Ask::Forget(tx) => {
                    let _ = tx.send(self.forget());
                }
            }
        }
    }

    fn read(&mut self) -> Result<()> {
        // Un contenu illisible vaut une session perdue.
        self.pair = self.vault.get()?.and_then(|b| serde_json::from_slice(&b).ok());
        Ok(())
    }

    /// Écrit puis relit : la paire ne sert qu'ensuite.
    fn write(&mut self, p: Stored) -> Result<()> {
        let bytes = serde_json::to_vec(&p).map_err(|e| Error::Invalid(e.to_string()))?;
        self.unwritten = Some(p);
        self.vault.set(&bytes)?;
        if self.vault.get()?.as_deref() != Some(&bytes) {
            return Err(Error::Vault("ce qui a été écrit ne se relit pas".into()));
        }
        self.pair = self.unwritten.take();
        Ok(())
    }

    fn open(&mut self, f: Fresh, account: Account) -> Result<()> {
        let _lock = lock(&self.lock)?;
        self.write(Stored::new(&f, account)).inspect_err(|_| self.unwritten = None)
    }

    /// Si le trousseau ne se relit pas, la dernière paire vue ici vaut encore mieux que rien.
    fn last(&mut self) -> Result<Option<Secret>> {
        let _lock = lock(&self.lock);
        let read = self.read();
        match self.unwritten.as_ref().or(self.pair.as_ref()) {
            Some(p) => Ok(Some(Secret::new(&p.refresh))),
            None => read.map(|_| None),
        }
    }

    fn forget(&mut self) -> Result<()> {
        let _lock = lock(&self.lock);
        (self.unwritten, self.pair) = (None, None);
        self.vault.delete()
    }

    fn access(&mut self, rejected: Option<Secret>) -> Result<Secret> {
        let good = |p: &Stored| p.expires > now() + MARGIN && rejected.as_ref().is_none_or(|r| r.expose() != p.access);
        if self.unwritten.is_none() {
            if let Some(p) = self.pair.as_ref().filter(|p| good(p)) {
                return Ok(Secret::new(&p.access));
            }
        }
        let _lock = lock(&self.lock)?;
        match self.unwritten.take() {
            Some(p) => self.write(p)?,
            // Une autre fenêtre a pu renouveler, ou fermer la session.
            None => self.read()?,
        }
        let Some(p) = self.pair.clone() else { return Err(Error::Disconnected) };
        if good(&p) {
            return Ok(Secret::new(p.access));
        }
        match (self.renew)(&Secret::new(p.refresh)) {
            Ok(f) => {
                self.write(Stored::new(&f, p.account))?;
                Ok(f.access)
            }
            // Tout autre refus, coupure ou page d'un relais laisse la session intacte.
            Err(e) if e.status() == 401 && e.code() == "session_fermee" => {
                self.pair = None;
                self.vault.delete()?;
                Err(Error::Disconnected)
            }
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir;
    use crate::vault::Memory;
    use crate::ApiError;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// Trousseau partagé par plusieurs « fenêtres », qui peut refuser d'écrire.
    #[derive(Clone, Default)]
    struct Shared(Arc<Memory>, Arc<AtomicBool>);
    impl Vault for Shared {
        fn get(&self) -> Result<Option<Vec<u8>>> {
            self.0.get()
        }
        fn set(&self, s: &[u8]) -> Result<()> {
            if self.1.load(SeqCst) { Err(Error::Vault("non".into())) } else { self.0.set(s) }
        }
        fn delete(&self) -> Result<()> {
            self.0.delete()
        }
        fn kept(&self) -> bool {
            true
        }
    }

    fn fresh(n: usize, expires_in: u64) -> Fresh {
        Fresh { access: Secret::new(format!("a{n}")), refresh: Secret::new(format!("r{n}")), expires_in }
    }
    fn alba() -> Account {
        Account { id: "1".into(), username: "alba".into() }
    }

    /// Serveur : chaque jeton de renouvellement ne sert qu'une fois.
    #[derive(Clone, Default)]
    struct Issuer(Arc<Mutex<usize>>, Arc<AtomicUsize>);
    impl Issuer {
        fn renew(&self) -> Renew {
            let s = self.clone();
            Box::new(move |r| {
                let mut n = s.0.lock().unwrap();
                if r.expose() != format!("r{n}") {
                    return Err(Error::Api(Box::new(ApiError { status: 401, code: "session_fermee".into(), ..Default::default() })));
                }
                std::thread::sleep(Duration::from_millis(30));
                *n += 1;
                s.1.fetch_add(1, SeqCst);
                Ok(fresh(*n, 3600))
            })
        }
    }

    #[test]
    fn one_renewal_for_all_windows_and_threads() {
        let d = test_dir("session");
        let (v, i) = (Shared::default(), Issuer::default());
        let windows: Vec<Session> = (0..3).map(|_| Session::start(Box::new(v.clone()), d.join("verrou"), i.renew()).unwrap()).collect();
        windows[0].open(fresh(0, 3600), alba()).unwrap();
        assert_eq!(windows[1].account().unwrap(), Some(alba()), "l'autre fenêtre la trouve");
        for w in &windows {
            assert_eq!(w.access().unwrap().expose(), "a0");
        }
        std::thread::scope(|s| {
            for k in 0..12 {
                let w = windows[k % 3].clone();
                s.spawn(move || assert_eq!(w.rejected(&Secret::new("a0")).unwrap().expose(), "a1"));
            }
        });
        assert_eq!(i.1.load(SeqCst), 1);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn tokens_are_renewed_before_their_end_and_kept() {
        let d = test_dir("session-fin");
        let (v, i) = (Shared::default(), Issuer::default());
        let s = Session::start(Box::new(v.clone()), d.join("verrou"), i.renew()).unwrap();
        assert!(matches!(s.access(), Err(Error::Disconnected)));
        s.open(fresh(0, 30), alba()).unwrap();
        assert_eq!(s.access().unwrap().expose(), "a1");
        let kept = String::from_utf8(v.get().unwrap().unwrap()).unwrap();
        assert!(kept.contains("r1") && !kept.contains("r0"));
        // Rouvert plus tard.
        drop(s);
        let s = Session::start(Box::new(v.clone()), d.join("verrou"), i.renew()).unwrap();
        assert_eq!(s.access().unwrap().expose(), "a1");
        assert_eq!(s.last().unwrap().unwrap().expose(), "r1");
        s.forget().unwrap();
        assert!(v.get().unwrap().is_none() && matches!(s.access(), Err(Error::Disconnected)) && s.account().unwrap().is_none());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_pair_never_serves_before_it_is_kept() {
        let d = test_dir("session-trousseau");
        let (v, i) = (Shared::default(), Issuer::default());
        let s = Session::start(Box::new(v.clone()), d.join("verrou"), i.renew()).unwrap();
        s.open(fresh(0, 3600), alba()).unwrap();
        v.1.store(true, SeqCst);
        for _ in 0..2 {
            assert!(matches!(s.rejected(&Secret::new("a0")), Err(Error::Vault(_))));
        }
        v.1.store(false, SeqCst);
        assert_eq!(s.access().unwrap().expose(), "a1", "la paire reçue n'est pas perdue");
        assert_eq!(i.1.load(SeqCst), 1, "un seul renouvellement");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_closed_session_is_forgotten_but_a_cut_is_not() {
        let d = test_dir("session-fermee");
        let v = Shared::default();
        let status = Arc::new(AtomicUsize::new(0));
        let k = status.clone();
        let renew: Renew = Box::new(move |_| Err(match k.load(SeqCst) {
            0 => Error::Network { code: 7, text: "x".into() },
            // 1000 : le refus du contrat.
            n => Error::Api(Box::new(ApiError { status: if n == 1000 { 401 } else { n as u16 }, code: if n == 1000 { "session_fermee".into() } else { String::new() }, ..Default::default() })),
        }));
        let s = Session::start(Box::new(v.clone()), d.join("verrou"), renew).unwrap();
        s.open(fresh(0, 10), alba()).unwrap();
        assert!(matches!(s.access(), Err(Error::Network { .. })));
        status.store(503, SeqCst);
        assert_eq!(s.access().unwrap_err().status(), 503);
        // Un 401 sans le code du contrat vient d'ailleurs.
        status.store(401, SeqCst);
        assert_eq!(s.access().unwrap_err().status(), 401);
        assert!(v.get().unwrap().is_some());
        status.store(1000, SeqCst);
        assert!(matches!(s.access(), Err(Error::Disconnected)));
        assert!(v.get().unwrap().is_none());
        // Sans trousseau, la session vit le temps de la fenêtre.
        let s = Session::start(Box::new(Memory::default()), d.join("verrou"), Issuer::default().renew()).unwrap();
        s.open(fresh(0, 3600), alba()).unwrap();
        assert!(!s.kept() && s.access().unwrap().expose() == "a0");
        std::fs::remove_dir_all(d).unwrap();
    }
}
