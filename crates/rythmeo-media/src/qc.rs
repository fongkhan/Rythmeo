//! Contrôle du son d'une prise.

use crate::command;
use crate::takes::encode;
use std::io::Write;
use std::process::Stdio;

/// Défauts possibles : code enregistré, puis libellé.
pub const ISSUES: [(&str, &str); 4] = [("clipping", "saturé"), ("too_quiet", "trop faible"), ("mostly_silent", "presque vide"), ("noisy", "bruit de fond")];

pub fn label(code: &str) -> &str {
    ISSUES.iter().find(|i| i.0 == code).map_or(code, |i| i.1)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Quality {
    pub issues: Vec<&'static str>,
    pub lufs: Option<f64>,
    pub peak: Option<f64>,
}

/// Analyse du son mono. `None` si FFmpeg n'a rien pu mesurer.
pub fn analyse(sound: &[f32], rate: u32) -> Option<Quality> {
    if sound.is_empty() {
        return None;
    }
    let mut child = command("ffmpeg")
        .args(["-hide_banner", "-nostats", "-f", "s24le", "-ar", &rate.to_string(), "-ac", "1", "-i", "pipe:0"])
        .args(["-af", "silencedetect=n=-35dB:d=0.3,astats=measure_perchannel=none,ebur128=peak=true", "-f", "null", "-"])
        .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().ok()?;
    let mut input = child.stdin.take()?;
    let pcm = encode(sound);
    std::thread::spawn(move || {
        let _ = input.write_all(&pcm);
    });
    let out = child.wait_with_output().ok()?;
    judge(&String::from_utf8_lossy(&out.stderr), sound.len() as f64 / rate.max(1) as f64)
}

/// Dernière valeur qui suit `key` dans les lignes contenant `tag`.
fn value(log: &str, tag: &str, key: &str) -> Option<f64> {
    log.lines().rev().filter(|l| l.contains(tag)).find_map(|l| {
        match l.split_once(key)?.1.split_whitespace().next()? {
            "-inf" => Some(f64::NEG_INFINITY),
            v => v.parse().ok(),
        }
    })
}

fn judge(log: &str, duration: f64) -> Option<Quality> {
    let summary = &log[log.rfind("Summary:")?..];
    let lufs = value(summary, "LUFS", "I:");
    let true_peak = value(summary, "dBFS", "Peak:");
    let (peak, flat, noise) = (value(log, "astats", "Peak level dB:"), value(log, "astats", "Flat factor:"), value(log, "astats", "Noise floor dB:"));
    let silence: f64 = log.lines().filter(|l| l.contains("silencedetect")).filter_map(|l| l.split_once("silence_duration:")?.1.trim().parse::<f64>().ok()).sum();
    let mut issues = Vec::new();
    if true_peak.is_some_and(|p| p > -1.0) || peak.is_some_and(|p| p >= -0.5) && flat.is_some_and(|f| f > 2.0) {
        issues.push("clipping");
    }
    if lufs.is_some_and(|l| l <= -70.0) || duration > 0.0 && silence / duration > 0.8 {
        issues.push("mostly_silent");
    } else if lufs.is_some_and(|l| l < -30.0) {
        issues.push("too_quiet");
    }
    if noise.is_some_and(|n| n.is_finite() && n > -45.0) {
        issues.push("noisy");
    }
    let finite = |v: Option<f64>| v.filter(|v| v.is_finite());
    Some(Quality { issues, lufs: finite(lufs), peak: finite(true_peak.or(peak)) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flaws_are_heard() {
        if !crate::available() {
            return;
        }
        let tone = |g: f32, noise: f32| -> Vec<f32> {
            let mut seed = 1u32;
            (0..48000 * 3).map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let word = if (i / 12000) % 2 == 0 { 1.0 } else { 0.0 };
                (g * word * (i as f32 / 48000.0 * 300.0 * std::f32::consts::TAU).sin() + noise * ((seed >> 16) as f32 / 32768.0 - 1.0)).clamp(-1.0, 1.0)
            }).collect()
        };
        let q = |s: &[f32]| analyse(s, 48000).unwrap();
        let good = q(&tone(0.3, 0.0002));
        assert!(good.issues.is_empty(), "{good:?}");
        assert!((-30.0..-10.0).contains(&good.lufs.unwrap()) && (good.peak.unwrap() + 10.5).abs() < 1.0);
        assert_eq!(q(&tone(3.0, 0.0002)).issues, ["clipping"]);
        assert_eq!(q(&tone(0.02, 0.0002)).issues, ["too_quiet"]);
        assert_eq!(q(&tone(0.0, 0.0002)).issues, ["mostly_silent"]);
        assert_eq!(q(&tone(0.3, 0.05)).issues, ["noisy"]);
    }
}
