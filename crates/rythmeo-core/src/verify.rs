//! Vérification de la rythmo (F4) : les erreurs de l'original, puis ce qui mérite un coup d'œil.

use crate::model::{Document, Line};
use crate::Rate;

/// Débit au-delà duquel un texte est difficile à dire, en caractères par seconde.
/// Sur un projet professionnel, la moitié des phrases sont sous 14 et une sur cent dépasse 25.
pub const FAST: f64 = 25.0;

/// Caractères par seconde d'une phrase difficile à dire, sinon rien.
/// Une réaction n'a pas de texte à dire, et une phrase ouverte pas encore de durée.
pub fn too_fast(l: &Line, rate: Rate) -> Option<u32> {
    let seconds = rate.seconds(l.last_frame() - l.start());
    let n = l.clean_text().chars().count() as f64 / seconds;
    (!l.reac && !l.is_open() && seconds > 0.0 && n > FAST).then_some(n.round() as u32)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// Erreurs de l'original.
    Missing { role: bool, text: bool, out: bool },
    /// Caractères par seconde, arrondis.
    Fast(u32),
    /// Une autre phrase du même rôle commence avant la fin de celle-ci.
    SameRole(String),
    /// Avant la première boucle.
    NoLoop,
    /// Mot que le correcteur du système ne connaît pas.
    Unknown(String),
    /// Rôle qui ne parle jamais.
    UnusedRole(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Phrase concernée, s'il y en a une.
    pub line: Option<usize>,
    pub frame: i64,
    pub kind: Kind,
}

impl Problem {
    /// Faux : simple avertissement, le travail peut être livré ainsi.
    pub fn is_error(&self) -> bool {
        matches!(self.kind, Kind::Missing { .. })
    }

    pub fn no_role(&self) -> bool {
        matches!(self.kind, Kind::Missing { role: true, .. })
    }

    pub fn message(&self) -> String {
        match &self.kind {
            Kind::Missing { role, text, out } => {
                let v: Vec<&str> = [(*role, "sans rôle"), (*text, "sans texte"), (*out, "sans flèche de fin")].iter().filter(|x| x.0).map(|x| x.1).collect();
                match v.len() {
                    0 | 1 => format!("Phrase {}.", v.concat()),
                    n => format!("Phrase {} et {}.", v[..n - 1].join(", "), v[n - 1]),
                }
            }
            Kind::Fast(n) => format!("Texte rapide : {n} caractères par seconde."),
            Kind::SameRole(name) => format!("{name} a deux phrases en même temps."),
            Kind::NoLoop => "Phrase placée avant la première boucle.".into(),
            Kind::Unknown(word) => format!("Mot inconnu : « {word} »."),
            Kind::UnusedRole(name) => format!("Le rôle « {name} » ne parle jamais."),
        }
    }
}

/// Erreurs d'abord, dans l'ordre du document, puis avertissements.
pub fn verify(doc: &Document) -> Vec<Problem> {
    let mut v: Vec<Problem> = doc.lines.iter().enumerate().filter_map(|(i, l)| {
        let (role, text, out) = (doc.role_of(l).is_none(), l.clean_text().is_empty(), l.is_open());
        (role || text || out).then_some(Problem { line: Some(i), frame: l.start(), kind: Kind::Missing { role, text, out } })
    }).collect();

    let mut notes = Vec::new();
    let first_loop = doc.loops.iter().map(|l| l.frame).min();
    for (i, l) in doc.lines.iter().enumerate() {
        let mut note = |kind| notes.push(Problem { line: Some(i), frame: l.start(), kind });
        if let Some(n) = too_fast(l, doc.rate) {
            note(Kind::Fast(n));
        }
        if let Some(r) = doc.role_of(l) {
            // Les phrases sont triées par début.
            let next = doc.lines[i + 1..].iter().take_while(|n| n.start() < l.last_frame());
            if next.into_iter().any(|n| n.role == l.role) {
                note(Kind::SameRole(r.name.clone()));
            }
        }
        if first_loop.is_some_and(|f| l.start() < f) {
            note(Kind::NoLoop);
        }
    }
    notes.sort_by_key(|p| p.frame);
    for r in doc.roles.iter().filter(|r| !doc.lines.iter().any(|l| l.role.as_ref() == Some(&r.id))) {
        notes.push(Problem { line: None, frame: 0, kind: Kind::UnusedRole(r.name.clone()) });
    }
    v.extend(notes);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Line, Sign, SignKind};

    fn line(role: &str, track: u8, a: i64, b: i64, text: &str) -> Line {
        Line {
            role: Some(role.into()), track, text: text.into(),
            signs: vec![Sign { frame: a, kind: SignKind::InOpen, anchor: None }, Sign { frame: b, kind: SignKind::OutOpen, anchor: Some(text.chars().count()) }],
            ..Default::default()
        }
    }

    #[test]
    fn reports_every_defect() {
        let mut d = Document::new();
        d.add_sign(0, 10, SignKind::InOpen).unwrap();
        let p = verify(&d);
        assert_eq!(p[0].message(), "Phrase sans rôle, sans texte et sans flèche de fin.");
        assert!(p[0].is_error() && p[0].no_role());
        let id = d.add_role("Zoé").unwrap();
        d.lines[0].role = Some(id);
        d.insert_text(0, 0, "oui");
        assert_eq!(verify(&d)[0].message(), "Phrase sans flèche de fin.");
        d.add_sign(0, 30, SignKind::OutOpen).unwrap();
        assert!(verify(&d).is_empty());
    }

    #[test]
    fn warns_without_calling_it_an_error() {
        let mut d = Document::new();
        let z = d.add_role("Zoé").unwrap();
        let m = d.add_role("Max").unwrap();
        d.add_role("Muet").unwrap();
        d.lines = vec![
            line(&z, 0, 0, 50, "Avant la boucle"),
            line(&z, 0, 100, 125, "Trente caractères en 1 seconde"),
            line(&m, 1, 200, 300, "Je parle longtemps"),
            line(&z, 0, 210, 290, "Moi aussi"),
            line(&m, 2, 250, 350, "Et encore moi"),
            line(&m, 2, 350, 400, "Bout à bout"),
        ];
        d.add_loop(90).unwrap();
        let v = verify(&d);
        assert!(v.iter().all(|p| !p.is_error()));
        let got: Vec<(Option<usize>, String)> = v.iter().map(|p| (p.line, p.message())).collect();
        assert_eq!(got, [
            (Some(0), "Phrase placée avant la première boucle.".to_string()),
            (Some(1), "Texte rapide : 30 caractères par seconde.".into()),
            (Some(2), "Max a deux phrases en même temps.".into()),
            (None, "Le rôle « Muet » ne parle jamais.".into()),
        ]);
        d.lines[1].reac = true;
        assert!(!verify(&d).iter().any(|p| matches!(p.kind, Kind::Fast(_))), "une réaction n'a pas de débit");
    }
}
