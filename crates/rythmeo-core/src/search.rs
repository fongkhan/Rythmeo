//! Recherche et remplacement dans la rythmo (Ctrl + F, Ctrl + H).

use crate::model::{Document, Line};
use std::ops::Range;

#[derive(Debug, Clone, Default)]
pub struct Query {
    pub text: String,
    pub role: Option<String>,
    pub case: bool,
    pub whole_word: bool,
}

impl Query {
    /// Occurrences dans un texte, en positions de caractères, sans chevauchement.
    /// Une recherche vide n'a pas d'occurrence.
    pub fn find(&self, text: &str) -> Vec<Range<usize>> {
        let hay: Vec<char> = text.chars().collect();
        let needle: Vec<char> = self.text.chars().collect();
        let mut out = Vec::new();
        if needle.is_empty() {
            return out;
        }
        // Caractère par caractère : les positions restent justes même si une majuscule
        // et sa minuscule n'ont pas la même longueur.
        let same = |a: char, b: char| a == b || (!self.case && a.to_lowercase().eq(b.to_lowercase()));
        let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || *c == '_');
        let mut i = 0;
        while i + needle.len() <= hay.len() {
            let j = i + needle.len();
            let hit = hay[i..j].iter().zip(&needle).all(|(a, b)| same(*a, *b))
                && (!self.whole_word || (!word(i.checked_sub(1).and_then(|k| hay.get(k))) && !word(hay.get(j))));
            if hit {
                out.push(i..j);
            }
            i = if hit { j } else { i + 1 };
        }
        out
    }

    pub fn matches(&self, text: &str) -> bool {
        self.text.is_empty() || !self.find(text).is_empty()
    }

    pub fn concerns(&self, line: &Line) -> bool {
        self.role.is_none() || self.role == line.role
    }

    /// Indice de la prochaine phrase qui correspond, après `from` (avec bouclage).
    pub fn next(&self, doc: &Document, from: Option<usize>) -> Option<usize> {
        if self.text.is_empty() && self.role.is_none() {
            return None;
        }
        let n = doc.lines.len();
        let start = from.map_or(0, |f| f + 1);
        (0..n).map(|k| (start + k) % n).find(|&i| self.concerns(&doc.lines[i]) && self.matches(&doc.lines[i].text))
    }
}

impl Document {
    /// Remplace les occurrences d'une phrase. Renvoie leur nombre.
    pub fn replace_in_line(&mut self, line: usize, q: &Query, with: &str) -> usize {
        if !q.concerns(&self.lines[line]) {
            return 0;
        }
        let found = q.find(&self.lines[line].text);
        // De la fin vers le début : les positions déjà trouvées restent valables.
        for r in found.iter().rev() {
            self.replace_text(line, r.clone(), with);
        }
        found.len()
    }

    /// Remplace partout. Renvoie (occurrences, phrases).
    pub fn replace_all(&mut self, q: &Query, with: &str) -> (usize, usize) {
        let counts: Vec<usize> = (0..self.lines.len()).map(|i| self.replace_in_line(i, q, with)).collect();
        (counts.iter().sum(), counts.iter().filter(|n| **n > 0).count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Sign, SignKind::*};

    fn q(t: &str) -> Query {
        Query { text: t.into(), ..Default::default() }
    }

    #[test]
    fn options() {
        let o = |t: &str, case, whole_word| Query { text: t.into(), role: None, case, whole_word };
        assert!(o("ÉTÉ", false, false).matches("un été"));
        assert!(!o("ÉTÉ", true, false).matches("un été"));
        assert!(!o("art", false, true).matches("le départ"));
        assert!(o("art", false, true).matches("le départ, l'art."));
        assert!(q("").matches("tout") && q("").find("tout").is_empty());
    }

    #[test]
    fn positions_are_characters() {
        assert_eq!(q("é").find("été"), [0..1, 2..3]);
        assert_eq!(q("aa").find("aaaaa"), [0..2, 2..4], "sans chevauchement");
        assert_eq!(q("x").find("İİx"), [2..3], "majuscule dont la minuscule est plus longue");
    }

    fn line(text: &str, anchors: &[Option<usize>]) -> Document {
        let n = text.chars().count();
        let mut signs = vec![Sign { frame: 0, kind: InOpen, anchor: Some(0) }];
        signs.extend(anchors.iter().enumerate().map(|(i, a)| Sign { frame: 10 * (i as i64 + 1), kind: Mpb, anchor: *a }));
        signs.push(Sign { frame: 100, kind: OutOpen, anchor: Some(n) });
        let mut d = Document::new();
        d.lines.push(Line { text: text.into(), signs, ..Default::default() });
        d
    }
    fn anchors(d: &Document) -> Vec<Option<usize>> {
        d.lines[0].signs.iter().map(|s| s.anchor).collect()
    }

    #[test]
    fn anchors_follow_the_text() {
        // Signes sur « |Marie », « Ma|rie » et « |viens ».
        let mut d = line("Oh Marie viens", &[Some(3), Some(5), Some(9)]);
        assert_eq!(d.replace_all(&q("marie"), "Jean-Baptiste"), (1, 1));
        assert_eq!(d.lines[0].text, "Oh Jean-Baptiste viens");
        assert_eq!(anchors(&d), [Some(0), Some(3), Some(8), Some(17), Some(22)]);
        d.replace_all(&q("jean-baptiste"), "Al");
        assert_eq!(d.lines[0].text, "Oh Al viens");
        assert_eq!(anchors(&d), [Some(0), Some(3), Some(4), Some(6), Some(11)]);
    }

    #[test]
    fn edges_and_removal() {
        let mut d = line("ab ab", &[Some(1), None, Some(4)]);
        assert_eq!(d.replace_all(&q("ab"), ""), (2, 1));
        assert_eq!(d.lines[0].text, " ");
        assert_eq!(anchors(&d), [Some(0), None, None, None, Some(1)], "un signe intérieur ne reste pas au bord");
        let mut d = line("x", &[]);
        d.replace_all(&q("x"), "long");
        assert_eq!(anchors(&d), [Some(0), Some(4)]);
        // Le texte de remplacement contient la recherche : pas de boucle sans fin.
        assert_eq!(d.replace_all(&q("o"), "oo"), (1, 1));
        assert_eq!(d.lines[0].text, "loong");
    }

    #[test]
    fn role_filter() {
        let mut d = line("oui", &[]);
        let zoe = d.add_role("Zoé").unwrap();
        let only = Query { text: "oui".into(), role: Some(zoe.clone()), ..Default::default() };
        assert_eq!(d.replace_all(&only, "non"), (0, 0));
        d.lines[0].role = Some(zoe);
        assert_eq!(d.replace_all(&only, "non"), (1, 1));
    }
}
