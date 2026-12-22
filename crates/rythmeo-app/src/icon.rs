// Logo calculé : la bande franchit la barre de synchro et devient une voix.
// Partagé avec build.rs et l'exemple `icon`, qui en font les icônes de l'application et des documents.

const BACK: [f32; 3] = [28.0, 32.0, 40.0];
const BAR: [f32; 3] = [230.0, 58.0, 50.0];
const BLUE: [f32; 3] = [70.0, 130.0, 230.0];
const PURPLE: [f32; 3] = [160.0, 90.0, 200.0];

type Point = (f32, f32);

/// Côté du dessin d'origine ; toutes les mesures qui suivent sont dans cette unité.
const SIDE: f32 = 1932.0;
/// Demi-épaisseur des traits.
const HALF: f32 = 76.5;

/// Icône de l'application, en RGBA.
pub fn pixels(size: usize) -> Vec<u8> {
    // Presque sans marge dans les petites tailles, où chaque pixel compte.
    let zoom = if size <= 32 { 1.18 } else { 1.0 };
    let view = SIDE / zoom;
    let origin = (SIDE - view) / 2.0;
    // Le bord gauche de la barre tombe entre deux pixels : elle reste nette.
    let edge = (559.5 - HALF - origin) / (view / size as f32);
    let left = origin + (edge - edge.round()) * view / size as f32;
    paint(size, (left, origin), view, |p, px, wave| {
        let mut c = [BACK[0], BACK[1], BACK[2], 1.0];
        logo(&mut c, p, px, wave);
        c
    })
}

/// Icône des fichiers `.detx` : une page au coin plié, sur fond transparent.
#[allow(dead_code)] // Absente de l'application elle-même.
pub fn document(size: usize) -> Vec<u8> {
    let (left, top, right, bottom, round) = (468.0, 342.0, 1464.0, 1610.0, 75.0);
    let view = 1340.0;
    let origin = ((left + right - view) / 2.0, (top + bottom - view) / 2.0);
    paint(size, origin, view, |p, px, wave| {
        let cut = ((p.0 - 1187.0) - (p.1 - top)) / 2f32.sqrt();
        let page = rounded(p, (left, top), (right, bottom), round).max(cut);
        let fold = rounded(p, (1187.0, 0.0), (2000.0, 618.0), round);
        let mut c = [246.0, 243.0, 235.0, cover(page, px)];
        over(&mut c, [224.0, 219.0, 209.0], cover(fold, px));
        // Le logo, réduit au milieu de la page.
        let k = 0.4923;
        logo(&mut c, ((p.0 - 484.5) / k, (p.1 - 510.0) / k), px / k, wave);
        c
    })
}

fn paint(size: usize, origin: Point, view: f32, color: impl Fn(Point, f32, &[(Point, f32)]) -> [f32; 4]) -> Vec<u8> {
    let wave = wave();
    let px = view / size as f32;
    (0..size * size).flat_map(|i| {
        let p = (origin.0 + ((i % size) as f32 + 0.5) * px, origin.1 + ((i / size) as f32 + 0.5) * px);
        let [r, g, b, a] = color(p, px, &wave);
        [r.round() as u8, g.round() as u8, b.round() as u8, (a * 255.0).round() as u8]
    }).collect()
}

fn logo(c: &mut [f32; 4], p: Point, px: f32, wave: &[(Point, f32)]) {
    let t = ((p.0 - 200.0) / 1532.0).clamp(0.0, 1.0);
    let d = wave.windows(2).map(|w| stroke(p, w[0], w[1])).fold(f32::INFINITY, f32::min);
    over(c, std::array::from_fn(|i| BLUE[i] + (PURPLE[i] - BLUE[i]) * t), cover(d, px));
    over(c, BAR, cover(stroke(p, ((559.5, 269.5), HALF), ((559.5, 1662.0), HALF)), px));
}

