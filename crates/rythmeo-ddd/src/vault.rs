//! Trousseau du système : une entrée par adresse exacte de site.

use crate::{Error, Origin, Result};
use std::collections::HashMap;
use std::sync::Mutex;

pub trait Vault: Send {
    fn get(&self) -> Result<Option<Vec<u8>>>;
    fn set(&self, secret: &[u8]) -> Result<()>;
    fn delete(&self) -> Result<()>;
    /// Faux si rien n'est gardé après la fermeture.
    fn kept(&self) -> bool;
}

/// Gestionnaire d'identifiants (Windows), trousseau (macOS) ou Secret Service (Linux).
/// Sans lui, la session ne dure que le temps de la fenêtre.
pub fn open(origin: &Origin) -> Box<dyn Vault> {
    if keyring::Entry::store_status().is_err() {
        return Box::new(Memory::default());
    }
    // Sous Windows, reste sur cet ordinateur : un profil itinérant ne l'emporte pas.
    let modifiers = if cfg!(windows) { HashMap::from([("persistence", "Local")]) } else { HashMap::new() };
    match keyring_core::Entry::new_with_modifiers("Rythmeo DDD", origin.as_str(), &modifiers) {
        Ok(e) => Box::new(System(e)),
        Err(_) => Box::new(Memory::default()),
    }
}

struct System(keyring_core::Entry);

/// Le texte de la crate peut contenir le secret lu : seule la nature de l'erreur est gardée.
fn plain(e: keyring::Error) -> Error {
    use keyring::Error::*;
    Error::Vault(match e {
        NoStorageAccess(_) => "il est verrouillé ou inaccessible",
        TooLong(..) => "la session est trop longue pour lui",
        BadEncoding(_) | BadDataFormat(..) | BadStoreFormat(_) => "son contenu est illisible",
        _ => "erreur du système",
    }.into())
}

impl Vault for System {
    fn get(&self) -> Result<Option<Vec<u8>>> {
        match self.0.get_secret() {
            Ok(s) => Ok(Some(s)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(plain(e)),
        }
    }
    fn set(&self, secret: &[u8]) -> Result<()> {
        self.0.set_secret(secret).map_err(plain)
    }
    fn delete(&self) -> Result<()> {
        match self.0.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(plain(e)),
        }
    }
    fn kept(&self) -> bool {
        true
    }
}

#[derive(Default)]
pub struct Memory(Mutex<Option<Vec<u8>>>);

impl Vault for Memory {
    fn get(&self) -> Result<Option<Vec<u8>>> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn set(&self, secret: &[u8]) -> Result<()> {
        *self.0.lock().unwrap() = Some(secret.to_vec());
        Ok(())
    }
    fn delete(&self) -> Result<()> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
    fn kept(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Écrit dans le vrai trousseau, puis efface : `cargo test -p rythmeo-ddd real_vault -- --ignored`.
    #[test]
    #[ignore]
    fn real_vault() {
        let o = Origin::parse("https://essai-rythmeo.invalid").unwrap();
        let v = open(&o);
        assert!(v.kept() && v.get().unwrap().is_none());
        let secret = vec![b'x'; 2000];
        v.set(&secret).unwrap();
        let read = open(&o).get().unwrap();
        v.delete().unwrap();
        assert_eq!(read, Some(secret));
        assert!(v.get().unwrap().is_none());
        v.delete().unwrap();
    }
}
