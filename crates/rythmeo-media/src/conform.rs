//! Compare le son de deux montages du même film pour retrouver chaque scène dans le nouveau.

use crate::wave::RATE;

/// Une scène gardée : du temps `from` à `to` dans l'ancien montage, à partir de `at` dans le nouveau, en secondes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scene {
    pub from: f64,
    pub to: f64,
    pub at: f64,
}

/// Crêtes regroupées par dixième de seconde pour chercher vite.
const COARSE: usize = RATE / 10;
/// Fenêtre comparée : quatre secondes, une toutes les secondes.
const WINDOW: usize = 40;
const STEP: usize = 10;
/// Ressemblance exigée, de 0 à 1.
const ALIKE: f32 = 0.85;

fn coarse(p: &[u8]) -> Vec<f32> {
    p.chunks(COARSE).map(|c| (1.0 + c.iter().map(|x| *x as f32).sum::<f32>() / c.len() as f32).ln()).collect()
}

/// Ressemblance de deux tranches de même longueur ; nulle si l'une est plate (silence).
fn alike(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len() as f32;
    let (ma, mb) = (a.iter().sum::<f32>() / n, b.iter().sum::<f32>() / n);
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (x - ma, y - mb);
        (ab, aa, bb) = (ab + x * y, aa + x * x, bb + y * y);
    }
    if aa / n < 0.02 || bb / n < 0.02 { 0.0 } else { ab / (aa * bb).sqrt() }
}

