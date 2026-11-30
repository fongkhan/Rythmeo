//! Vérification de la rythmo (F4).

use crate::model::Document;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub frame: i64,
    pub no_role: bool,
    pub no_text: bool,
    pub no_out: bool,
}

impl Problem {
    pub fn message(&self) -> String {
        let mut v = Vec::new();
        if self.no_role {
            v.push("sans rôle");
        }
        if self.no_text {
            v.push("sans texte");
        }
        if self.no_out {
            v.push("sans flèche de fin");
        }
        let body = match v.len() {
            1 => v[0].to_string(),
            n => format!("{} et {}", v[..n - 1].join(", "), v[n - 1]),
        };
        format!("Phrase {body}.")
    }
}

pub fn verify(doc: &Document) -> Vec<Problem> {
    doc.lines.iter().enumerate().filter_map(|(i, l)| {
        let p = Problem {
            line: i,
            frame: l.start(),
            no_role: doc.role_of(l).is_none(),
            no_text: l.clean_text().is_empty(),
            no_out: l.is_open(),
        };
        (p.no_role || p.no_text || p.no_out).then_some(p)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SignKind;

    #[test]
    fn reports_every_defect() {
        let mut d = Document::new();
        d.add_sign(0, 10, SignKind::InOpen).unwrap();
        let p = verify(&d);
        assert_eq!(p[0].message(), "Phrase sans rôle, sans texte et sans flèche de fin.");
        let id = d.add_role("Zoé").unwrap();
        d.lines[0].role = Some(id);
        d.insert_text(0, 0, "oui");
        assert_eq!(verify(&d)[0].message(), "Phrase sans flèche de fin.");
        d.add_sign(0, 20, SignKind::OutOpen).unwrap();
        assert!(verify(&d).is_empty());
    }
}
