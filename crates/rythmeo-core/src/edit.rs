//! Opérations d'édition. Chaque opération laisse le document trié et cohérent.

use crate::layout;
use crate::model::*;
use std::collections::HashMap;
use std::sync::Arc;

type Res<T = ()> = Result<T, String>;

/// État du document dont les phrases et rôles inchangés sont partagés avec l'état voisin.
struct Snapshot {
    /// Le document, sans phrases ni rôles.
    rest: Document,
    lines: Vec<Arc<Line>>,
    roles: Arc<Vec<Role>>,
}

impl Snapshot {
    fn new(mut doc: Document, near: Option<&Snapshot>) -> Self {
        let lines = std::mem::take(&mut doc.lines);
        let roles = std::mem::take(&mut doc.roles);
        // Une insertion ou une suppression décale les phrases : on garde le décalage trouvé.
        let mut shift = 0i64;
        let lines = lines.into_iter().enumerate().map(|(i, l)| {
            let near = near.map_or(&[][..], |n| &n.lines);
            let same = [shift, shift - 1, shift + 1].into_iter().find_map(|d| {
                let k = usize::try_from(i as i64 + d).ok()?;
                near.get(k).filter(|o| ***o == l).map(|o| (d, o.clone()))
            });
            match same {
                Some((d, o)) => {
                    shift = d;
                    o
                }
                None => Arc::new(l),
            }
        }).collect();
        let roles = near.filter(|n| *n.roles == roles).map_or_else(|| Arc::new(roles), |n| n.roles.clone());
        Snapshot { rest: doc, lines, roles }
    }

    fn document(&self) -> Document {
        Document {
            lines: self.lines.iter().map(|l| Line::clone(l)).collect(),
            roles: Vec::clone(&self.roles),
            ..self.rest.clone()
        }
    }
}

/// Historique par instantanés.
#[derive(Default)]
pub struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
}

impl History {
    const MAX: usize = 500;

