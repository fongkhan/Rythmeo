//! Recherche dans la rythmo (Ctrl + F).

use crate::model::Document;

#[derive(Debug, Clone, Default)]
pub struct Query {
    pub text: String,
    pub role: Option<String>,
    pub case: bool,
    pub whole_word: bool,
}

impl Query {
    pub fn matches(&self, text: &str) -> bool {
        let fold = |s: &str| if self.case { s.to_string() } else { s.to_lowercase() };
        let (hay, needle) = (fold(text), fold(&self.text));
        if needle.is_empty() {
            return true;
        }
        let word = |c: char| c.is_alphanumeric() || c == '_';
        hay.match_indices(&needle).any(|(i, m)| {
            !self.whole_word
                || (!hay[..i].chars().next_back().is_some_and(word)
                    && !hay[i + m.len()..].chars().next().is_some_and(word))
        })
    }

    /// Indice de la prochaine phrase qui correspond, après `from` (avec bouclage).
    pub fn next(&self, doc: &Document, from: Option<usize>) -> Option<usize> {
        if self.text.is_empty() && self.role.is_none() {
            return None;
        }
        let n = doc.lines.len();
        let start = from.map_or(0, |f| f + 1);
        (0..n).map(|k| (start + k) % n).find(|&i| {
            let l = &doc.lines[i];
            (self.role.is_none() || self.role == l.role) && self.matches(&l.text)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        let q = |t: &str, case, whole_word| Query { text: t.into(), role: None, case, whole_word };
        assert!(q("ÉTÉ", false, false).matches("un été"));
        assert!(!q("ÉTÉ", true, false).matches("un été"));
        assert!(!q("art", false, true).matches("le départ"));
        assert!(q("art", false, true).matches("le départ, l'art."));
    }
}