/// Scènes de `old` retrouvées dans `new`, dans l'ordre de l'ancien montage.
/// shortcut: compare le volume du son ; un film presque muet ou entièrement remixé demande une comparaison d'images.
pub fn scenes(old: &[u8], new: &[u8]) -> Vec<Scene> {
    // Un mixage plus fort ou plus faible dans l'ensemble est ramené au même niveau.
    let mean = |p: &[u8]| p.iter().map(|x| *x as f64).sum::<f64>() / p.len().max(1) as f64;
    let gain = mean(old) / mean(new).max(1.0);
    let new: &[u8] = &new.iter().map(|x| (*x as f64 * gain).min(255.0) as u8).collect::<Vec<_>>();
    let (a, b) = (coarse(old), coarse(new));
    if a.len() < WINDOW || b.len() < WINDOW {
        return Vec::new();
    }
    let last = b.len() - WINDOW;
    // Meilleur endroit entre `from` et `to`, s'il se détache des autres.
    let find = |w: &[f32], from: usize, to: usize| -> Option<usize> {
        let mut best = (0usize, 0.0f32);
        let score: Vec<f32> = (from..=to.min(last)).map(|j| alike(w, &b[j..j + WINDOW])).collect();
        for (k, s) in score.iter().enumerate() {
            if *s > best.1 {
                best = (k, *s);
            }
        }
        let other = score.iter().enumerate().filter(|(k, _)| k.abs_diff(best.0) > STEP).map(|x| *x.1).fold(0.0, f32::max);
        (best.1 >= ALIKE && best.1 - other > 0.04).then_some(from + best.0)
    };
    let mut hits: Vec<(usize, i64)> = Vec::new();
    let mut shift = 0i64;
    for i in (0..=a.len() - WINDOW).step_by(STEP) {
        let w = &a[i..i + WINDOW];
        // Au même décalage d'abord : un film change peu d'un montage à l'autre. Sinon, partout.
        let here = (i as i64 + shift).max(0) as usize;
        let near = (here <= last && (here.saturating_sub(1)..=(here + 1).min(last)).any(|j| alike(w, &b[j..j + WINDOW]) >= 0.95)).then_some(here);
        if let Some(j) = near.or_else(|| find(w, 0, last)) {
            let s = j as i64 - i as i64;
            // Deux dixièmes d'écart restent la même scène.
            shift = if (s - shift).abs() <= 2 { shift } else { s };
            hits.push((i, shift));
        }
    }
    // Un décalage vu une seule fois est un hasard.
    let mut runs: Vec<(usize, usize, i64)> = Vec::new();
    for (i, s) in hits {
        match runs.last_mut() {
            Some(r) if r.2 == s => r.1 = i + WINDOW,
            _ => runs.push((i, i + WINDOW, s)),
        }
    }
    runs.retain(|r| r.1 - r.0 > WINDOW);
    let mut merged: Vec<(usize, usize, i64)> = Vec::new();
    for r in runs {
        match merged.last_mut() {
            Some(m) if m.2 == r.2 => m.1 = r.1,
            _ => merged.push(r),
        }
    }

    // Au centième : décalage exact, puis bords de chaque scène.
    let fine = |r: &(usize, usize, i64)| -> i64 {
        let (from, to) = (r.0 * COARSE, (r.1 * COARSE).min(old.len()).min((r.0 + 600) * COARSE));
        let base = r.2 * COARSE as i64;
        (base - 25..=base + 25).min_by_key(|s| {
            (from..to).map(|i| match usize::try_from(i as i64 + s).ok().and_then(|j| new.get(j)) {
                Some(y) => old[i].abs_diff(*y) as u64,
                None => 255,
            }).sum::<u64>()
        }).unwrap_or(base)
    };
    let mut shifts: Vec<i64> = merged.iter().map(fine).collect();
    // Deux passages peuvent se ressembler de loin : au centième de seconde, seule la même scène tient.
    let sure: Vec<bool> = merged.iter().zip(&shifts).map(|(r, s)| {
        let at = |i: usize| usize::try_from(i as i64 + s).ok().filter(|j| *j < new.len());
        let pairs: (Vec<f32>, Vec<f32>) = (r.0 * COARSE..(r.1 * COARSE).min(old.len())).filter_map(|i| Some((old[i] as f32, new[at(i)?] as f32))).unzip();
        alike(&pairs.0, &pairs.1) >= ALIKE
    }).collect();
    let mut keep = sure.iter();
    merged.retain(|_| *keep.next().unwrap());
    let mut keep = sure.iter();
    shifts.retain(|_| *keep.next().unwrap());
    let gap = |i: usize, s: i64| usize::try_from(i as i64 + s).ok().and_then(|j| new.get(j)).map_or(64, |y| old[i].abs_diff(*y) as i64);
    let mut out: Vec<Scene> = Vec::new();
    let mut start = 0usize;
    for (k, r) in merged.iter().enumerate() {
        // Avant la première scène et après la dernière : on prolonge tant que le son correspond.
        if k == 0 {
            start = r.0 * COARSE;
            while start > 0 && (start.saturating_sub(20)..start).map(|i| gap(i, shifts[0])).sum::<i64>() < 20 * 12 {
                start = start.saturating_sub(10);
            }
        }
        let (end, next) = match merged.get(k + 1) {
            None => {
                let mut end = (r.1 * COARSE).min(old.len());
                while end < old.len() && (end..(end + 20).min(old.len())).map(|i| gap(i, shifts[k])).sum::<i64>() < 20 * 12 {
                    end = (end + 10).min(old.len());
                }
                (end, end)
            }
            Some(n) => {
                // Entre deux scènes, la coupe est là où l'ancien son cesse de suivre l'une pour suivre l'autre.
                let (lo, hi) = (r.0.max(r.1.saturating_sub(2 * WINDOW)) * COARSE, ((n.0 + WINDOW) * COARSE).min(old.len()));
                let limit = 14i64;
                // Fin de la scène k : cumul le plus bas de (écart - seuil).
                let (mut sum, mut best, mut end) = (0i64, 0i64, lo);
                for i in lo..hi {
                    sum += gap(i, shifts[k]) - limit;
                    if sum < best {
                        (best, end) = (sum, i + 1);
                    }
                }
                let (mut sum, mut best, mut next) = (0i64, 0i64, hi);
                for i in (end..hi).rev() {
                    sum += gap(i, shifts[k + 1]) - limit;
                    if sum < best {
                        (best, next) = (sum, i);
                    }
                }
                (end, next)
            }
        };
        let sec = |i: i64| i as f64 / RATE as f64;
        if end > start {
            out.push(Scene { from: sec(start as i64), to: sec(end as i64), at: sec(start as i64 + shifts[k]) });
        }
        start = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Son d'essai, différent à chaque instant, en centièmes de seconde.
    fn film(seconds: usize, seed: u32) -> Vec<u8> {
        let mut x = seed;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        let mut v = Vec::new();
        while v.len() < seconds * RATE {
            let (level, len) = (next() % 200, 8 + next() % 60);
            v.extend((0..len).map(|_| (level + next() % 25) as u8));
        }
        v.truncate(seconds * RATE);
        v
    }

    #[test]
    fn finds_every_scene_of_a_new_cut() {
        let old = film(600, 7);
        let cut = |a: usize, b: usize| old[a * RATE..b * RATE].to_vec();
        // Carton ajouté au début, 100..130 coupé, 40 s insérées à 300, fin raccourcie.
        let new = [film(5, 99), cut(0, 100), cut(130, 300), film(40, 55), cut(300, 580)].concat();
        let s = scenes(&old, &new);
        let want = [(0.0, 100.0, 5.0), (130.0, 300.0, 105.0), (300.0, 580.0, 315.0)];
        assert_eq!(s.len(), want.len(), "{s:?}");
        for (s, w) in s.iter().zip(want) {
            // Une image et demie à 25 i/s, au plus, sur les bords ; le décalage, lui, est exact.
            assert!((s.from - w.0).abs() <= 0.3 && (s.to - w.1).abs() <= 0.3, "{s:?} {w:?}");
            assert!(((s.at - s.from) - (w.2 - w.0)).abs() < 0.011, "{s:?} {w:?}");
        }
    }

    #[test]
    fn same_film_and_unrelated_film() {
        let old = film(120, 3);
        assert_eq!(scenes(&old, &old), [Scene { from: 0.0, to: 120.0, at: 0.0 }]);
        for seed in [4u32, 12345, 987654321, 4000000007] {
            assert_eq!(scenes(&old, &film(120, seed)), [], "{seed}");
        }
        assert!(scenes(&old, &vec![0; 12000]).is_empty() && scenes(&[], &old).is_empty());
        // Un remixage plus bas ne trompe pas la recherche.
        let soft: Vec<u8> = old.iter().map(|x| (*x as f32 * 0.8) as u8).collect();
        assert_eq!(scenes(&old, &soft).len(), 1);
    }
}