    /// À appeler avec l'état *avant* modification.
    pub fn push(&mut self, before: Document) {
        let s = Snapshot::new(before, self.undo.last());
        self.undo.push(s);
        if self.undo.len() > Self::MAX {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
    pub fn undo(&mut self, doc: &mut Document) -> bool {
        let Some(s) = self.undo.pop() else { return false };
        let current = std::mem::replace(doc, s.document());
        self.redo.push(Snapshot::new(current, Some(&s)));
        true
    }
    pub fn redo(&mut self, doc: &mut Document) -> bool {
        let Some(s) = self.redo.pop() else { return false };
        let current = std::mem::replace(doc, s.document());
        self.undo.push(Snapshot::new(current, Some(&s)));
        true
    }
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
    /// Pose les marques temporaires sur `doc` et, de proche en proche, sur les mêmes phrases des états passés et annulés.
    pub fn mark(&mut self, doc: &mut Document) {
        doc.mark_lines();
        let now: Vec<Arc<Line>> = doc.lines.iter().cloned().map(Arc::new).collect();
        for side in [&mut self.undo, &mut self.redo] {
            let mut near = now.clone();
            for s in side.iter_mut().rev() {
                mark_like(&near, &mut s.lines);
                near.clone_from(&s.lines);
            }
        }
        self.share();
    }

    /// Rend partout les marques temporaires d'avant `mark` : l'envoi n'a pas eu lieu.
    pub fn unmark(&mut self, doc: &mut Document) {
        doc.lines.iter_mut().for_each(Line::unmark);
        if doc.ddd.as_ref().is_some_and(|d| d.ns == DDD_NS) && !doc.is_marked() {
            doc.ddd = None;
        }
        for l in self.undo.iter_mut().chain(&mut self.redo).flat_map(|s| &mut s.lines) {
            if l.ddd.is_some() {
                Arc::make_mut(l).unmark();
            }
        }
        self.share();
    }

    /// Range les identifiants de DDD dans `doc` et dans tous les états de l'historique.
    pub fn graft(&mut self, doc: &mut Document, export: &str, ids: &std::collections::HashMap<String, String>) {
        doc.graft(export, ids);
        for s in self.undo.iter_mut().chain(&mut self.redo) {
            s.rest.ddd.clone_from(&doc.ddd);
            for l in &mut s.lines {
                if l.ddd.is_some() {
                    Arc::make_mut(l).graft(ids);
                }
            }
        }
        self.share();
    }

    /// Partage de nouveau les phrases égales des états voisins.
    fn share(&mut self) {
        for side in [&mut self.undo, &mut self.redo] {
            for k in 1..side.len() {
                let (a, b) = side.split_at_mut(k);
                let near = &a[k - 1].lines;
                let mut j = 0;
                for l in &mut b[0].lines {
                    if let Some(n) = near.iter().skip(j).take(3).position(|o| o == l) {
                        j += n;
                        *l = near[j].clone();
                        j += 1;
                    }
                }
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

/// Donne aux phrases de `lines` les marques temporaires des mêmes phrases de `near`, l'état voisin.
fn mark_like(near: &[Arc<Line>], lines: &mut [Arc<Line>]) {
    let (mut free, mut left): (Vec<usize>, Vec<usize>) = ((0..near.len()).collect(), (0..lines.len()).collect());
    let same = |a: &Line, b: &Line| (a.start(), a.track, a.off, a.reac, &a.role, &a.text, &a.signs) == (b.start(), b.track, b.off, b.reac, &b.role, &b.text, &b.signs);
    let place = |a: &Line, b: &Line| (a.start(), a.track) == (b.start(), b.track);
    // Déplacée, ou récrite sur place.
    let text = |a: &Line, b: &Line| !a.text.is_empty() && (&a.text, &a.role, a.signs.len()) == (&b.text, &b.role, b.signs.len());
    let end = |a: &Line, b: &Line| (a.last_frame(), a.track) == (b.last_frame(), b.track);
    let rules: [&dyn Fn(&Line, &Line) -> bool; 4] = [&same, &place, &text, &end];
    let mut twin = vec![None; lines.len()];
    for rule in rules {
        left.retain(|&i| {
            let found = free.iter().position(|&k| rule(&near[k], &lines[i]));
            twin[i] = found.map(|p| free.remove(p));
            twin[i].is_none()
        });
    }
    if let ([k], [i]) = (free.as_slice(), left.as_slice()) {
        twin[*i] = Some(*k);
    }
    for (l, k) in lines.iter_mut().zip(twin) {
        // Sans jumelle, une vieille marque ne doit pas passer pour une neuve.
        let tmp = k.and_then(|k| near[k].ddd.as_ref()?.tmp.clone());
        if l.ddd.as_ref().and_then(|d| d.tmp.as_ref()) != tmp.as_ref() {
            Arc::make_mut(l).ddd.get_or_insert_default().set_tmp(tmp);
        }
    }
}

fn byte_at(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map_or(s.len(), |(i, _)| i)
}

impl Document {
    // ---- Recherche ---------------------------------------------------------

    /// Phrase de la piste couvrant `frame` (une phrase ouverte s'étend jusqu'à la suivante).
    pub fn line_at(&self, track: u8, frame: i64) -> Option<usize> {
        // Deux phrases peuvent partager une image : la plus récente l'emporte.
        self.lines.iter().rposition(|l| l.track == track && l.contains(frame))
            .or_else(|| self.open_line(track).filter(|&i| self.lines[i].start() <= frame))
    }

    /// Phrase non terminée de la piste.
    pub fn open_line(&self, track: u8) -> Option<usize> {
        self.lines.iter().position(|l| l.track == track && l.is_open())
    }

    /// Signe de la piste placé exactement sur `frame`.
    pub fn sign_at(&self, track: u8, frame: i64) -> Option<(usize, usize)> {
        self.lines.iter().enumerate().rev().filter(|(_, l)| l.track == track).find_map(|(i, l)| {
            l.signs.iter().position(|s| s.frame == frame).map(|j| (i, j))
        })
    }

    /// Trie puis retrouve la phrase `i`, identifiée par piste et début.
    fn resort(&mut self, i: usize) -> usize {
        let (t, s) = (self.lines[i].track, self.lines[i].start());
        self.sort();
        self.lines.iter().rposition(|l| l.track == t && l.start() == s).unwrap_or(0)
    }

    /// Vrai si `[a, b]` chevauche une autre phrase de la piste (les bornes peuvent se toucher).
    fn overlaps(&self, track: u8, a: i64, b: i64, except: Option<usize>) -> bool {
        self.lines.iter().enumerate().any(|(i, l)| {
            let hit = (l.start() < b && a < l.last_frame()) || l.start() == a || (a < l.start() && l.start() < b);
            Some(i) != except && l.track == track && hit
        })
    }

    // ---- Navigation --------------------------------------------------------

    /// Repères de navigation : signes de toutes les pistes, boucles et plans. La piste est celle du signe.
    fn marks(&self) -> impl Iterator<Item = (i64, Option<u8>)> + '_ {
        self.lines.iter().flat_map(|l| l.signs.iter().map(|s| (s.frame, Some(l.track))))
            .chain(self.loops.iter().map(|l| (l.frame, None)))
            .chain(self.shots.iter().map(|s| (*s, None)))
    }
    pub fn next_mark(&self, frame: i64) -> Option<(i64, Option<u8>)> {
        self.marks().filter(|m| m.0 > frame).min_by_key(|m| (m.0, m.1.unwrap_or(TRACKS)))
    }
    pub fn prev_mark(&self, frame: i64) -> Option<(i64, Option<u8>)> {
        self.marks().filter(|m| m.0 < frame).min_by_key(|m| (-m.0, m.1.unwrap_or(TRACKS)))
    }
    pub fn next_line(&self, frame: i64, role: Option<&str>) -> Option<usize> {
        self.lines.iter().position(|l| l.start() > frame && (role.is_none() || l.role.as_deref() == role))
    }
    pub fn prev_line(&self, frame: i64, role: Option<&str>) -> Option<usize> {
        self.lines.iter().rposition(|l| l.start() < frame && (role.is_none() || l.role.as_deref() == role))
    }

    // ---- Signes ------------------------------------------------------------

    /// Ajoute un signe sur la piste ; un signe de début crée une phrase. Renvoie la phrase.
    pub fn add_sign(&mut self, track: u8, frame: i64, kind: SignKind) -> Res<usize> {
        if kind.is_in() {
            if self.open_line(track).is_some() {
                return Err("Terminez d'abord la phrase en cours sur cette piste.".into());
            }
            if self.lines.iter().any(|l| l.track == track && l.start() <= frame && frame < l.last_frame().max(l.start() + 1)) {
                return Err("Une phrase existe déjà ici, et ce signe en commence une autre. Les signes à poser dans une phrase sont les touches 4 à 9.".into());
            }
            self.lines.push(Line { track, signs: vec![Sign { frame, kind, anchor: Some(0) }], ..Default::default() });
            return Ok(self.resort(self.lines.len() - 1));
        }
        if kind.is_out() {
            let i = self.open_line(track).filter(|&i| self.lines[i].start() <= frame)
                .ok_or("Aucune phrase en cours à terminer sur cette piste.")?;
            let l = &self.lines[i];
            if frame <= l.last_frame() {
                return Err("La fin doit suivre le dernier signe de la phrase.".into());
            }
            if self.overlaps(track, l.start(), frame, Some(i)) {
                return Err("La phrase en chevaucherait une autre.".into());
            }
            let anchor = Some(l.char_len());
            self.lines[i].signs.push(Sign { frame, kind, anchor });
            return Ok(i);
        }
        let i = self.line_at(track, frame).ok_or("Aucune phrase à cet endroit.")?;
        let (start, last) = (self.lines[i].start(), self.lines[i].last_frame());
        if frame > last && self.overlaps(track, start, frame, Some(i)) {
            return Err("La phrase en chevaucherait une autre.".into());
        }
        let l = &mut self.lines[i];
        if let Some(s) = l.signs.iter_mut().find(|s| s.frame == frame) {
            if s.kind.is_bound() {
                return Err("Un signe de début ou de fin occupe déjà cette image.".into());
            }
            s.kind = kind;
            return Ok(i);
        }
        l.signs.push(Sign { frame, kind, anchor: None });
        l.sort_signs();
        Ok(i)
    }

    /// Ouvre une réaction, ou la ferme si une phrase est ouverte sur la piste.
    pub fn toggle_reaction(&mut self, track: u8, frame: i64, text: &str, auto_close: Option<i64>) -> Res<usize> {
        if self.open_line(track).is_some_and(|i| self.lines[i].start() < frame) {
            return self.add_sign(track, frame, SignKind::OutOpen);
        }
        let i = self.add_sign(track, frame, SignKind::InOpen)?;
        self.lines[i].text = text.into();
        self.lines[i].reac = true;
        if let Some(len) = auto_close {
            // Ne déborde jamais sur la phrase suivante.
            let limit = self.lines.iter().filter(|l| l.track == track && l.start() > frame).map(Line::start).min();
            let end = (frame + len.max(1)).min(limit.unwrap_or(i64::MAX));
            self.add_sign(track, end, SignKind::OutOpen)?;
        }
        Ok(i)
    }

    /// Supprime un signe. Supprimer le début supprime la phrase entière.
    pub fn remove_sign(&mut self, line: usize, sign: usize) {
        if sign == 0 {
            self.lines.remove(line);
        } else {
            self.lines[line].signs.remove(sign);
        }
    }

    /// Déplace un signe sans croiser ses voisins. Renvoie (phrase, image finale).
    pub fn move_sign(&mut self, line: usize, sign: usize, to: i64) -> Res<(usize, i64)> {
        let l = &self.lines[line];
        let lo = if sign > 0 { l.signs[sign - 1].frame + 1 } else { 0 };
        let hi = l.signs.get(sign + 1).map_or(i64::MAX, |s| s.frame - 1);
        if lo > hi {
            return Err("Pas de place pour déplacer ce signe.".into());
        }
        let to = to.clamp(lo, hi);
        let a = if sign == 0 { to } else { l.start() };
        let b = if sign + 1 == l.signs.len() { to } else { l.last_frame() };
        if self.overlaps(l.track, a, b, Some(line)) {
            return Err("La phrase en chevaucherait une autre.".into());
        }
        self.lines[line].signs[sign].frame = to;
        Ok((self.resort(line), to))
    }

    /// Déplace une phrase entière pour qu'elle commence vers `start`. Elle s'arrête au contact de ses voisines
    /// de piste et ne passe pas avant l'image 0. Renvoie (phrase, début obtenu).
    pub fn move_line(&mut self, line: usize, start: i64) -> Res<(usize, i64)> {
        let l = &self.lines[line];
        let (a, b, track) = (l.start(), l.last_frame(), l.track);
        let others = || self.lines.iter().enumerate().filter(move |(i, o)| *i != line && o.track == track).map(|(_, o)| o);
        // Deux phrases ne commencent pas à la même image : une phrase réduite à un signe s'arrête à une image de l'autre.
        let lo = others().filter(|o| o.start() < a).map(|o| o.last_frame().max(o.start() + 1)).max().unwrap_or(0).max(0);
        let hi = others().filter(|o| o.start() > a).map(|o| o.start() - (b - a).max(1)).min().unwrap_or(i64::MAX);
        let to = start.clamp(lo, hi.max(lo));
        if lo > hi || self.overlaps(track, to, to + b - a, Some(line)) {
            return Err("La phrase en chevaucherait une autre.".into());
        }
        self.lines[line].shift(to - a);
        Ok((self.resort(line), to))
    }

    /// Pour chaque phrase, de combien d'images elle a été déplacée entière dans `after` ; zéro si elle a changé autrement.
    /// Les phrases identiques d'une piste gardent leur ordre : aucune opération ne les croise.
    pub fn moved_lines(&self, after: &Document) -> Vec<i64> {
        fn groups(d: &Document) -> HashMap<(u8, Option<&str>, &str, Vec<i64>), Vec<usize>> {
            let mut m: HashMap<_, Vec<usize>> = HashMap::new();
            for (i, l) in d.lines.iter().enumerate() {
                let shape = l.signs.iter().map(|s| s.frame - l.start()).collect();
                m.entry((l.track, l.role.as_deref(), l.text.as_str(), shape)).or_default().push(i);
            }
            m
        }
        let mut moves = vec![0; self.lines.len()];
        let new = groups(after);
        for (k, old) in groups(self) {
            if let Some(new) = new.get(&k).filter(|n| n.len() == old.len()) {
                for (i, j) in old.into_iter().zip(new) {
                    moves[i] = after.lines[*j].start() - self.lines[i].start();
                }
            }
        }
        moves
    }

    /// Changement de plan le plus proche de `frame`, à `tol` images près ; sinon `frame`.
    pub fn snap(&self, frame: i64, tol: i64) -> i64 {
        self.shots.iter().copied().filter(|s| (s - frame).abs() <= tol).min_by_key(|s| (s - frame).abs()).unwrap_or(frame)
    }

    pub fn detach_all(&mut self, line: usize) {
        for s in &mut self.lines[line].signs {
            if !s.kind.is_bound() {
                s.anchor = None;
            }
        }
    }

    /// Bornes autorisées pour l'accroche d'un signe, selon ses voisins accrochés.
    fn anchor_bounds(l: &Line, sign: usize) -> (usize, usize) {
        let lo = l.signs[..sign].iter().filter_map(|s| s.anchor).max().unwrap_or(0);
        let hi = l.signs[sign + 1..].iter().filter_map(|s| s.anchor).min().unwrap_or(l.char_len());
        (lo, hi)
    }

    /// Accroche le signe au caractère `at`, en respectant l'ordre des accroches voisines.
    pub fn attach(&mut self, line: usize, sign: usize, at: usize) -> Res {
        let l = &mut self.lines[line];
        if l.signs[sign].kind.is_bound() {
            return Err("Ce signe est toujours accroché au bord de la phrase.".into());
        }
        let (lo, hi) = Self::anchor_bounds(l, sign);
        if at < lo || at > hi || at == 0 || at >= l.char_len() {
            return Err("Ce caractère ne peut pas être accroché à ce signe.".into());
        }
        l.signs[sign].anchor = Some(at);
        Ok(())
    }

    /// Déplace l'accroche d'un signe d'un caractère (l'accroche d'abord s'il est libre).
    pub fn nudge_anchor(&mut self, line: usize, sign: usize, delta: i64) -> Res {
        let l = &self.lines[line];
        let at = match l.signs[sign].anchor {
            Some(a) => a as i64 + delta,
            None => {
                // Position proportionnelle dans la phrase, comme point de départ.
                let (a, b) = (l.start(), l.last_frame().max(l.start() + 1));
                let x = (l.signs[sign].frame - a) as f64 / (b - a) as f64;
                let (lo, hi) = Self::anchor_bounds(l, sign);
                let lo = lo.max(1) as i64;
                let hi = (hi.min(l.char_len().saturating_sub(1)) as i64).max(lo);
                ((x * l.char_len() as f64).round() as i64).clamp(lo, hi)
            }
        };
        self.attach(line, sign, usize::try_from(at).map_err(|_| "Début du texte atteint.")?)
    }

    /// Accroche le caractère du curseur au signe précédent (`dir < 0`) ou suivant de `frame`.
    pub fn attach_caret(&mut self, line: usize, caret: usize, frame: i64, dir: i32) -> Res {
        let l = &self.lines[line];
        let free = |s: &Sign| !s.kind.is_bound();
        let j = if dir < 0 {
            l.signs.iter().rposition(|s| free(s) && s.frame <= frame)
        } else {
            l.signs.iter().position(|s| free(s) && s.frame > frame)
        };
        self.attach(line, j.ok_or("Aucun signe à accrocher de ce côté.")?, caret)
    }

    // ---- Texte -------------------------------------------------------------

    /// Insère du texte et décale les accroches. Renvoie la nouvelle position du curseur.
    pub fn insert_text(&mut self, line: usize, at: usize, text: &str) -> usize {
        let t: String = text.replace("\r\n", "\n").chars().filter(|c| *c == '\n' || !c.is_control()).collect();
        let n = t.chars().count();
        let l = &mut self.lines[line];
        let at = at.min(l.char_len());
        let b = byte_at(&l.text, at);
        l.text.insert_str(b, &t);
        for s in &mut l.signs {
            if let Some(a) = &mut s.anchor {
                if *a > at || (*a == at && (at > 0 || s.kind.is_out())) {
                    *a += n;
                }
            }
        }
        at + n
    }

    /// Supprime `[from, to)` et ramène les accroches.
    pub fn delete_text(&mut self, line: usize, from: usize, to: usize) {
        let l = &mut self.lines[line];
        let len = l.char_len();
        let (from, to) = (from.min(len), to.min(len));
        if from >= to {
            return;
        }
        let (a, b) = (byte_at(&l.text, from), byte_at(&l.text, to));
        l.text.replace_range(a..b, "");
        let new_len = len - (to - from);
        for s in &mut l.signs {
            if let Some(x) = s.anchor {
                let x = if x >= to { x - (to - from) } else { x.min(from) };
                // Un signe intérieur ramené au bord du texte n'est plus accroché à rien.
                s.anchor = if !s.kind.is_bound() && (x == 0 || x >= new_len) { None } else { Some(x) };
            }
        }
    }

    /// Remplace un passage. Les accroches avant ne bougent pas, celles d'après suivent,
    /// celles du passage gardent leur place relative.
    pub fn replace_text(&mut self, line: usize, range: std::ops::Range<usize>, new: &str) {
        let new: String = new.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
        let l = &mut self.lines[line];
        let (from, to) = (range.start.min(l.char_len()), range.end.min(l.char_len()));
        if from >= to {
            return;
        }
        let (old_n, new_n) = (to - from, new.chars().count());
        let (a, b) = (byte_at(&l.text, from), byte_at(&l.text, to));
        l.text.replace_range(a..b, &new);
        let len = l.char_len();
        for s in &mut l.signs {
            let Some(x) = s.anchor else { continue };
            let x = if x <= from {
                x
            } else if x >= to {
                x + new_n - old_n
            } else {
                from + ((x - from) as f64 * new_n as f64 / old_n as f64).round() as usize
            };
            s.anchor = if !s.kind.is_bound() && (x == 0 || x >= len) { None } else { Some(x) };
        }
    }

    // ---- Phrases -----------------------------------------------------------

    fn slot_free(&self, l: &Line, track: u8) -> bool {
        !(l.is_open() && self.open_line(track).is_some()) && !self.overlaps(track, l.start(), l.last_frame(), None)
    }

    /// Scinde la phrase sur l'image `frame`. Le texte se coupe au caractère `at`, sinon entre les deux mots les plus
    /// proches de cette image. Renvoie la seconde moitié ; la première garde la note, la VO et la marque de DDD.
    pub fn split_line(&mut self, line: usize, frame: i64, at: Option<usize>) -> Res<usize> {
        let l = &self.lines[line];
        if frame <= l.start() || (!l.is_open() && frame >= l.last_frame()) {
            return Err("Placez la tête de lecture à l'intérieur de la phrase, là où la scinder.".into());
        }
        let chars: Vec<char> = l.text.chars().collect();
        let at = at.unwrap_or_else(|| {
            let seg = layout::segments(l).into_iter().rfind(|s| s.frame_start <= frame);
            let x = seg.map_or(0.0, |s| {
                let k = s.frame_end.map_or(1.0, |e| ((frame - s.frame_start) as f64 / (e - s.frame_start) as f64).min(1.0));
                s.char_start as f64 + k * (s.char_end - s.char_start) as f64
            });
            (0..=chars.len()).filter(|&i| i == 0 || i == chars.len() || chars[i].is_whitespace())
                .min_by(|a, b| (*a as f64 - x).abs().total_cmp(&(*b as f64 - x).abs())).unwrap_or(0)
        }).min(chars.len());
        let blank = |c: &&char| c.is_whitespace();
        let end = at - chars[..at].iter().rev().take_while(blank).count();
        let from = at + chars[at..].iter().take_while(blank).count();
        let inside = |a: usize, len: usize| (a > 0 && a < len).then_some(a);

        let mut b = Line { role: l.role.clone(), track: l.track, off: l.off, reac: l.reac, text: chars[from..].iter().collect(), ..Default::default() };
        let n = b.char_len();
        b.signs.push(Sign { frame, kind: SignKind::InOpen, anchor: Some(0) });
        b.signs.extend(l.signs.iter().filter(|s| s.frame > frame).map(|s| Sign {
            anchor: if s.kind.is_out() { Some(n) } else { s.anchor.and_then(|a| inside(a.saturating_sub(from), n)) }, ..s.clone()
        }));
        let a = &mut self.lines[line];
        a.text = chars[..end].iter().collect();
        a.signs.retain(|s| s.frame < frame);
        for s in a.signs.iter_mut().filter(|s| !s.kind.is_bound()) {
            s.anchor = s.anchor.and_then(|x| inside(x, end));
        }
        a.signs.push(Sign { frame, kind: SignKind::OutOpen, anchor: Some(end) });
        self.lines.push(b);
        Ok(self.resort(self.lines.len() - 1))
    }

    /// Réunit la phrase et la suivante de sa piste. Là où elles se touchaient, un signe neutre garde le calage.
    pub fn join_line(&mut self, line: usize) -> Res<usize> {
        let a = &self.lines[line];
        if a.is_open() {
            return Err("Terminez d'abord cette phrase.".into());
        }
        let next = (line + 1..self.lines.len()).find(|&i| self.lines[i].track == a.track).ok_or("Aucune phrase après celle-ci sur cette piste.")?;
        if self.lines[next].role != a.role {
            return Err("La phrase suivante de cette piste a un autre rôle.".into());
        }
        let b = self.lines.remove(next);
        let a = &mut self.lines[line];
        let gap = !a.text.is_empty() && !b.text.is_empty();
        let (end, from) = (a.char_len(), a.char_len() + gap as usize);
        if gap {
            a.text.push(' ');
        }
        a.text += &b.text;
        let len = a.char_len();
        let inside = |x: usize| (x > 0 && x < len).then_some(x);
        for s in a.signs.iter_mut().filter(|s| s.kind.is_out()) {
            (s.kind, s.anchor) = (SignKind::Neutral, inside(end));
        }
        for s in b.signs {
            if s.kind.is_in() {
                if s.frame > a.last_frame() {
                    a.signs.push(Sign { kind: SignKind::Neutral, anchor: inside(from), ..s });
                }
            } else {
                let anchor = if s.kind.is_out() { Some(len) } else { s.anchor.and_then(|x| inside(x + from)) };
                a.signs.push(Sign { anchor, ..s });
            }
        }
        for (x, y) in [(&mut a.note, b.note), (&mut a.vo, b.vo)] {
            if !x.is_empty() && !y.is_empty() {
                x.push(' ');
            }
            *x += &y;
        }
        a.reac &= b.reac;
        Ok(line)
    }

    pub fn set_track(&mut self, line: usize, track: u8) -> Res<usize> {
        let l = &self.lines[line];
        if l.track == track {
            return Ok(line);
        }
        if !self.slot_free(l, track) {
            return Err(format!("La piste {} est déjà occupée à cet endroit.", track + 1));
        }
        self.lines[line].track = track;
        Ok(self.resort(line))
    }

    /// Change plusieurs phrases de piste ou les décale, ensemble. Refusé d'un bloc si l'une rencontre une phrase qui
    /// n'est pas du lot, ou la franchit. Renvoie la piste et le début de chacune.
    pub fn move_lines(&mut self, lines: &[usize], track: Option<u8>, delta: i64) -> Res<Vec<(u8, i64)>> {
        let old: Vec<(u8, i64)> = self.lines.iter().map(|l| (l.track, l.start())).collect();
        if lines.iter().any(|&i| old[i].1 + delta < 0) {
            return Err("Le décalage placerait des phrases avant 00:00:00:00.".into());
        }
        let mut after = self.clone();
        for &i in lines {
            after.lines[i].shift(delta);
            after.lines[i].track = track.unwrap_or(old[i].0);
        }
        let mut mine = vec![false; old.len()];
        lines.iter().for_each(|&i| mine[i] = true);
        for &i in lines.iter().filter(|&&i| delta != 0 || after.lines[i].track != old[i].0) {
            let l = &after.lines[i];
            let (t, a, b) = (l.track, l.start(), l.last_frame());
            let changed = t != old[i].0;
            for (j, o) in after.lines.iter().enumerate().filter(|(j, o)| *j != i && o.track == t && (changed || !mine[*j])) {
                let hit = (o.start() < b && a < o.last_frame()) || o.start() == a || (a < o.start() && o.start() < b);
                if hit || (l.is_open() && o.is_open()) || (!changed && (old[i].1 < old[j].1) != (a < o.start())) {
                    let tc = self.rate.format(old[i].1);
                    return Err(if changed { format!("La piste {} est déjà occupée à la place de la phrase de {tc}.", t + 1) } else { format!("La phrase de {tc} en rencontrerait une autre.") });
                }
            }
        }
        let places = lines.iter().map(|&i| (after.lines[i].track, after.lines[i].start())).collect();
        after.sort();
        *self = after;
        Ok(places)
    }

    /// Colle une phrase à `frame` sur `track`. Coupée puis collée, elle est déplacée : elle garde ses marques
    /// « ddd: », sauf si une autre phrase les porte déjà. Après une copie, l'appelant les a retirées.
    pub fn paste_line(&mut self, src: &Line, track: u8, frame: i64) -> Res<usize> {
        let mut l = src.clone();
        l.shift(frame - l.start());
        l.track = track;
        if l.role.as_deref().is_some_and(|r| self.role(r).is_none()) {
            l.role = None;
        }
        if !self.slot_free(&l, track) {
            return Err("Une phrase existe déjà à cet endroit.".into());
        }
        let taken = |f: fn(&LineExt) -> Option<&String>| {
            let mine = l.ddd.as_ref().and_then(f);
            mine.is_some() && self.lines.iter().any(|o| o.ddd.as_ref().and_then(f) == mine)
        };
        if taken(|d| d.id.as_ref()) || taken(|d| d.tmp.as_ref()) {
            l.ddd = None;
        }
        self.lines.push(l);
        Ok(self.resort(self.lines.len() - 1))
    }

    /// Colle une phrase venue d'un autre document, issu de l'envoi `export`. Les identifiants ne la suivent que si
    /// les deux documents viennent du même envoi.
    pub fn paste_foreign(&mut self, src: &Line, export: Option<&str>, track: u8, frame: i64) -> Res<usize> {
        let mut l = src.clone();
        if export.is_none() || export != self.export_id() {
            l.ddd = None;
        }
        if let Some(d) = &mut l.ddd {
            (d.tmp, d.was) = (None, None);
        }
        self.paste_line(&l, track, frame)
    }

    // ---- Boucles et plans --------------------------------------------------

    /// Une boucle ne peut pas couper une phrase.
    pub fn add_loop(&mut self, frame: i64) -> Res {
        if self.loops.iter().any(|l| l.frame == frame) {
            return Err("Une boucle existe déjà à cette image.".into());
        }
        if self.lines.iter().any(|l| l.start() < frame && frame < l.last_frame()) {
            return Err("Une boucle ne peut pas couper une phrase.".into());
        }
        self.loops.push(Loop { frame, number: 0 });
        self.sort();
        Ok(())
    }

    pub fn add_shot(&mut self, frame: i64) -> Res {
        if self.shots.contains(&frame) {
            return Err("Un changement de plan existe déjà à cette image.".into());
        }
        self.shots.push(frame);
        self.sort();
        Ok(())
    }

    /// Prolonge une réaction maintenue : des « _ » avant la parenthèse fermante, à raison d'un
    /// caractère pour deux images moins deux (mesuré sur un projet Cappella 3.7) ; la fin suit la lecture.
    pub fn extend_reaction(&mut self, line: usize, frame: i64) {
        let l = &self.lines[line];
        let elapsed = frame - l.start();
        if elapsed <= 1 {
            return;
        }
        let limit = self.lines.iter().filter(|o| o.track == l.track && o.start() > l.start()).map(Line::start).min();
        let l = &mut self.lines[line];
        if let Some(s) = l.signs.iter_mut().find(|s| s.kind.is_out()) {
            s.frame = frame.min(limit.unwrap_or(i64::MAX));
        }
        if l.text == "X" {
            return;
        }
        let mut at = l.char_len() - l.text.ends_with(')') as usize;
        while (at as i64) < elapsed / 2 - 2 {
            self.insert_text(line, at, "_");
            at += 1;
        }
    }

    // ---- Document ----------------------------------------------------------

    /// Décale toute la rythmo. Refusé si un élément passait sous zéro.
    pub fn shift_all(&mut self, delta: i64) -> Res {
        let min = self.lines.iter().map(Line::start).chain(self.loops.iter().map(|l| l.frame)).chain(self.shots.iter().copied()).min();
        if min.is_some_and(|m| m + delta < 0) {
            return Err("Le décalage placerait des éléments avant 00:00:00:00.".into());
        }
        self.lines.iter_mut().for_each(|l| l.shift(delta));
        self.loops.iter_mut().for_each(|l| l.frame += delta);
        self.shots.iter_mut().for_each(|s| *s += delta);
        Ok(())
    }

    /// Suit un nouveau montage. `scenes` : (première image, image de fin exclue, nouvelle première image), dans l'ordre.
    /// Ce qui n'est dans aucune scène s'en va. Une phrase à cheval sur une coupe suit la scène de son milieu, et porte une note.
    /// Renvoie (phrases retirées, phrases à vérifier).
    pub fn conform(&mut self, scenes: &[(i64, i64, i64)]) -> (usize, usize) {
        let find = |f: i64| scenes.iter().find(|s| s.0 <= f && f < s.1);
        let place = |f: i64| find(f).map(|s| f - s.0 + s.2);
        let before = self.lines.len();
        let mut check = 0;
        for mut l in std::mem::take(&mut self.lines) {
            let Some(s) = find((l.start() + l.last_frame()) / 2) else { continue };
            if l.start() < s.0 || l.last_frame() > s.1 {
                let note = "À vérifier : la scène change ici.";
                l.note = if l.note.is_empty() { note.into() } else { format!("{note}\n{}", l.note) };
                check += 1;
            }
            let start = (l.start() - s.0 + s.2).max(0);
            // Deux phrases rapprochées par une coupe peuvent se gêner : la seconde prend une piste libre.
            let track = l.track;
            l.shift(start - l.start());
            let free = |t: u8, d: &Document| !d.lines.iter().any(|o| o.track == t && o.start() < l.last_frame().max(l.start() + 1) && l.start() < o.last_frame().max(o.start() + 1));
            if let Some(t) = std::iter::once(track).chain(0..TRACKS).find(|t| free(*t, self)) {
                l.track = t;
                self.lines.push(l);
            }
        }
        let gone = before - self.lines.len();
        self.loops = self.loops.iter().filter_map(|l| Some(Loop { frame: place(l.frame)?, number: l.number })).collect();
        self.shots = self.shots.iter().filter_map(|s| place(*s)).collect();
        self.bookmarks = self.bookmarks.iter().filter_map(|b| Some(Bookmark { frame: place(b.frame)?, label: b.label.clone() })).collect();
        self.sort();
        (gone, check)
    }

    pub fn remove_role(&mut self, id: &str) -> Res {
        let n = self.lines_of(id);
        if n > 0 {
            let name = self.role(id).map_or("", |r| &r.name);
            return Err(format!("Impossible de supprimer le rôle « {name} » affecté à {n} phrases."));
        }
        self.roles.retain(|r| r.id != id);
        Ok(())
    }

    /// Importe des rôles en ignorant ceux dont le nom existe déjà. Renvoie le nombre ajouté.
    pub fn import_roles(&mut self, roles: &[Role]) -> usize {
        let mut n = 0;
        for r in roles {
            if self.role_by_name(&r.name).is_none() {
                let id = self.make_role_id(&r.name);
                self.roles.push(Role { id, ..r.clone() });
                n += 1;
            }
        }
        self.sort_roles();
        n
    }

    /// Ajoute des phrases proposées, sans rôle, sur la première piste libre : début, fin, texte, réaction.
    /// Une phrase déjà là est ignorée. Renvoie (ajoutées, ignorées).
    pub fn add_proposals(&mut self, list: &[(i64, i64, String, bool)]) -> (usize, usize) {
        let (mut added, mut skipped) = (0, 0);
        for (start, end, text, reac) in list {
            let (start, end) = (*start, (*end).max(*start + 1));
            let known = self.lines.iter().any(|l| l.start() == start && l.text == *text);
            let line = Line {
                text: text.clone(),
                reac: *reac,
                signs: vec![
                    Sign { frame: start, kind: SignKind::InOpen, anchor: Some(0) },
                    Sign { frame: end, kind: SignKind::OutOpen, anchor: Some(text.chars().count()) },
                ],
                ..Default::default()
            };
            let inside = start >= 0 && end < self.rate.frames_per_day();
            if inside && !known && (0..TRACKS).any(|t| self.paste_line(&line, t, start).is_ok()) {
                added += 1;
            } else {
                skipped += 1;
            }
        }
        (added, skipped)
    }

    /// Fusionne la détection d'un autre document (phrases, boucles, plans).
    /// Une phrase qui en chevaucherait une autre va sur une piste libre, sinon elle est ignorée.
    /// Renvoie (ajoutées, ignorées).
    pub fn import_detection(&mut self, mut other: Document) -> (usize, usize) {
        other.set_rate(self.rate);
        self.import_roles(&other.roles);
        let (mut added, mut skipped) = (0, 0);
        for l in &other.lines {
            let role = other.role_of(l).and_then(|r| self.role_by_name(&r.name)).map(|r| r.id.clone());
            let l2 = Line { role, ddd: None, ..l.clone() };
            let mut tracks = std::iter::once(l.track).chain((0..TRACKS).filter(|t| *t != l.track));
            if tracks.any(|t| self.paste_line(&l2, t, l.start()).is_ok()) {
                added += 1;
            } else {
                skipped += 1;
            }
        }
        self.loops.extend(other.loops);
        self.shots.extend(other.shots);
        self.sort();
        (added, skipped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SignKind::*;

    #[test]
    fn an_open_line_goes_up_to_its_neighbour() {
        let mut d = doc(); // 100..150
        d.add_sign(0, 200, InOpen).unwrap();
        assert_eq!(d.move_line(1, 0).unwrap(), (1, 150), "au contact de la précédente");
        let mut d = Document::new();
        d.add_sign(0, 10, InOpen).unwrap();
        d.paste_line(&doc().lines[0], 0, 100).unwrap();
        assert_eq!(d.move_line(0, 130).unwrap(), (0, 99), "juste avant la suivante");
    }

    #[test]
    fn a_line_splits_and_joins() {
        let mut d = Document::new();
        d.add_sign(0, 100, InClose).unwrap();
        d.insert_text(0, 0, "Tu viens, ou tu restes ?");
        d.add_sign(0, 130, Mpb).unwrap();
        d.add_sign(0, 180, A).unwrap();
        d.add_sign(0, 200, OutClose).unwrap();
        d.attach(0, 1, 3).unwrap(); // « viens »
        d.attach(0, 2, 16).unwrap(); // « restes »
        d.lines[0].note = "bas".into();
        let whole = d.clone();
        for bad in [100, 200, 50] {
            assert!(d.split_line(0, bad, None).is_err() && d == whole);
        }
        // Au plus près de l'image 158 : entre « viens, » et « ou ».
        assert_eq!(d.split_line(0, 158, None), Ok(1));
        assert_eq!((d.lines[0].text.as_str(), d.lines[1].text.as_str()), ("Tu viens,", "ou tu restes ?"));
        let marks = |d: &Document, i: usize| d.lines[i].signs.iter().map(|s| (s.frame, s.kind, s.anchor)).collect::<Vec<_>>();
        assert_eq!(marks(&d, 0), [(100, InClose, Some(0)), (130, Mpb, Some(3)), (158, OutOpen, Some(9))]);
        assert_eq!(marks(&d, 1), [(158, InOpen, Some(0)), (180, A, Some(6)), (200, OutClose, Some(14))]);
        assert_eq!((d.lines[0].note.as_str(), d.lines[1].note.as_str()), ("bas", ""));
        // Réunies, elles retrouvent leur texte, et la coupure reste calée.
        assert_eq!(d.join_line(0), Ok(0));
        assert_eq!((d.lines.len(), &d.lines[0].text), (1, &whole.lines[0].text));
        assert_eq!(marks(&d, 0), [(100, InClose, Some(0)), (130, Mpb, Some(3)), (158, Neutral, Some(9)), (180, A, Some(16)), (200, OutClose, Some(24))]);
        assert!(d.join_line(0).is_err(), "rien après");
        // Au curseur, même au milieu d'un mot ; une phrase ouverte le reste.
        d.lines[0].signs.pop();
        d.split_line(0, 190, Some(5)).unwrap();
        assert_eq!((d.lines[0].text.as_str(), d.lines[1].text.as_str()), ("Tu vi", "ens, ou tu restes ?"));
        assert!(!d.lines[0].is_open() && d.lines[1].is_open());
        // Deux rôles ne se mélangent pas.
        d.lines[1].role = d.add_role("Zoé").ok();
        assert!(d.join_line(0).is_err());
    }

    #[test]
    fn a_new_cut_moves_the_lines() {
        let mut d = Document::new();
        for (a, b) in [(10, 40), (110, 140), (190, 220), (310, 340)] {
            d.add_sign(0, a, SignKind::InOpen).unwrap();
            d.add_sign(0, b, SignKind::OutOpen).unwrap();
        }
        (d.shots, d.loops) = (vec![0, 100, 300], vec![Loop { frame: 0, number: 1 }, Loop { frame: 105, number: 2 }]);
        // La scène 100..200 est coupée, et 50 images entrent avant 300.
        assert_eq!(d.conform(&[(0, 100, 0), (200, 300, 100), (300, 400, 250)]), (1, 1));
        assert_eq!(d.lines.iter().map(|l| (l.start(), l.last_frame())).collect::<Vec<_>>(), [(10, 40), (90, 120), (260, 290)]);
        assert!(d.lines[1].note.starts_with("À vérifier"), "à cheval sur la coupe");
        assert_eq!((d.shots.clone(), d.loops.len()), (vec![0, 250], 1));
    }

    #[test]
    fn moved_lines_are_recognised() {
        let mut d = doc(); // 100..150, piste 1
        let twin = d.lines[0].clone();
        d.paste_line(&twin, 0, 200).unwrap();
        let before = d.clone();
        assert_eq!(before.moved_lines(&d), [0, 0]);
        d.move_line(1, 210).unwrap();
        assert_eq!(before.moved_lines(&d), [0, 10]);
        assert_eq!(d.moved_lines(&before), [0, -10], "dans l'autre sens, pour Annuler");
        // Deux phrases identiques décalées d'autant que leur écart : elles ne se confondent pas.
        let mut d = before.clone();
        d.shift_all(100).unwrap();
        assert_eq!(before.moved_lines(&d), [100, 100]);
        // Étirée, ou une de plus : rien n'a été déplacé.
        let mut d = before.clone();
        d.move_sign(1, 2, 260).unwrap();
        assert_eq!(before.moved_lines(&d), [0, 0]);
        let mut d = before.clone();
        d.paste_line(&twin, 0, 10).unwrap();
        assert_eq!(before.moved_lines(&d), [0, 0]);
    }

    fn doc() -> Document {
        let mut d = Document::new();
        d.add_sign(0, 100, InOpen).unwrap();
        d.insert_text(0, 0, "Bonjour");
        d.add_sign(0, 120, Mpb).unwrap();
        d.add_sign(0, 150, OutOpen).unwrap();
        d
    }
    fn anchors(d: &Document) -> Vec<Option<usize>> {
        d.lines[0].signs.iter().map(|s| s.anchor).collect()
    }

    #[test]
    fn build_a_line() {
        let d = doc();
        assert_eq!(anchors(&d), [Some(0), None, Some(7)]);
        assert!(!d.lines[0].is_open());
        assert_eq!(d.line_at(0, 100), Some(0));
        assert_eq!(d.line_at(0, 151), None);
        assert_eq!(d.line_at(1, 120), None);
    }

    #[test]
    fn proposals_take_free_tracks() {
        let mut d = doc();
        let p = |a, b, t: &str, r| (a, b, t.to_string(), r);
        let list = [p(110, 140, "(rire)", true), p(300, 300, "Deux", false), p(-5, 10, "avant", false)];
        assert_eq!(d.add_proposals(&list), (2, 1));
        assert!(d.lines[1].track == 1 && d.lines[1].reac && d.lines[1].role.is_none() && !d.lines[1].is_open());
        assert!(d.lines[2].track == 0 && d.lines[2].last_frame() == 301);
        assert_eq!(d.add_proposals(&list), (0, 3), "déjà là");
    }

    #[test]
    fn forbidden_signs() {
        let mut d = doc();
        assert!(d.add_sign(0, 130, InOpen).is_err(), "dans une phrase");
        assert!(d.add_sign(0, 100, InOpen).is_err(), "même début");
        assert!(d.add_sign(0, 200, Mpb).is_err(), "hors phrase");
        assert!(d.add_sign(0, 140, OutClose).is_err(), "déjà fermée");
        d.add_sign(0, 150, InClose).expect("une phrase peut commencer où l'autre finit");
        assert!(d.add_sign(0, 300, InOpen).is_err(), "phrase en cours");
        d.add_sign(0, 160, OutOpen).expect("la seconde se ferme normalement");
    }

    #[test]
    fn closing_cannot_swallow_next_line() {
        let mut d = doc();
        d.add_sign(0, 50, InOpen).unwrap();
        assert!(d.clone().add_sign(0, 60, OutOpen).is_ok());
        assert!(d.clone().add_sign(0, 100, OutOpen).is_ok(), "bornes jointives");
        assert!(d.add_sign(0, 200, OutOpen).is_err());
    }

    #[test]
    fn text_edits_move_anchors() {
        let mut d = doc();
        d.attach(0, 1, 3).unwrap();
        d.insert_text(0, 0, "Oh ");
        assert_eq!(anchors(&d), [Some(0), Some(6), Some(10)]);
        d.insert_text(0, 10, " !");
        assert_eq!(anchors(&d), [Some(0), Some(6), Some(12)]);
        d.delete_text(0, 0, 3);
        assert_eq!(anchors(&d), [Some(0), Some(3), Some(9)]);
        d.delete_text(0, 0, 99);
        assert_eq!(d.lines[0].text, "");
        assert_eq!(anchors(&d), [Some(0), None, Some(0)]);
        d.insert_text(0, 0, "été");
        assert_eq!(anchors(&d), [Some(0), None, Some(3)]);
    }

    #[test]
    fn attach_respects_order() {
        let mut d = doc();
        d.add_sign(0, 130, Neutral).unwrap();
        d.attach(0, 2, 4).unwrap();
        assert!(d.attach(0, 1, 5).is_err());
        assert!(d.attach(0, 1, 0).is_err());
        d.attach(0, 1, 2).unwrap();
        d.nudge_anchor(0, 1, 1).unwrap();
        assert_eq!(anchors(&d), [Some(0), Some(3), Some(4), Some(7)]);
        d.detach_all(0);
        assert_eq!(anchors(&d), [Some(0), None, None, Some(7)]);
        d.nudge_anchor(0, 1, 1).unwrap();
        assert!(d.lines[0].signs[1].anchor.is_some());
    }

    #[test]
    fn signs_cannot_cross() {
        let mut d = doc();
        assert_eq!(d.move_sign(0, 1, 500).unwrap(), (0, 149));
        assert_eq!(d.move_sign(0, 0, 500).unwrap(), (0, 148));
        assert_eq!(d.move_sign(0, 0, -10).unwrap(), (0, 0));
    }

    #[test]
    fn moving_cannot_overlap_neighbour() {
        let mut d = doc();
        d.add_sign(0, 160, InOpen).unwrap();
        d.add_sign(0, 180, OutOpen).unwrap();
        assert!(d.move_sign(0, 2, 170).is_err());
        assert!(d.move_sign(0, 2, 160).is_ok());
    }

    #[test]
    fn reactions() {
        let mut d = Document::new();
        d.toggle_reaction(1, 10, "ah", None).unwrap();
        assert!(d.lines[0].is_open() && d.lines[0].reac);
        d.toggle_reaction(1, 20, "ah", None).unwrap();
        assert_eq!(d.lines[0].out(), Some(20));
        d.toggle_reaction(1, 12, "oh", Some(5)).unwrap_err();
        d.toggle_reaction(1, 5, "oh", Some(50)).unwrap();
        assert_eq!(d.lines[0].out(), Some(10), "limitée par la phrase suivante");
    }

    #[test]
    fn tracks_and_paste() {
        let mut d = doc();
        let copy = d.lines[0].clone();
        assert!(d.paste_line(&copy, 0, 120).is_err());
        d.paste_line(&copy, 1, 100).unwrap();
        assert!(d.set_track(0, 1).is_err());
        d.set_track(0, 2).unwrap();
        assert_eq!(d.lines.iter().map(|l| l.track).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn loops_renumber() {
        let mut d = Document::new();
        d.first_loop = 5;
        d.add_loop(100).unwrap();
        d.add_loop(50).unwrap();
        assert!(d.add_loop(50).is_err());
        assert_eq!(d.loops, [Loop { frame: 50, number: 5 }, Loop { frame: 100, number: 6 }]);
        d.loops.remove(0);
        d.renumber_loops();
        assert_eq!(d.loops, [Loop { frame: 100, number: 5 }]);
    }

    #[test]
    fn shift_refuses_negative() {
        let mut d = doc();
        assert!(d.shift_all(-101).is_err());
        assert_eq!(d.lines[0].start(), 100);
        d.shift_all(-100).unwrap();
        assert_eq!(d.lines[0].start(), 0);
    }

    #[test]
    fn roles_are_unique_and_protected() {
        let mut d = doc();
        let id = d.add_role("Policier").unwrap();
        assert!(d.add_role("  policier ").is_err());
        assert!(d.add_role(" ").is_err());
        d.lines[0].role = Some(id.clone());
        assert!(d.remove_role(&id).is_err());
        assert_eq!(d.add_role("1er garde").unwrap(), "_1er_garde");
    }

    #[test]
    fn import_moves_to_free_track() {
        let mut d = doc();
        let mut o = doc();
        let id = o.add_role("Zoé").unwrap();
        o.lines[0].role = Some(id);
        assert_eq!(d.import_detection(o), (1, 0));
        assert_eq!(d.lines[1].track, 1);
        assert_eq!(d.role_name(&d.lines[1]), "Zoé");
    }

    #[test]
    fn loops_cannot_cut_lines() {
        let mut d = doc();
        assert!(d.add_loop(120).is_err());
        d.add_loop(100).unwrap();
        d.add_loop(150).unwrap();
    }

    #[test]
    fn held_reactions_stretch() {
        let mut d = Document::new();
        d.toggle_reaction(0, 10, "(réac)", None).unwrap();
        d.extend_reaction(0, 11);
        assert_eq!(d.lines[0].text, "(réac)");
        // (durée, nombre de « _ ») relevés dans un projet réel.
        for (n, underscores) in [(16, 1), (18, 2), (19, 2), (20, 3), (22, 4), (120, 53)] {
            d.extend_reaction(0, 10 + n);
            assert_eq!(d.lines[0].text.matches('_').count(), underscores, "{n} images");
        }
        let mut d = Document::new();
        d.toggle_reaction(0, 10, "oh", Some(10)).unwrap();
        d.toggle_reaction(0, 40, "ah", Some(10)).unwrap();
        d.extend_reaction(0, 60);
        assert_eq!(d.lines[0].out(), Some(40), "ne mord pas sur la phrase suivante");
    }

    #[test]
    fn navigation_sees_every_track_loops_and_shots() {
        let mut d = doc();
        d.add_sign(2, 110, InOpen).unwrap();
        d.add_loop(90).unwrap();
        d.add_shot(105).unwrap();
        assert_eq!(d.next_mark(0), Some((90, None)));
        assert_eq!(d.next_mark(100), Some((105, None)));
        assert_eq!(d.next_mark(105), Some((110, Some(2))));
        assert_eq!(d.prev_mark(110), Some((105, None)));
        assert_eq!(d.prev_mark(90), None);
    }

    #[test]
    fn undo_redo() {
        let mut d = doc();
        let mut h = History::default();
        let before = d.clone();
        h.push(d.clone());
        d.lines.clear();
        assert!(h.undo(&mut d) && d == before);
        assert!(h.redo(&mut d) && d.lines.is_empty());
        assert!(!h.redo(&mut d));
    }

    #[test]
    fn history_shares_unchanged_lines() {
        let mut d = Document::new();
        for i in 0..100 {
            d.add_sign(0, i * 100, InOpen).unwrap();
            d.add_sign(0, i * 100 + 50, OutOpen).unwrap();
        }
        let mut h = History::default();
        let mut states = vec![d.clone()];
        for i in 0..20usize {
            h.push(d.clone());
            match i % 4 {
                0 => d.lines[50].off ^= true,
                1 => {
                    d.lines.remove(i);
                }
                2 => {
                    d.add_sign(1, 1000 + i as i64, InOpen).unwrap();
                    d.lines.retain(|l| l.track == 0 || !l.is_open());
                }
                _ => {
                    d.add_role(&format!("Rôle {i}")).unwrap();
                }
            }
            states.push(d.clone());
        }
        let shared = |a: &Snapshot, b: &Snapshot| a.lines.iter().filter(|l| b.lines.iter().any(|m| Arc::ptr_eq(l, m))).count();
        for w in h.undo.windows(2) {
            assert!(shared(&w[0], &w[1]) + 3 >= w[1].lines.len(), "presque tout est partagé");
        }
        for s in states.iter().rev().skip(1) {
            assert!(h.undo(&mut d) && d == *s);
        }
        for s in &states[1..] {
            assert!(h.redo(&mut d) && d == *s);
        }
    }

    #[test]
    fn a_whole_line_moves_up_to_its_neighbours() {
        let mut d = doc(); // 100..150 « Bonjour »
        d.add_sign(0, 200, InOpen).unwrap();
        d.add_sign(0, 230, OutOpen).unwrap(); // 200..230
        let before = d.lines[1].clone();
        assert_eq!(d.move_line(1, 210).unwrap(), (1, 210));
        assert_eq!(d.lines[1].signs.iter().map(|s| s.frame - 210).collect::<Vec<_>>(), before.signs.iter().map(|s| s.frame - 200).collect::<Vec<_>>());
        assert_eq!((d.lines[1].text.as_str(), &d.lines[1].role), (before.text.as_str(), &before.role));
        // Contre la voisine : s'arrête au contact, sans erreur.
        assert_eq!(d.move_line(1, 120).unwrap(), (1, 150));
        assert_eq!(d.move_line(0, 9000).unwrap(), (0, 100), "bloquée par la phrase qui la suit");
        assert_eq!(d.move_line(0, -50).unwrap(), (0, 0), "pas avant le début");
    }

    #[test]
    fn an_open_line_moves_too() {
        let mut d = doc();
        d.add_sign(0, 300, InOpen).unwrap();
        assert!(d.lines[1].is_open());
        assert_eq!(d.move_line(1, 400).unwrap(), (1, 400));
        assert_eq!(d.move_line(1, 10).unwrap(), (1, 150));
    }

    #[test]
    fn several_lines_move_together_or_not_at_all() {
        let mut d = Document::new();
        for (t, a, b) in [(0, 100, 150), (0, 150, 200), (0, 300, 350), (1, 100, 150)] {
            d.add_sign(t, a, InOpen).unwrap();
            d.add_sign(t, b, OutOpen).unwrap();
        }
        let places = |d: &Document| d.lines.iter().map(|l| (l.track, l.start())).collect::<Vec<_>>();
        let at = |d: &Document, t: u8, s: i64| d.lines.iter().position(|l| (l.track, l.start()) == (t, s)).unwrap();
        // Deux phrases collées avancent ensemble, sans se gêner.
        let two = [at(&d, 0, 100), at(&d, 0, 150)];
        assert_eq!(d.move_lines(&two, None, 100).unwrap(), [(0, 200), (0, 250)]);
        let before = d.clone();
        let two = [at(&d, 0, 200), at(&d, 0, 250)];
        // Contre la suivante, par-dessus elle, ou avant le début : rien ne bouge.
        for by in [20, 300, -201] {
            assert!(d.move_lines(&two, None, by).is_err(), "{by}");
        }
        assert_eq!(d, before);
        // Une piste occupée refuse tout le lot ; une piste libre le prend.
        let both = [at(&d, 0, 200), at(&d, 1, 100)];
        assert_eq!(d.move_lines(&both, Some(1), 0).unwrap(), [(1, 200), (1, 100)]);
        assert_eq!(places(&d), [(1, 100), (1, 200), (0, 250), (0, 300)]);
        let clash = [at(&d, 1, 200), at(&d, 0, 250)];
        assert!(d.move_lines(&clash, Some(0), 30).is_err());
    }

    #[test]
    fn signs_snap_to_near_shots() {
        let mut d = Document::new();
        d.add_shot(100).unwrap();
        d.add_shot(200).unwrap();
        assert_eq!(d.snap(103, 4), 100);
        assert_eq!(d.snap(197, 4), 200);
        assert_eq!(d.snap(105, 4), 105, "trop loin");
        assert_eq!(d.snap(150, 60), 100, "le plus proche, à égalité le premier");
    }
}
