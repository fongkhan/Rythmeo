//! Conversion image ⇄ timecode, avec ou sans drop-frame.

use std::fmt;

/// Cadence nominale du document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rate {
    pub fps: u32,
    pub drop: bool,
}

impl Default for Rate {
    fn default() -> Self {
        Rate { fps: 25, drop: false }
    }
}

impl Rate {
    pub fn new(fps: u32, drop: bool) -> Self {
        // Le drop-frame n'existe qu'à 29,97 et 59,94 i/s.
        let fps = fps.clamp(1, 240);
        Rate { fps, drop: drop && (fps == 30 || fps == 60) }
    }

    /// Déduit la cadence nominale de la fraction réelle (ex. 30000/1001 → 30 DF).
    pub fn from_fraction(num: u32, den: u32) -> Self {
        let real = num as f64 / den.max(1) as f64;
        let nominal = real.round().max(1.0) as u32;
        let ntsc = (real - nominal as f64).abs() > 0.005;
        Rate::new(nominal, ntsc)
    }

    /// Nombre d'images retirées à chaque minute (hors multiples de dix).
    fn dropped(&self) -> i64 {
        if self.drop { (self.fps / 15) as i64 } else { 0 }
    }

    pub fn frames_per_day(&self) -> i64 {
        let f = self.fps as i64;
        24 * 3600 * f - self.dropped() * 9 * 6 * 24
    }

    pub fn format(&self, frame: i64) -> String {
        let f = self.fps as i64;
        let mut n = frame.rem_euclid(self.frames_per_day());
        let d = self.dropped();
        if d > 0 {
            let ten = f * 600 - d * 9;
            let tens = n / ten;
            let rem = n % ten;
            let mut extra = tens * 9 * d;
            if rem >= f * 60 {
                extra += d * (1 + (rem - f * 60) / (f * 60 - d));
            }
            n += extra;
        }
        let (s, ff) = (n / f, n % f);
        format!("{:02}:{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60, ff)
    }

    /// Lit `HH:MM:SS:FF` (séparateurs `:`, `;` ou `.`). `None` si invalide.
    pub fn parse(&self, s: &str) -> Option<i64> {
        let p = split(s)?;
        if p[1] > 59 || p[2] > 59 || p[0] > 23 {
            return None;
        }
        let f = self.fps as i64;
        let mut ff = p[3];
        if ff >= f {
            return None;
        }
        let d = self.dropped();
        if d > 0 && p[2] == 0 && p[1] % 10 != 0 && ff < d {
            // Image inexistante en drop-frame : on prend la première qui existe.
            ff = d;
        }
        let minutes = p[0] * 60 + p[1];
        Some((minutes * 60 + p[2]) * f + ff - d * (minutes - minutes / 10))
    }

    /// Durée lisible `MM:SS` (ou `H:MM:SS`).
    pub fn duration(&self, frames: i64) -> String {
        let s = frames.max(0) / self.fps as i64;
        if s >= 3600 {
            format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
        } else {
            format!("{:02}:{:02}", s / 60, s % 60)
        }
    }

    /// Images → secondes réelles (tient compte du 1000/1001 en drop-frame).
    pub fn seconds(&self, frames: i64) -> f64 {
        frames as f64 / self.real_fps()
    }

    pub fn real_fps(&self) -> f64 {
        if self.drop { self.fps as f64 * 1000.0 / 1001.0 } else { self.fps as f64 }
    }
}

impl Rate {
    /// Image vidéo affichée à `pos` images du document après le début de la vidéo.
    /// Le lien est le temps réel : un document à 25 i/s peut accompagner une vidéo à 23,976 i/s.
    pub fn video_index(&self, pos: f64, video_fps: f64) -> i64 {
        (pos / self.real_fps() * video_fps + 1e-6).floor() as i64
    }

    /// Première image du document où l'image vidéo `index` est affichée.
    pub fn from_video_index(&self, index: i64, video_fps: f64) -> i64 {
        (index as f64 / video_fps * self.real_fps() - 1e-6).ceil() as i64
    }
}

impl fmt::Display for Rate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} i/s{}", self.fps, if self.drop { " DF" } else { "" })
    }
}

fn split(s: &str) -> Option<[i64; 4]> {
    let mut out = [0i64; 4];
    let mut n = 0;
    for part in s.trim().split([':', ';', '.']) {
        if n == 4 || part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        out[n] = part.parse().ok()?;
        n += 1;
    }
    (n == 4).then_some(out)
}

/// Numéro d'image (`FF`) d'un timecode brut, sans connaître la cadence.
pub fn raw_frame_field(s: &str) -> Option<i64> {
    split(s).map(|p| p[3])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_every_rate() {
        for r in [Rate::new(24, false), Rate::new(25, false), Rate::new(30, false), Rate::new(30, true), Rate::new(60, true)] {
            for n in (0..r.frames_per_day()).step_by(617) {
                assert_eq!(r.parse(&r.format(n)), Some(n), "{r} image {n}");
            }
        }
    }

    #[test]
    fn drop_frame_boundaries() {
        let r = Rate::new(30, true);
        assert_eq!(r.format(1799), "00:00:59:29");
        assert_eq!(r.format(1800), "00:01:00:02");
        assert_eq!(r.format(17982), "00:10:00:00");
        assert_eq!(r.frames_per_day(), 2589408);
        assert_eq!(r.parse("00:01:00:00"), Some(1800));
    }

    #[test]
    fn rejects_garbage() {
        let r = Rate::default();
        for s in ["", "1:2:3", "00:00:00:25", "00:61:00:00", "aa:bb:cc:dd", "88:88:88:88", "é:é:é:é", "00:00:00:00:00"] {
            assert_eq!(r.parse(s), None, "{s}");
        }
    }

    #[test]
    fn video_at_another_rate() {
        let r = Rate::default();
        let fps = 2997.0 / 125.0;
        for n in 0..34079 {
            let f = r.from_video_index(n, fps);
            assert_eq!(r.video_index(f as f64, fps), n);
            assert!(n == 0 || r.video_index((f - 1) as f64, fps) < n, "première image où {n} est visible");
            assert_eq!(r.from_video_index(n, 25.0), n);
            assert_eq!(r.video_index(n as f64, 25.0), n);
        }
        // Une heure reste une heure, quelle que soit la cadence.
        assert_eq!(r.video_index(90000.0, fps), 86313);
    }

    #[test]
    fn rate_from_fraction() {
        assert_eq!(Rate::from_fraction(30000, 1001), Rate::new(30, true));
        assert_eq!(Rate::from_fraction(24000, 1001), Rate::new(24, false));
        assert_eq!(Rate::from_fraction(25, 1), Rate::default());
    }
}
