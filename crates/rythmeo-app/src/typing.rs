//! Saisie du texte d'une phrase : curseur, sélection, mots, annulation pas à pas.

use crate::app::App;
use crate::files;
use eframe::egui::{self, Key};
use rythmeo_core::{Document, Line};

/// Saisie de texte en cours sur une phrase.
pub struct Editing {
    pub line: usize,
    pub caret: usize,
    pub sel: usize,
    before: Document,
    /// Phrase et curseur avant chaque pas de la saisie, puis pas annulés.
    undo: Vec<(Line, usize)>,
    redo: Vec<(Line, usize)>,
    last: Last,
}

/// Dernière frappe : dit si la suivante la prolonge.
#[derive(Clone, Copy, PartialEq)]
enum Last {
    Other,
    Letter,
    Space,
    Erase,
}

fn in_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\'' | '’' | '-')
}

/// Mot sous le caractère `at`, ou juste avant ; vide hors d'un mot.
fn word_at(text: &str, at: usize) -> (usize, usize) {
    let c: Vec<char> = text.chars().collect();
    let at = at.min(c.len());
    let from = c[..at].iter().rposition(|c| !in_word(*c)).map_or(0, |i| i + 1);
    let to = c[at..].iter().position(|c| !in_word(*c)).map_or(c.len(), |i| at + i);
    (from, to)
}

/// Début du mot à gauche de `at`, espaces compris.
fn word_left(text: &str, at: usize) -> usize {
    let c: Vec<char> = text.chars().collect();
    let mut i = at.min(c.len());
    while i > 0 && c[i - 1].is_whitespace() {
        i -= 1;
    }
    let word = i > 0 && in_word(c[i - 1]);
    while i > 0 && !c[i - 1].is_whitespace() && in_word(c[i - 1]) == word {
        i -= 1;
    }
    i
}

/// Fin du mot à droite de `at`, espaces qui suivent compris.
fn word_right(text: &str, at: usize) -> usize {
    let c: Vec<char> = text.chars().collect();
    let mut i = at.min(c.len());
    let word = i < c.len() && in_word(c[i]);
    while i < c.len() && !c[i].is_whitespace() && in_word(c[i]) == word {
        i += 1;
    }
    while i < c.len() && c[i].is_whitespace() {
        i += 1;
    }
    i
}

impl App {
    pub fn enter_edit(&mut self, line: usize) {
        self.leave_edit();
        self.stop();
        self.track = self.doc.lines[line].track;
        let n = self.doc.lines[line].char_len();
        self.editing = Some(Editing { line, caret: n, sel: n, before: self.doc.clone(), undo: Vec::new(), redo: Vec::new(), last: Last::Other });
    }

    /// Valide la saisie en cours.
    pub fn leave_edit(&mut self) {
        if let Some(e) = self.editing.take() {
            if e.before != self.doc {
                self.history.push(e.before);
                self.dirty = true;
            }
        }
    }

    /// Travail pas encore enregistré, phrase en cours de saisie comprise.
    pub fn unsaved(&self) -> bool {
        self.dirty || self.editing.as_ref().is_some_and(|e| e.before.lines.get(e.line) != self.doc.lines.get(e.line))
    }

    /// Place le curseur ; `extend` : la sélection s'étend jusque-là.
    pub fn place_caret(&mut self, at: usize, extend: bool) {
        let Some(e) = &mut self.editing else { return };
        e.caret = at.min(self.doc.lines[e.line].char_len());
        if !extend {
            e.sel = e.caret;
        }
        e.last = Last::Other;
    }

    pub fn select_word(&mut self, at: usize) {
        let Some(e) = &mut self.editing else { return };
        (e.sel, e.caret) = word_at(&self.doc.lines[e.line].text, at);
        e.last = Last::Other;
    }

    /// Annule ou rétablit un pas de la saisie. Faux s'il n'y en a pas.
    pub fn undo_typing(&mut self, redo: bool) -> bool {
        let Some(e) = &mut self.editing else { return false };
        let (from, to) = if redo { (&mut e.redo, &mut e.undo) } else { (&mut e.undo, &mut e.redo) };
        let Some((l, caret)) = from.pop() else { return false };
        to.push((std::mem::replace(&mut self.doc.lines[e.line], l), e.caret));
        (e.caret, e.sel, e.last) = (caret, caret, Last::Other);
        true
    }

    pub fn can_redo_typing(&self) -> bool {
        self.editing.as_ref().is_some_and(|e| !e.redo.is_empty())
    }

