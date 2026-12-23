//! Timecode d'une station audio : LTC (un son) et MTC (MIDI).

/// Timecode reçu. `fps` : cadence nominale annoncée ou mesurée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tc {
    pub h: u8,
    pub m: u8,
    pub s: u8,
    pub f: u8,
    pub fps: u8,
    pub drop: bool,
}

/// Fin de chaque mot LTC, dans l'ordre d'arrivée des bits.
const SYNC: u16 = 0b0011_1111_1111_1101;

/// Décodeur LTC : reçoit des échantillons, rend des timecodes.
pub struct Ltc {
    rate: f64,
    high: bool,
    /// Niveau récent : l'hystérésis le suit, pour un signal faible comme pour un signal fort.
    level: f32,
    /// Échantillons depuis la dernière bascule, et durée estimée d'un bit entier.
    since: f64,
    bit: f64,
    half: bool,
    bits: u128,
    count: u32,
    /// Position de la fin du mot précédent, pour mesurer la cadence.
    at: u64,
    last: Option<u64>,
}

impl Ltc {
    pub fn new(rate: u32) -> Self {
        let rate = rate as f64;
        // 80 bits par image : on part de 25 images, la durée s'ajuste ensuite.
        Ltc { rate, high: false, level: 0.0, since: 0.0, bit: rate / 2000.0, half: false, bits: 0, count: 0, at: 0, last: None }
    }

    /// Timecodes complets dans `samples`, chacun avec le nombre d'échantillons écoulés depuis sa fin.
    pub fn push(&mut self, samples: &[f32]) -> Vec<(Tc, usize)> {
        let mut out = Vec::new();
        for (i, &x) in samples.iter().enumerate() {
            self.at += 1;
            self.since += 1.0;
            self.level = (self.level * 0.9995).max(x.abs());
            let edge = self.level * 0.25;
            if self.level < 0.005 || !(if self.high { x < -edge } else { x > edge }) {
                continue;
            }
            self.high = !self.high;
            let d = std::mem::take(&mut self.since);
            // Une bascule par bit, plus une au milieu pour un « 1 ».
            if d > self.bit * 1.6 || d < self.bit * 0.25 {
                (self.half, self.count) = (false, 0);
                // Autre cadence, ou reprise après un silence : on se recale sur ce qu'on entend.
                if d < self.rate / 1000.0 && d > self.rate / 6000.0 {
                    self.bit += (d - self.bit) * 0.2;
                }
                continue;
            }
            let second = self.half;
            if d > self.bit * 0.75 {
                self.bit += (d - self.bit) * 0.05;
                self.half = false;
                self.bit_in(false, samples.len() - 1 - i, &mut out);
            } else if second {
                self.half = false;
                self.bit_in(true, samples.len() - 1 - i, &mut out);
            } else {
                self.half = true;
                self.bit += (2.0 * d - self.bit) * 0.05;
            }
        }
        out
    }

    fn bit_in(&mut self, one: bool, ago: usize, out: &mut Vec<(Tc, usize)>) {
        self.bits = self.bits << 1 | one as u128;
        self.count += 1;
        if self.count < 80 || self.bits as u16 != SYNC {
            return;
        }
        // Chaque champ arrive par le bit de poids faible.
        let field = |from: u32, len: u32| (0..len).fold(0u8, |v, k| v | (((self.bits >> (79 - from - k)) & 1) as u8) << k);
        let two = |units: u32, tens: u32, len: u32| field(tens, len) * 10 + field(units, 4);
        let end = self.at;
        let fps = self.last.replace(end).map(|p| self.rate / (end - p) as f64).unwrap_or(self.rate / (self.bit * 80.0));
        let fps = [24u8, 25, 30].into_iter().min_by(|a, b| (*a as f64 - fps).abs().total_cmp(&(*b as f64 - fps).abs())).unwrap();
        let tc = Tc { f: two(0, 8, 2), s: two(16, 24, 3), m: two(32, 40, 3), h: two(48, 56, 2), fps, drop: field(10, 1) == 1 };
        self.count = 0;
        if tc.h < 24 && tc.m < 60 && tc.s < 60 && tc.f < 30 {
            out.push((tc, ago));
        }
    }
}

/// Assembleur MTC : messages MIDI en entrée, timecode en sortie.
#[derive(Default)]
pub struct Mtc {
    parts: [u8; 8],
    next: u8,
}

