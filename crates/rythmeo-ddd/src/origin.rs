use crate::{Error, Result};

/// Le site de DDD, et le seul d'une version publiée : un jeton ne peut partir nulle part ailleurs.
pub const SITE: &str = "https://doing-dumb-dubs.com";

/// Vrai dans une version de développement, qui admet un serveur de test.
pub const DEV: bool = cfg!(debug_assertions);

/// Adresse du site, sous sa forme exacte : protocole, nom, port s'il n'est pas celui d'usage.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Origin(String);

impl Origin {
    /// Une version publiée n'admet que `SITE`. Une version de développement admet un autre site en `https`, `http://localhost` et `http://127.0.0.1`.
    pub fn parse(s: &str) -> Result<Origin> {
        Self::check(s, DEV)
    }

    fn check(s: &str, dev: bool) -> Result<Origin> {
        let bad = |why: &str| Error::Invalid(format!("Adresse du site DDD : {why}."));
        let s = s.trim().to_ascii_lowercase();
        let (scheme, rest) = s.split_once("://").ok_or_else(|| bad("elle doit commencer par https://"))?;
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let (host, port) = match rest.split_once(':') {
            Some((h, p)) => {
                let n = p.parse::<u16>().ok().filter(|n| *n > 0 && p.bytes().all(|b| b.is_ascii_digit())).ok_or_else(|| bad("port invalide"))?;
                (h, Some(n))
            }
            None => (rest, None),
        };
        let label = |l: &str| !l.is_empty() && l.len() < 64 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if host.len() > 253 || !host.split('.').all(label) {
            return Err(bad("nom de site invalide, sans chemin ni compte"));
        }
        let usual = match scheme {
            "https" => 443,
            "http" if dev && matches!(host, "localhost" | "127.0.0.1") => 80,
            "http" => return Err(bad("elle doit être en https")),
            _ => return Err(bad("elle doit commencer par https://")),
        };
        let o = match port.filter(|p| *p != usual) {
            Some(p) => format!("{scheme}://{host}:{p}"),
            None => format!("{scheme}://{host}"),
        };
        if !dev && o != SITE {
            return Err(bad(&format!("seul {SITE} est admis")));
        }
        Ok(Origin(o))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Nom de fichier propre à cette adresse.
    pub fn file_name(&self) -> String {
        self.0.split_once("://").map_or("", |p| p.1).replace(':', "_")
    }

    pub(crate) fn is_https(&self) -> bool {
        self.0.starts_with("https://")
    }

    /// Vrai si `url` est sur cette origine, et exactement à ce chemin.
    pub fn owns(&self, url: &str, path: &str) -> bool {
        url.strip_prefix(self.as_str()) == Some(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_exact() {
        for (s, want) in [
            ("https://ddd.example", "https://ddd.example"),
            (" HTTPS://Ddd.Example/ ", "https://ddd.example"),
            ("https://ddd.example:443", "https://ddd.example"),
            ("https://ddd.example:8443/", "https://ddd.example:8443"),
            ("http://localhost:3000", "http://localhost:3000"),
            ("http://127.0.0.1:8000/", "http://127.0.0.1:8000"),
        ] {
            assert_eq!(Origin::check(s, true).unwrap().as_str(), want);
        }
        for s in [
            "ddd.example", "http://ddd.example", "ftp://ddd.example", "https://", "https://a@ddd.example", "https://ddd.example/x",
            "https://ddd.example?x", "https://ddd.example:0", "https://ddd.example:+1", "https://ddd.example:99999", "https://é.fr",
            "https://a..b", "https://a b", "https://a\"b", "http://localhost.evil.example", "http://127.0.0.2", "https://[::1]",
        ] {
            assert!(Origin::check(s, true).is_err(), "{s}");
        }
        for dev in [false, true] {
            assert_eq!(Origin::check(SITE, dev).unwrap().as_str(), SITE, "la constante est déjà sous sa forme exacte");
        }
        for s in ["http://localhost:3000", "http://127.0.0.1:8000", "https://ddd.example", "http://doing-dumb-dubs.com", "https://doing-dumb-dubs.com:8443", "https://www.doing-dumb-dubs.com", "https://doing-dumb-dubs.com.evil.example"] {
            assert!(Origin::check(s, false).is_err(), "jamais dans une version publiée");
        }
        let dev = Origin::check("http://localhost:3000", true).unwrap();
        assert!(dev.owns("http://localhost:3000/appareil", "/appareil") && !dev.owns("http://127.0.0.1:3000/appareil", "/appareil") && !dev.owns("https://localhost:3000/appareil", "/appareil"));
        let o = Origin::parse("https://ddd.example:8443").unwrap();
        assert_eq!(o.file_name(), "ddd.example_8443");
        assert!(o.owns("https://ddd.example:8443/appareil", "/appareil"));
        for s in ["https://ddd.example/appareil", "https://ddd.example:8443/appareil/x", "https://ddd.example:8443@x/appareil", "http://ddd.example:8443/appareil"] {
            assert!(!o.owns(s, "/appareil"), "{s}");
        }
    }
}