    pub fn cancel_edit(&mut self) {
        if let Some(e) = self.editing.take() {
            if e.before == self.doc || files::ask("Voulez-vous vraiment annuler les modifications apportées à cette phrase ?") {
                self.doc = e.before;
            } else {
                self.editing = Some(e);
            }
        }
    }

    pub fn type_text(&mut self, t: &str) {
        let Some(e) = &mut self.editing else { return };
        let (a, b) = (e.caret.min(e.sel), e.caret.max(e.sel));
        if a == b && t.is_empty() {
            return;
        }
        let mut chars = t.chars();
        let now = match (chars.next(), chars.next()) {
            (None, _) if b - a == 1 => Last::Erase,
            (Some(c), None) if a == b => if c.is_whitespace() { Last::Space } else { Last::Letter },
            _ => Last::Other,
        };
        // Un mot et les espaces qui le suivent font un seul pas ; des effacements à la suite aussi.
        if now == Last::Other || e.last != now && (e.last, now) != (Last::Letter, Last::Space) {
            e.undo.push((self.doc.lines[e.line].clone(), e.caret));
        }
        e.redo.clear();
        e.last = now;
        self.doc.delete_text(e.line, a, b);
        e.caret = self.doc.insert_text(e.line, a, t);
        e.sel = e.caret;
    }

    pub fn selected_text(&self) -> Option<String> {
        let e = self.editing.as_ref()?;
        let (a, b) = (e.caret.min(e.sel), e.caret.max(e.sel));
        (a < b).then(|| self.doc.lines[e.line].text.chars().skip(a).take(b - a).collect())
    }

    /// Touches propres au mode Édition. Vrai si la touche est traitée.
    pub fn edit_key(&mut self, key: Key, m: egui::Modifiers) -> bool {
        let Some(e) = &mut self.editing else { return false };
        let len = self.doc.lines[e.line].char_len();
        let plain = !m.command && !m.alt;
        // Effacer par mot : Option sur un Mac, Ctrl ailleurs.
        let by_word = !m.shift && if cfg!(target_os = "macos") { m.alt && !m.command } else { m.command && !m.alt };
        match key {
            Key::ArrowLeft if plain => e.caret = e.caret.saturating_sub(1),
            Key::ArrowRight if plain => e.caret = (e.caret + 1).min(len),
            Key::Home => e.caret = 0,
            Key::End => e.caret = len,
            Key::Backspace | Key::Delete if plain || by_word => {
                if e.caret == e.sel {
                    let text = &self.doc.lines[e.line].text;
                    e.sel = match (key == Key::Backspace, by_word) {
                        (true, true) => word_left(text, e.caret),
                        (true, false) => e.caret.saturating_sub(1),
                        (false, true) => word_right(text, e.caret),
                        (false, false) => (e.caret + 1).min(len),
                    };
                }
                self.type_text("");
                return true;
            }
            Key::Enter if m.command => {
                self.type_text("\n");
                return true;
            }
            _ => return false,
        }
        e.last = Last::Other;
        if !m.shift {
            e.sel = e.caret;
        }
        true
    }

    pub fn attach_caret(&mut self, dir: i32) {
        let Some((line, caret)) = self.editing.as_ref().map(|e| (e.line, e.caret)) else { return };
        // L'image du curseur sert à choisir le signe précédent ou suivant.
        let l = &self.doc.lines[line];
        let seg = rythmeo_core::layout::segments(l).into_iter().find(|s| s.char_start <= caret && caret <= s.char_end);
        let frame = seg.map_or(l.start(), |s| {
            let end = s.frame_end.unwrap_or(l.last_frame());
            let n = (s.char_end - s.char_start).max(1) as i64;
            s.frame_start + (end - s.frame_start) * (caret - s.char_start) as i64 / n
        });
        let old = self.doc.lines[line].clone();
        match self.doc.attach_caret(line, caret, frame, dir) {
            Err(e) => self.say(e),
            Ok(_) => if let Some(e) = &mut self.editing {
                e.undo.push((old, caret));
                e.redo.clear();
                e.last = Last::Other;
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_found_around_the_caret() {
        let t = "Eh, aujourd'hui  c'est bon !";
        assert_eq!(word_at(t, 6), (4, 15));
        assert_eq!(word_at(t, 15), (4, 15), "juste après le mot");
        assert_eq!(word_at(t, 16), (16, 16), "entre deux espaces");
        assert_eq!((word_left(t, 17), word_left(t, 3), word_left(t, 0)), (4, 2, 0));
        assert_eq!((word_right(t, 4), word_right(t, 27), word_right(t, 99)), (17, 28, 28));
    }
}
