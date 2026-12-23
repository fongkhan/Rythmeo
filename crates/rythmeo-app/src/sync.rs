//! Suivre le timecode d'une station audio.

use crate::app::App;
use rythmeo_media::audio::AudioOut;
use rythmeo_media::ltc::Tc;
use rythmeo_media::sync::Follower;
use std::time::{Duration, Instant};

/// Sans timecode depuis ce temps, la station est arrêtée.
const SILENCE: Duration = Duration::from_millis(300);

pub struct Chase {
    pub link: Follower,
    /// Lecture lancée par la station, et dernière correction.
    rolling: bool,
    fixed: Instant,
    /// Temps laissé avant la prochaine : court au départ, long ensuite pour ne pas hacher le son.
    wait: Duration,
    /// Avance donnée au départ, en secondes : le temps que met notre son à partir.
    lead: f64,
    /// Dernier emplacement pris à l'arrêt.
    parked: Option<Tc>,
    /// Dernier son entendu sur l'entrée.
    noise: Option<Instant>,
}

impl Chase {
    pub fn new(link: Follower) -> Self {
        Chase { link, rolling: false, fixed: Instant::now(), wait: Duration::ZERO, lead: 0.0, parked: None, noise: None }
    }

    /// Vrai si un son arrive, faux si l'entrée est muette ; rien par MIDI.
    pub fn sound(&self) -> Option<bool> {
        self.link.by_sound().then(|| self.noise.is_some_and(|t| t.elapsed() < Duration::from_secs(1)))
    }
}

impl App {
    /// Image du document que nomme un timecode, même à une autre cadence.
    pub fn frame_of_tc(&self, tc: Tc) -> Option<f64> {
        let second = self.doc.rate.parse(&format!("{:02}:{:02}:{:02}:00", tc.h, tc.m, tc.s))?;
        Some(second as f64 + tc.f as f64 * self.doc.rate.fps as f64 / tc.fps.max(1) as f64)
    }

    /// Lit depuis `want`, la position de la station en ce moment.
    fn catch_up(&mut self, want: f64, lead: f64) {
        let now = Instant::now();
        self.stop();
        self.transport.seek(want + lead * self.fps());
        self.play(1.0);
        // Sans son à attendre, on part tout de suite : le temps passé à lancer la lecture est rattrapé.
        if self.transport.started() {
            self.transport.seek(want + now.elapsed().as_secs_f64() * self.fps());
        }
    }

    pub fn chase_tick(&mut self) {
        let Some(mut c) = self.chase.take() else { return };
        if c.link.failed() {
            return self.say("L'entrée du timecode a été débranchée : Rythmeo ne suit plus la station.");
        }
        if c.link.peak().is_some_and(|p| p > 0.003) {
            c.noise = Some(Instant::now());
        }
        // Une prise garde la main : elle a son propre départ et sa propre fin.
        if let Some((h, at)) = c.link.heard().filter(|_| !self.rec.busy()).and_then(|h| Some((h, self.frame_of_tc(h.tc)?))) {
            let age = h.at.elapsed();
            if h.running && age < SILENCE {
                let want = at + age.as_secs_f64() * self.fps();
                let off = (want - self.transport.pos) / self.fps();
                if !c.rolling || !self.transport.playing() {
                    self.leave_edit();
                    self.catch_up(want, c.lead);
                    (c.rolling, c.fixed, c.wait) = (true, Instant::now(), Duration::from_millis(500));
                } else if off.abs() > 0.09 && c.fixed.elapsed() > c.wait && self.transport.started() {
                    // Le retard constaté vient du départ de notre son : on part d'autant plus tôt. Sans son, rien à devancer.
                    if self.audio.as_ref().and_then(AudioOut::elapsed).is_none() {
                        c.lead = 0.0;
                    } else if off.abs() < 0.6 {
                        c.lead = (c.lead + off).clamp(0.0, 0.6);
                    }
                    self.catch_up(want, c.lead);
                    (c.fixed, c.wait) = (Instant::now(), Duration::from_millis(1500));
                }
                c.parked = None;
            } else if age >= SILENCE || !h.running {
                if std::mem::take(&mut c.rolling) {
                    self.stop();
                }
                // À l'arrêt, on se place où est la station, une seule fois : vous pouvez ensuite bouger.
                if c.parked != Some(h.tc) && !self.transport.playing() {
                    self.goto(at.round() as i64);
                    c.parked = Some(h.tc);
                }
            }
        }
        self.chase = Some(c);
    }

    pub fn follow(&mut self) {
        let s = &self.settings;
        let link = if s.sync_midi { s.sync_port.as_deref().ok_or("Choisissez un port MIDI.".to_string()).and_then(Follower::mtc) } else { Follower::ltc(s.sync_input.as_deref(), s.sync_channel) };
        match link {
            Ok(l) => {
                self.say(format!("Rythmeo suit le timecode de « {} ».", l.name));
                self.chase = Some(Chase::new(l));
            }
            Err(e) => self.say(e),
        }
    }
}
