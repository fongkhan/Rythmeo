//! Liaison facultative avec un serveur DDD : échanges HTTP, session, trousseau, envois par morceaux.
//!
//! Rien ici n'ouvre de fenêtre ni ne se connecte de soi-même. Le contrat suivi est la version [`CONTRACT`].

mod error;
pub mod api;
pub mod asks;
#[cfg(all(test, feature = "fake"))]
mod cases;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod http;
pub mod link;
mod origin;
pub mod session;
pub mod upload;
pub mod vault;
pub mod works;

pub use error::{ApiError, Error, Result};
pub use link::{Link, Phase, Progress};
pub use origin::{Origin, SITE};

/// Version du contrat, portée par l'en-tête `X-DDD-Contrat-Rythmeo` de chaque requête et de chaque réponse.
pub const CONTRACT: &str = "1";

/// Texte qui ne s'affiche jamais, même dans un message d'erreur.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Secret {
        Secret(s.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("•••")
    }
}

/// Écrit à côté puis remplace, pour ne jamais laisser un fichier à moitié écrit.
pub(crate) fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, data).and_then(|_| std::fs::rename(&tmp, path)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Verrou entre les fenêtres de Rythmeo, rendu à la fin de la portée ou à la mort du programme.
pub(crate) fn lock(path: &std::path::Path) -> Result<std::fs::File> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
    f.lock()?;
    Ok(f)
}

#[cfg(test)]
pub(crate) fn test_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("rythmeo-ddd-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
