//! Demandes qui ne doivent s'exécuter qu'une fois : leur clé d'idempotence et leur corps se gardent
//! (`demandes.json` du cache) jusqu'à la réponse, même si Rythmeo se ferme entre-temps.

use crate::http::{Body, Request, Response};
use crate::link::{asked_delay, Link, Progress};
use crate::{lock, write_atomic, Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub(crate) const KEY: &str = "Idempotency-Key";

/// Clé tirée au hasard : 128 bits, en 32 caractères.
pub fn new_key() -> Result<String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| Error::Invalid(format!("Le système ne donne pas de nombre au hasard : {e}")))?;
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}

/// La réponse s'est perdue : DDD a peut-être exécuté la demande.
pub(crate) fn lost(e: &Error) -> bool {
    e.api().is_none() && !matches!(e, Error::Disconnected | Error::Vault(_) | Error::Curl(_)) || e.status() >= 500 && e.code().is_empty()
}

/// La même demande s'exécute encore sous cette clé : ce n'est pas un refus.
pub(crate) const RUNNING: &str = "cle_en_cours";

/// Vrai si DDD a lu la demande et ne l'a pas exécutée, même après une réponse perdue : il aurait rejoué celle-ci.
/// Un refus d'avant la lecture (session, rythme) n'en dit rien. Une offre arrêtée laisse la demande en attente : elle peut revenir.
pub fn refused(e: &Error) -> bool {
    matches!(e.status(), 400..=499) && !matches!(e.status(), 401 | 402 | 403 | 426 | 429) && e.code() != RUNNING
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Ask {
    site: String,
    compte: String,
    /// Ce que la demande veut obtenir, pour la reconnaître.
    quoi: String,
    cle: String,
    corps: Value,
}

pub struct Asks {
    file: PathBuf,
    site: String,
    account: String,
}

impl Asks {
    /// `cache` : dossier DDD du cache.
    pub fn new(link: &Link, account: &str, cache: &Path) -> Asks {
        Asks { file: cache.join("demandes.json"), site: link.site().into(), account: account.into() }
    }

    fn all(&self) -> Vec<Ask> {
        std::fs::read(&self.file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn mine(&self, a: &Ask, quoi: &str) -> bool {
        a.site == self.site && a.compte == self.account && a.quoi == quoi
    }

    fn change(&self, f: impl FnOnce(&mut Vec<Ask>)) -> Result<()> {
        let _lock = lock(&self.file.with_extension("verrou"))?;
        let mut v = self.all();
        f(&mut v);
        let b = serde_json::to_vec_pretty(&v).map_err(|e| Error::Invalid(e.to_string()))?;
        Ok(write_atomic(&self.file, &b)?)
    }

    /// Corps d'une demande restée sans réponse.
    pub fn unanswered(&self, quoi: &str) -> Option<Value> {
        self.all().into_iter().find(|a| self.mine(a, quoi)).map(|a| a.corps)
    }

    /// La réponse est rangée, ou ne viendra pas.
    pub fn done(&self, quoi: &str) -> Result<()> {
        self.change(|v| v.retain(|a| !self.mine(a, quoi)))
    }

    /// Fait la demande, avec la clé d'un essai précédent du même corps s'il y en a un.
    /// Après une réussite, l'appelant range le résultat, puis appelle `done`.
    pub fn post(&self, link: &Link, p: &Progress, quoi: &str, path: &'static str, body: &Value) -> Result<Response> {
        let known = self.all().into_iter().find(|a| self.mine(a, quoi) && a.corps == *body);
        // Une demande d'avant a peut-être été exécutée.
        let mut lost_before = known.is_some();
        let key = match known {
            Some(a) => a.cle,
            None => self.begin(quoi, body)?,
        };
        loop {
            match link.call_key(p, &key, &mut lost_before, &|| Request { body: Body::Json(body.clone()), ..Request::new("POST", path) }) {
                // La file est pleine : rien n'a été lancé, et la clé reste libre.
                Err(e) if e.code() == "file_pleine" => p.wait(asked_delay(&e))?,
                Err(e) => {
                    if refused(&e) || !lost_before {
                        self.done(quoi)?;
                    }
                    return Err(e);
                }
                r => return r,
            }
        }
    }

    fn begin(&self, quoi: &str, body: &Value) -> Result<String> {
        let a = Ask { site: self.site.clone(), compte: self.account.clone(), quoi: quoi.into(), cle: new_key()?, corps: body.clone() };
        let cle = a.cle.clone();
        self.change(|v| {
            v.retain(|o| !self.mine(o, quoi));
            v.push(a);
        })?;
        Ok(cle)
    }
}
