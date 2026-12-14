use serde_json::Value;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Curl(String),
    /// Coupure, délai, certificat : code de sortie de curl et texte sans secret.
    #[error("DDD ne répond pas : {text}")]
    Network { code: i32, text: String },
    #[error("Arrêté.")]
    Cancelled,
    #[error("Cette adresse ne répond pas comme un serveur DDD.")]
    NotDdd,
    #[error("Ce serveur DDD suit le contrat {0}, que cette version de Rythmeo ne connaît pas.")]
    Contract(String),
    /// Le serveur ne respecte pas le contrat.
    #[error("DDD a répondu hors du contrat ({0}). Rythmeo s'arrête là.")]
    Unexpected(String),
    #[error("{0}")]
    Api(Box<ApiError>),
    #[error("Non connecté à DDD.")]
    Disconnected,
    #[error("Le trousseau du système a refusé : {0}")]
    Vault(String),
    #[error("Le fichier a changé pendant l'envoi.")]
    Changed,
    /// Envoi refusé après contrôle par le serveur.
    #[error("{detail}")]
    Rejected { code: String, detail: String },
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// Refus du serveur : on affiche `detail`, on décide sur `code`, le statut et les en-têtes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ApiError {
    pub status: u16,
    pub code: String,
    pub detail: String,
    /// `X-Fonctionnalite-Requise`.
    pub feature: Option<String>,
    /// `X-Quota-Atteint`.
    pub quota: Option<String>,
    /// `X-Limite-De: proprietaire` : la limite est celle du propriétaire du projet.
    pub owner_limit: bool,
    /// `Retry-After`, en secondes.
    pub retry_after: Option<u64>,
    /// Le reste de la réponse.
    pub body: Value,
}

/// Texte du serveur, sur une ligne et limité.
pub(crate) fn plain(v: &Value) -> String {
    v.as_str().unwrap_or("").chars().map(|c| if c.is_control() { ' ' } else { c }).take(500).collect()
}

/// `Retry-After` : des secondes, ou une date HTTP. Une journée au plus.
pub(crate) fn delay(s: &str) -> Option<u64> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    s.trim().parse().ok().or_else(|| http_date(s).map(|t| t.saturating_sub(now))).map(|d: u64| d.min(86_400))
}

/// Nom d'un plafond de l'offre, et ce qui le libère.
fn limit(code: &str) -> (&str, &'static str) {
    match code {
        "travaux_minutes_par_mois" => ("les minutes de traitement", " Elles se libèrent sur 30 jours glissants."),
        "processed_minutes_per_month" => ("les minutes traitées", ""),
        "videos_per_project" => ("le nombre de vidéos du projet", " Supprimez-en une pour libérer une place."),
        "video_minutes" => ("la durée d'une vidéo", " Cette limite ne se libère pas : il faut une vidéo plus courte, ou une autre offre."),
        "projects" => ("le nombre de projets", " Supprimez-en un pour libérer une place."),
        c => (c, ""),
    }
}

/// « Wed, 21 Oct 2065 07:28:00 GMT », en secondes Unix.
fn http_date(s: &str) -> Option<u64> {
    let f: Vec<&str> = s.split_whitespace().collect();
    let [_, day, month, year, clock, "GMT"] = f[..] else { return None };
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].iter().position(|m| *m == month)? as i64 + 1;
    let (day, year): (i64, i64) = (day.parse().ok().filter(|d| (1..=31).contains(d))?, year.parse().ok().filter(|y| (1970..3000).contains(y))?);
    let t: Vec<i64> = clock.split(':').map_while(|x| x.parse().ok()).collect();
    let [h, m, sec] = t[..] else { return None };
    let y = if month <= 2 { year - 1 } else { year };
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = y * 365 + y / 4 - y / 100 + y / 400 + doy - 719_468;
    u64::try_from(days * 86_400 + h * 3600 + m * 60 + sec).ok()
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self.detail.as_str() {
            "" => write!(f, "DDD a répondu {}.", self.status),
            d => f.write_str(d),
        }
    }
}

impl ApiError {
    pub(crate) fn new(r: &crate::http::Response) -> ApiError {
        // Sans l'en-tête de contrat, c'est la page d'un relais : seul son statut compte.
        let ours = r.header(crate::http::HEADER).is_some();
        let v: Value = if ours { serde_json::from_slice(&r.body).unwrap_or_default() } else { Value::Null };
        let own = |name| r.header(name).map(str::to_string);
        ApiError {
            status: r.status,
            code: v["code"].as_str().unwrap_or("").to_string(),
            detail: plain(&v["detail"]),
            feature: own("X-Fonctionnalite-Requise"),
            quota: own("X-Quota-Atteint"),
            owner_limit: r.header("X-Limite-De") == Some("proprietaire"),
            retry_after: r.header("Retry-After").and_then(delay),
            body: v,
        }
    }
}

