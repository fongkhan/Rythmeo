//! Statistiques par rôle : lignage, phrases, boucles, temps de parole.

use crate::export::{line_count, loops_of};
use crate::model::Document;
use std::fmt::Write;

#[derive(Debug, Clone, PartialEq)]
pub struct RoleStats {
    /// `None` : phrases sans rôle.
    pub role: Option<String>,
    pub name: String,
    /// Phrases parlées, réactions exclues.
    pub lines: usize,
    pub reactions: usize,
    /// Lignage : 50 caractères par ligne, réactions exclues.
    pub lineage: usize,
    pub loops: usize,
    /// Images couvertes par ses phrases, sans compter deux fois celles qui se superposent.
    pub frames: i64,
    pub first: Option<i64>,
    pub last: Option<i64>,
}

/// Du rôle qui parle le plus à celui qui parle le moins ; phrases sans rôle à la fin.
pub fn stats(doc: &Document) -> Vec<RoleStats> {
    let one = |id: Option<&str>, name: &str| {
        let mine: Vec<_> = doc.lines.iter().filter(|l| match id {
            Some(id) => l.role.as_deref() == Some(id),
            None => doc.role_of(l).is_none(),
        }).collect();
        let mut frames = 0;
        let mut end = i64::MIN;
        // Triées par début.
        for l in &mine {
            let (a, b) = (l.start().max(end), l.last_frame());
            frames += (b - a).max(0);
            end = end.max(b);
        }
        RoleStats {
            role: id.map(str::to_string),
            name: name.to_string(),
            lines: mine.iter().filter(|l| !l.reac).count(),
            reactions: mine.iter().filter(|l| l.reac).count(),
            lineage: id.map_or(0, |id| line_count(doc, id)),
            loops: id.map_or(0, |id| loops_of(doc, id).len()),
            frames,
            first: mine.first().map(|l| l.start()),
            last: mine.iter().map(|l| l.last_frame()).max(),
        }
    };
    let mut v: Vec<RoleStats> = doc.roles.iter().map(|r| one(Some(&r.id), &r.name)).collect();
    v.sort_by(|a, b| b.lineage.cmp(&a.lineage).then(b.frames.cmp(&a.frames)).then_with(|| a.name.cmp(&b.name)));
    let orphans = one(None, "Sans rôle");
    if orphans.first.is_some() {
        v.push(orphans);
    }
    v
}

/// Tableau séparé par `sep`, pour un tableur.
pub fn table(doc: &Document, rows: &[RoleStats], sep: char) -> String {
    let mut o = String::new();
    let head = ["Rôle", "Phrases", "Réactions", "Lignage", "Boucles", "Temps (s)", "Première", "Dernière"];
    let _ = write!(o, "{}\r\n", head.join(&sep.to_string()));
    for r in rows {
        let tc = |f: Option<i64>| f.map_or(String::new(), |f| doc.rate.format(f));
        // Virgule décimale : c'est ce qu'attend un tableur en français.
        let time = format!("{:.1}", doc.rate.seconds(r.frames)).replace('.', ",");
        let cells = [cell(&r.name, sep), r.lines.to_string(), r.reactions.to_string(), r.lineage.to_string(), r.loops.to_string(), time, tc(r.first), tc(r.last)];
        let _ = write!(o, "{}\r\n", cells.join(&sep.to_string()));
    }
    o
}

/// Un nom ne doit ni casser le tableau, ni être pris pour une formule.
pub fn cell(s: &str, sep: char) -> String {
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let s = if s.starts_with(['=', '+', '-', '@']) { format!("'{s}") } else { s };
    if s.contains([sep, '"']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Line, Sign, SignKind};

    fn line(role: Option<&str>, a: i64, b: i64, text: &str) -> Line {
        Line {
            role: role.map(str::to_string), text: text.into(),
            signs: vec![Sign { frame: a, kind: SignKind::InOpen, anchor: None }, Sign { frame: b, kind: SignKind::OutOpen, anchor: None }],
            ..Default::default()
        }
    }

    #[test]
    fn counts_each_role() {
        let mut d = Document::new();
        let z = d.add_role("Zoé").unwrap();
        let m = d.add_role("=Max;").unwrap();
        d.lines = vec![
            line(Some(&z), 0, 50, &"a".repeat(51)),
            line(Some(&m), 10, 20, "oui"),
            line(Some(&z), 25, 75, "b"),
            line(None, 100, 125, "?"),
            Line { reac: true, ..line(Some(&z), 200, 225, "Ah") },
        ];
        d.add_loop(0).unwrap();
        d.add_loop(150).unwrap();
        let s = stats(&d);
        assert_eq!(s.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Zoé", "=Max;", "Sans rôle"]);
        let z = &s[0];
        assert_eq!((z.lines, z.reactions, z.lineage, z.loops), (2, 1, 2, 2));
        assert_eq!(z.frames, 75 + 25, "les phrases superposées ne comptent qu'une fois");
        assert_eq!((z.first, z.last), (Some(0), Some(225)));
        assert_eq!((s[2].lines, s[2].frames), (1, 25));
        let t = table(&d, &s, ';');
        assert!(t.contains("\r\nZoé;2;1;2;2;4,0;00:00:00:00;00:00:09:00\r\n"), "{t}");
        assert!(t.contains("\r\n\"'=Max;\";1;0;1;1;0,4;"), "{t}");
        assert!(stats(&Document::new()).is_empty());
    }
}
