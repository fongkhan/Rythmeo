//! Horloge de lecture : position, vitesse, synchronisation sur le son.

use std::time::{Duration, Instant};

pub struct Transport {
    /// Position en images, fractionnaire pendant la lecture.
    pub pos: f64,
    /// 0 = pause.
    pub rate: f64,
    base_pos: f64,
    base_time: Instant,
    /// En attente du premier échantillon audio.
    waiting: Option<Instant>,
    start_pos: f64,
}

impl Transport {
    pub fn new() -> Self {
        Transport { pos: 0.0, rate: 0.0, base_pos: 0.0, base_time: Instant::now(), waiting: None, start_pos: 0.0 }
    }

    pub fn frame(&self) -> i64 {
        (self.pos + 1e-6).floor() as i64
    }
    pub fn playing(&self) -> bool {
        self.rate != 0.0
    }

    /// En lecture, et l'image avance (le son n'est plus attendu).
    pub fn started(&self) -> bool {
        self.rate != 0.0 && self.waiting.is_none()
    }

    pub fn seek(&mut self, pos: f64) {
        self.pos = pos.max(0.0);
        self.rebase(self.pos);
        self.start_pos = self.pos;
    }

    fn rebase(&mut self, pos: f64) {
        self.base_pos = pos;
        self.base_time = Instant::now();
    }

    pub fn play(&mut self, rate: f64, wait_audio: bool) {
        self.rate = rate;
        self.start_pos = self.pos;
        self.waiting = wait_audio.then(Instant::now);
        self.rebase(self.pos);
    }

    /// N'attend plus le son : l'image part tout de suite, sur sa propre horloge.
    pub fn go_silent(&mut self) {
        if self.waiting.take().is_some() {
            self.rebase(self.pos);
        }
    }

    pub fn pause(&mut self) {
        self.rate = 0.0;
        self.waiting = None;
        self.pos = self.frame() as f64;
    }

    /// Position qui s'entend et se voit en ce moment ; `None` hors lecture ou avant le premier son.
    pub fn media_pos(&self, fps: f64, audio: Option<f64>) -> Option<f64> {
        if !self.started() {
            return None;
        }
        Some(audio.map_or_else(|| self.base_pos + self.base_time.elapsed().as_secs_f64() * fps * self.rate, |a| self.start_pos + a * fps))
    }

    /// Avance l'horloge. `audio` : secondes de média déjà restituées.
    pub fn tick(&mut self, fps: f64, audio: Option<f64>) {
        if self.rate == 0.0 {
            return;
        }
        if let Some(t) = self.waiting {
            if audio.is_none() && t.elapsed() < Duration::from_millis(1500) {
                return;
            }
            self.waiting = None;
            // Le son peut avoir un peu d'avance sur ce premier regard.
            let late = audio.filter(|_| self.rate > 0.0).unwrap_or(0.0);
            self.rebase(self.start_pos + late * fps);
        }
        self.pos = self.base_pos + self.base_time.elapsed().as_secs_f64() * fps * self.rate;
        if let Some(a) = audio.filter(|_| self.rate > 0.0) {
            let heard = self.start_pos + a * fps;
            // Le son avance par paquets : on ne recale qu'au-delà d'une image et demie.
            if (heard - self.pos).abs() > 1.5 * self.rate.max(1.0) {
                self.pos = heard;
                self.rebase(heard);
            }
        }
        self.pos = self.pos.max(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_audio_then_follows_it() {
        let mut t = Transport::new();
        t.seek(100.0);
        t.play(1.0, true);
        std::thread::sleep(Duration::from_millis(30));
        t.tick(25.0, None);
        assert_eq!(t.frame(), 100, "immobile tant que le son n'est pas parti");
        t.tick(25.0, Some(0.01));
        assert!((t.pos - 100.0).abs() < 1.0);
        t.tick(25.0, Some(2.0));
        assert!((t.pos - 150.0).abs() < 1.0, "recalé sur le son");
        t.pause();
        assert_eq!(t.pos.fract(), 0.0);
    }

    #[test]
    fn never_goes_below_zero() {
        let mut t = Transport::new();
        t.play(-1000.0, false);
        std::thread::sleep(Duration::from_millis(5));
        t.tick(25.0, None);
        assert_eq!(t.pos, 0.0);
    }
}