impl Mtc {
    /// Rend (timecode, images déjà écoulées depuis lui).
    pub fn push(&mut self, m: &[u8]) -> Option<(Tc, f64)> {
        let tc = |h: u8, m: u8, s: u8, f: u8| {
            let (fps, drop) = [(24, false), (25, false), (30, true), (30, false)][(h >> 5 & 3) as usize];
            Tc { h: h & 0x1f, m, s, f, fps, drop }
        };
        match *m {
            // Message complet, envoyé quand la station se déplace à l'arrêt.
            [0xf0, 0x7f, _, 0x01, 0x01, h, min, s, f, ..] => {
                self.next = 0;
                Some((tc(h, min, s, f), 0.0))
            }
            [0xf1, d] => {
                let (n, v) = (d >> 4 & 7, d & 0xf);
                if n != self.next {
                    // Morceau perdu, ou lecture arrière : on attend le prochain début.
                    self.next = 0;
                    if n != 0 {
                        return None;
                    }
                }
                self.parts[n as usize] = v;
                self.next = (n + 1) % 8;
                let p = &self.parts;
                // Huit quarts d'image : le timecode est celui du premier.
                (n == 7).then(|| (tc(p[7] << 4 | p[6], p[5] << 4 | p[4], p[3] << 4 | p[2], p[1] << 4 | p[0]), 1.75))
            }
            _ => None,
        }
    }
}

/// Signal LTC d'un timecode, pour les essais.
#[doc(hidden)]
pub fn encode(tc: Tc, rate: f64, fps: f64, phase: &mut (f64, f32)) -> Vec<f32> {
    let mut bits = [false; 80];
    let mut put = |from: usize, len: usize, v: u8| (0..len).for_each(|k| bits[from + k] = v >> k & 1 == 1);
    for (u, t, n, v) in [(0, 8, 2, tc.f), (16, 24, 3, tc.s), (32, 40, 3, tc.m), (48, 56, 2, tc.h)] {
        put(u, 4, v % 10);
        put(t, n, v / 10);
    }
    put(10, 1, tc.drop as u8);
    (0..16).for_each(|k| bits[64 + k] = SYNC >> (15 - k) & 1 == 1);
    let half = rate / fps / 160.0;
    let mut out = Vec::new();
    for b in bits {
        for k in 0..2 {
            if k == 0 || b {
                phase.1 = -phase.1;
            }
            phase.0 += half;
            while phase.0 >= 1.0 {
                out.push(phase.1);
                phase.0 -= 1.0;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ltc_is_read_at_every_rate_even_weak_and_noisy() {
        for (rate, fps, real, drop) in [(48000u32, 25u8, 25.0, false), (44100, 24, 24.0, false), (48000, 24, 24000.0 / 1001.0, false), (48000, 30, 30000.0 / 1001.0, true), (96000, 30, 30.0, false)] {
            for gain in [0.9f32, 0.03] {
                let (mut d, mut phase) = (Ltc::new(rate), (0.0, 1.0));
                let mut seen = Vec::new();
                let mut noise = 1u32;
                for f in 0..20u8 {
                    let mut s = encode(Tc { h: 1, m: 59, s: 48, f, fps, drop }, rate as f64, real, &mut phase);
                    for x in &mut s {
                        noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                        *x = *x * gain + (noise >> 16) as f32 / 65536.0 * gain * 0.1;
                    }
                    seen.extend(d.push(&s).into_iter().map(|t| t.0));
                }
                // Les premières images servent à se caler.
                assert!(seen.len() >= 15, "{rate} {real} {gain} : {} images lues", seen.len());
                let last = seen.last().unwrap();
                assert_eq!((last.h, last.m, last.s, last.fps, last.drop), (1, 59, 48, fps, drop));
                assert!(seen.windows(2).all(|w| w[1].f == w[0].f + 1), "{seen:?}");
            }
        }
        let mut d = Ltc::new(48000);
        let voice: Vec<f32> = (0..96000).map(|i| (i as f32 * 0.02).sin() * (i as f32 * 0.0007).sin()).collect();
        assert!(d.push(&voice).is_empty(), "une voix n'est pas un timecode");
    }

    #[test]
    fn mtc_is_put_together() {
        let mut m = Mtc::default();
        let want = Tc { h: 10, m: 21, s: 32, f: 13, fps: 25, drop: false };
        let quarters = [13u8, 0, 0, 2, 5, 1, 10, 0b0010];
        let send = |m: &mut Mtc| quarters.iter().enumerate().filter_map(|(i, v)| m.push(&[0xf1, (i as u8) << 4 | v])).last();
        assert_eq!(send(&mut m), Some((want, 1.75)));
        assert_eq!(m.push(&[0xf1, 0x35]), None, "un morceau isolé ne fait rien");
        assert_eq!(send(&mut m), Some((want, 1.75)));
        assert_eq!(m.push(&[0xf0, 0x7f, 0x7f, 1, 1, 0x20 | 10, 21, 32, 13, 0xf7]), Some((want, 0.0)));
    }
}