impl Error {
    pub(crate) fn unexpected(what: &str) -> Error {
        Error::Unexpected(what.into())
    }

    /// Ce que la personne doit savoir, avec ce qu'elle peut faire.
    pub fn advice(&self) -> String {
        let Error::Api(e) = self else { return self.to_string() };
        let more = match (e.status, e.code.as_str()) {
            (402, _) if e.feature.as_deref() == Some("rythmeo") => "Ces fonctions demandent l'offre Studio, Pro ou Bêta Studio de DDD.",
            (403, "portee_appareil") => "Rythmeo n'a pas le droit de faire cela sur DDD.",
            (404, _) => "Introuvable sur DDD, ou pas à ce compte.",
            (423, _) => "Cette vidéo est occupée sur DDD. Réessayez plus tard.",
            (426, "contrat_perime") => "Mettez Rythmeo à jour.",
            (422, "type_synchrone" | "cle_requise" | "cle_reutilisee") => "C'est une erreur de Rythmeo.",
            (503, "taches_indisponibles") => "Aucun serveur ne prend les traitements pour l'instant.",
            (507, _) => "Effacez vos envois et résultats sur DDD, dans Compte DDD.",
            _ => "",
        };
        let text = e.to_string();
        let mut quota = String::new();
        if let Some(q) = &e.quota {
            let (name, free) = limit(q);
            quota = format!(" Plafond atteint : {name}.{free}");
        }
        if e.owner_limit {
            quota += " La limite est celle du propriétaire du projet.";
        }
        if more.is_empty() || text.contains(more.trim_end_matches('.')) { format!("{text}{quota}") } else { format!("{text}{quota} {more}") }
    }

    /// Il faut une offre, ou d'autres minutes de traitement : la page des tarifs y répond.
    pub fn wants_plan(&self) -> bool {
        self.api().is_some_and(|e| e.status == 402 && (e.feature.as_deref() == Some("rythmeo") || e.quota.as_deref() == Some("travaux_minutes_par_mois")))
    }

    pub fn api(&self) -> Option<&ApiError> {
        match self {
            Error::Api(e) => Some(e),
            _ => None,
        }
    }
    pub fn status(&self) -> u16 {
        self.api().map_or(0, |e| e.status)
    }
    pub fn code(&self) -> &str {
        self.api().map_or("", |e| &e.code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_are_read_in_both_forms() {
        assert_eq!(delay("7"), Some(7));
        assert_eq!(delay(&u64::MAX.to_string()), Some(86_400), "une journée au plus");
        assert_eq!(http_date("Thu, 01 Jan 1970 00:00:10 GMT"), Some(10));
        assert_eq!(http_date("Wed, 21 Oct 2015 07:28:00 GMT"), Some(1_445_412_480));
        assert_eq!(delay("Wed, 21 Oct 2015 07:28:00 GMT"), Some(0), "déjà passée");
        for bad in ["", "-1", "demain", "Wed, 21 Oct 2015", "Wed, 99 Oct 2015 07:28:00 GMT"] {
            assert_eq!(delay(bad), None, "{bad}");
        }
    }

    #[test]
    fn refusals_say_what_to_do() {
        let e = |status, code: &str, f: fn(&mut ApiError)| {
            let mut a = ApiError { status, code: code.into(), detail: "Non.".into(), ..Default::default() };
            f(&mut a);
            Error::Api(Box::new(a)).advice()
        };
        assert!(e(402, "", |a| a.feature = Some("rythmeo".into())).contains("Studio, Pro"));
        let t = e(402, "", |a| (a.quota, a.owner_limit) = (Some("videos_per_project".into()), true));
        assert!(t.contains("propriétaire") && t.contains("nombre de vidéos") && !t.contains("glissants"), "{t}");
        let t = e(402, "", |a| a.quota = Some("travaux_minutes_par_mois".into()));
        assert!(t.contains("30 jours glissants") && !t.contains("propriétaire"), "{t}");
        assert!(e(402, "", |a| a.quota = Some("video_minutes".into())).contains("ne se libère pas"));
        assert!(e(402, "", |a| a.quota = Some("travaux".into())).contains("Plafond atteint : travaux."));
        assert_eq!(e(409, "x", |_| ()), "Non.");
        assert_eq!(e(426, "contrat_perime", |a| a.detail = "Mettez Rythmeo à jour".into()), "Mettez Rythmeo à jour");
    }
}