/// Ligne de la voix : ses points, et la demi-épaisseur du trait, plus fin dans les pentes.
fn wave() -> Vec<(Point, f32)> {
    // Sommets et creux, tous à tangente horizontale ; puis la longueur des deux poignées qui y mènent.
    let tops: [(Point, f32, f32); 8] = [
        ((730.6, 965.5), 0.0, 0.0), ((841.2, 824.6), 0.385, 0.515), ((994.3, 1146.4), 0.56, 0.56), ((1148.6, 655.4), 0.56, 0.56),
        ((1305.9, 1275.8), 0.56, 0.56), ((1459.6, 787.3), 0.56, 0.56), ((1578.7, 965.5), 0.515, 0.385), ((1662.0, 965.5), 0.0, 0.0),
    ];
    let mut out = vec![((269.0, 965.5), HALF), (tops[0].0, HALF)];
    for w in tops.windows(2) {
        let ((a, ..), (b, h0, h1)) = (w[0], w[1]);
        let dx = b.0 - a.0;
        for i in 1..=24 {
            let (t, u) = (i as f32 / 24.0, 1.0 - i as f32 / 24.0);
            let (k0, k1, k2, k3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            let p = (k0 * a.0 + k1 * (a.0 + h0 * dx) + k2 * (b.0 - h1 * dx) + k3 * b.0, (k0 + k1) * a.1 + (k2 + k3) * b.1);
            let x = 3.0 * dx * (u * u * h0 + 2.0 * u * t * (1.0 - h0 - h1) + t * t * h1);
            let y = 6.0 * u * t * (b.1 - a.1);
            out.push((p, HALF - 12.6 * y.abs() / x.hypot(y).max(1e-6)));
        }
    }
    out
}

/// Distance au bord d'un trait aux bouts ronds ; négative dedans.
fn stroke(p: Point, (a, ra): (Point, f32), (b, rb): (Point, f32)) -> f32 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
    (p.0 - a.0 - t * vx).hypot(p.1 - a.1 - t * vy) - ra - t * (rb - ra)
}

/// Distance au bord d'un rectangle aux coins ronds ; négative dedans.
fn rounded(p: Point, min: Point, max: Point, r: f32) -> f32 {
    let x = (min.0 - p.0).max(p.0 - max.0) + r;
    let y = (min.1 - p.1).max(p.1 - max.1) + r;
    x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - r
}

/// Part d'un pixel de côté `px` que couvre une forme dont le bord est à la distance `d`.
fn cover(d: f32, px: f32) -> f32 {
    (0.5 - d / px).clamp(0.0, 1.0)
}

fn over(c: &mut [f32; 4], top: [f32; 3], a: f32) {
    for (c, t) in c.iter_mut().zip(top) {
        *c += (t - *c) * a;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_keeps_its_shape_at_every_size() {
        let at = |v: &[u8], n: usize, x: f32, y: f32| {
            let i = ((y * n as f32) as usize * n + (x * n as f32) as usize) * 4;
            [v[i], v[i + 1], v[i + 2], v[i + 3]]
        };
        for n in [16, 24, 32, 48, 256] {
            let v = pixels(n);
            assert_eq!(v.len(), n * n * 4);
            assert!(v.chunks(4).all(|p| p[3] == 255), "{n} : fond plein");
            assert_eq!(at(&v, n, 0.0, 0.0), [28, 32, 40, 255]);
            assert!((0..n).any(|x| at(&v, n, x as f32 / n as f32, 0.3) == [230, 58, 50, 255]), "{n} : barre rouge nette");
            let d = document(n);
            assert_eq!(at(&d, n, 0.0, 0.0)[3], 0, "{n} : hors de la page");
            assert_eq!(at(&d, n, 0.86, 0.07)[3], 0, "{n} : coin plié");
            assert_eq!(at(&d, n, 0.5, 0.85), [246, 243, 235, 255]);
        }
    }
}
