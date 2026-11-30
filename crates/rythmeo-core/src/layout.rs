//! Étirement du texte entre les signes accrochés.

use crate::model::Line;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub char_start: usize,
    pub char_end: usize,
    pub frame_start: i64,
    /// `None` : pas de signe accroché après ce texte, il garde sa largeur naturelle.
    pub frame_end: Option<i64>,
}

/// Découpe le texte aux signes accrochés ; chaque morceau est calé entre deux images.
pub fn segments(line: &Line) -> Vec<Segment> {
    let len = line.char_len();
    if line.signs.is_empty() {
        return Vec::new();
    }
    let mut stops: Vec<(usize, i64)> = vec![(0, line.start())];
    for s in &line.signs {
        let Some(a) = s.anchor else { continue };
        let a = a.min(len);
        let (pa, pf) = *stops.last().unwrap();
        // Plusieurs signes sur la même frontière : seul le premier cale le texte,
        // sauf en tête de phrase où c'est le dernier.
        if a > pa && s.frame > pf {
            stops.push((a, s.frame));
        } else if a == 0 && stops.len() == 1 {
            stops[0].1 = s.frame;
        }
    }
    let mut out: Vec<Segment> = stops.windows(2).map(|w| Segment {
        char_start: w[0].0,
        char_end: w[1].0,
        frame_start: w[0].1,
        frame_end: Some(w[1].1),
    }).collect();
    let (a, f) = *stops.last().unwrap();
    if a < len {
        out.push(Segment { char_start: a, char_end: len, frame_start: f, frame_end: None });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Sign, SignKind::*};

    fn s(frame: i64, kind: crate::SignKind, anchor: Option<usize>) -> Sign {
        Sign { frame, kind, anchor }
    }

    #[test]
    fn splits_on_anchored_signs_only() {
        let l = Line { text: "Bonjour toi".into(), signs: vec![
            s(0, InOpen, Some(0)), s(10, Mpb, Some(3)), s(15, Neutral, None), s(30, OutOpen, Some(11)),
        ], ..Default::default() };
        assert_eq!(segments(&l), vec![
            Segment { char_start: 0, char_end: 3, frame_start: 0, frame_end: Some(10) },
            Segment { char_start: 3, char_end: 11, frame_start: 10, frame_end: Some(30) },
        ]);
    }

    #[test]
    fn open_line_keeps_natural_tail() {
        let l = Line { text: "abc".into(), signs: vec![s(5, InOpen, Some(0))], ..Default::default() };
        assert_eq!(segments(&l), vec![Segment { char_start: 0, char_end: 3, frame_start: 5, frame_end: None }]);
    }
}
