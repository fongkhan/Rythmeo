//! Écoute le timecode d'une station audio, par une entrée son (LTC) ou MIDI (MTC).

use crate::ltc::{Ltc, Mtc, Tc};
use crate::mic::Mic;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Dernier timecode entendu.
#[derive(Debug, Clone, Copy)]
pub struct Heard {
    pub tc: Tc,
    /// Instant où cette image a commencé.
    pub at: Instant,
    /// Vrai si le timecode avance : la station lit.
    pub running: bool,
}

type Seen = Arc<Mutex<Option<Heard>>>;

pub struct Follower {
    seen: Seen,
    pub name: String,
    _mic: Option<Mic>,
    _midi: Option<midir::MidiInputConnection<Mtc>>,
}

/// Ports MIDI branchés.
pub fn midi_ports() -> Vec<String> {
    let Ok(m) = midir::MidiInput::new("Rythmeo") else { return Vec::new() };
    m.ports().iter().filter_map(|p| m.port_name(p).ok()).collect()
}

fn hear(seen: &Seen, tc: Tc, at: Instant, still: bool) {
    let mut s = seen.lock().unwrap();
    // Une image répétée, ou un message isolé, n'est pas une lecture.
    let running = !still && s.is_some_and(|b| b.tc != tc && at.saturating_duration_since(b.at) < Duration::from_millis(300));
    *s = Some(Heard { tc, at, running });
}

impl Follower {
    pub fn ltc(input: Option<&str>, channel: usize) -> Result<Self, String> {
        let mic = Mic::open(input, channel)?;
        let (seen, rate) = (Seen::default(), mic.rate);
        let (s2, mut ltc) = (seen.clone(), Ltc::new(rate));
        mic.tap(move |at, data| {
            for (tc, ago) in ltc.push(data) {
                // Le mot LTC finit avec l'image qu'il nomme.
                let end = at + Duration::from_secs_f64((data.len() - ago) as f64 / rate as f64);
                hear(&s2, tc, end - Duration::from_secs_f64(1.0 / tc.fps as f64), false);
            }
        });
        Ok(Follower { seen, name: mic.name.clone(), _mic: Some(mic), _midi: None })
    }

    pub fn mtc(port: &str) -> Result<Self, String> {
        let mut m = midir::MidiInput::new("Rythmeo").map_err(|e| format!("Le MIDI n'est pas disponible : {e}"))?;
        // Les quarts d'image sont ignorés par défaut.
        m.ignore(midir::Ignore::ActiveSense);
        let p = m.ports().into_iter().find(|p| m.port_name(p).is_ok_and(|n| n == port)).ok_or("Ce port MIDI n'est plus branché.")?;
        let seen = Seen::default();
        let s2 = seen.clone();
        let link = m.connect(&p, "timecode", move |_, msg, mtc: &mut Mtc| {
            if let Some((tc, gone)) = mtc.push(msg) {
                hear(&s2, tc, Instant::now() - Duration::from_secs_f64(gone / tc.fps as f64), gone == 0.0);
            }
        }, Mtc::default()).map_err(|e| format!("Ce port MIDI refuse de s'ouvrir : {e}. Une autre application l'utilise peut-être."))?;
        Ok(Follower { seen, name: port.into(), _mic: None, _midi: Some(link) })
    }

    /// Sans matériel, alimenté par `feed` : pour les essais.
    #[doc(hidden)]
    pub fn fake() -> Self {
        Follower { seen: Seen::default(), name: "Essai".into(), _mic: None, _midi: None }
    }

    #[doc(hidden)]
    pub fn feed(&self, tc: Tc, at: Instant) {
        hear(&self.seen, tc, at, false);
    }

    pub fn heard(&self) -> Option<Heard> {
        *self.seen.lock().unwrap()
    }

    /// Niveau du son reçu depuis la dernière demande ; rien par MIDI.
    pub fn peak(&self) -> Option<f32> {
        self._mic.as_ref().map(Mic::peak)
    }

    pub fn by_sound(&self) -> bool {
        self._mic.is_some()
    }

    /// Entrée débranchée.
    pub fn failed(&self) -> bool {
        self._mic.as_ref().is_some_and(Mic::failed)
    }
}
