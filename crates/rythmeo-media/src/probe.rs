use crate::command;
use rythmeo_core::Rate;
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct MediaInfo {
    /// Dimensions d'affichage : rotation et pixels non carrés déjà pris en compte.
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    /// 0 si inconnu.
    pub frames: i64,
    /// Secondes, 0 si inconnue.
    pub duration: f64,
    /// Retard de la première image sur le début du fichier, en secondes.
    pub video_start: f64,
    /// Cadence variable ou incohérente.
    pub variable: bool,
    /// Format de conteneur vu par FFmpeg.
    pub container: String,
    pub has_audio: bool,
    /// Libellé de chaque piste audio.
    pub audio_tracks: Vec<String>,
    /// Timecode inscrit dans le fichier, s'il y en a un.
    pub timecode: Option<String>,
}

impl MediaInfo {
    pub fn fps(&self) -> f64 {
        self.fps_num as f64 / self.fps_den as f64
    }
    pub fn rate(&self) -> Rate {
        Rate::from_fraction(self.fps_num, self.fps_den)
    }
    /// Timecode inscrit dans le fichier, converti à la cadence du document.
    pub fn start_frame(&self, doc: Rate) -> i64 {
        let Some(n) = self.timecode.as_deref().and_then(|t| self.rate().parse(t)) else { return 0 };
        let tc = self.rate().format(n);
        let ff: u32 = tc[9..].parse().unwrap_or(0);
        doc.parse(&format!("{}:{:02}", &tc[..8], ff * doc.fps / self.rate().fps)).unwrap_or(0)
    }
}

fn json(path: &Path, extra: &[&str]) -> Result<Value, String> {
    let out = command("ffprobe")
        .args(["-v", "error", "-print_format", "json", "-show_streams", "-show_format"])
        .args(extra)
        .arg("-i")
        .arg(path)
        .output()
        .map_err(|e| format!("FFmpeg est introuvable ({e}). Réinstallez Rythmeo, ou placez ffmpeg et ffprobe à côté de l'application."))?;
    if !out.status.success() {
        return Err(format!("« {} » n'est pas un fichier vidéo ou audio lisible.", path.display()));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}

fn fraction(s: &str) -> Option<(u32, u32)> {
    let (n, d) = s.split_once('/')?;
    let (n, d) = (n.parse().ok()?, d.parse().ok()?);
    (n > 0 && d > 0).then_some((n, d))
}

/// Écarts entre images successives au début du fichier, pour repérer une cadence variable.
fn packet_times(path: &Path) -> Vec<f64> {
    // L'AVI ne donne souvent que l'ordre de décodage : il suffit pour juger de la régularité.
    let Ok(v) = json(path, &["-select_streams", "V:0", "-show_entries", "packet=pts_time,dts_time", "-read_intervals", "%+20"]) else { return Vec::new() };
    let mut t: Vec<f64> = v["packets"].as_array().into_iter().flatten().filter_map(|p| number(&p["pts_time"]).or(number(&p["dts_time"]))).collect();
    t.sort_by(f64::total_cmp);
    t
}

/// Vrai si l'espacement des images n'est pas régulier à `fps`.
fn irregular(times: &[f64], fps: f64) -> bool {
    let step = 1.0 / fps;
    let odd = times.windows(2).filter(|w| ((w[1] - w[0]) - step).abs() > step * 0.4).count();
    // Une ou deux anomalies (début de flux) ne font pas une cadence variable.
    times.len() > 4 && odd > 2.max(times.len() / 100)
}

pub fn probe_video(path: &Path) -> Result<MediaInfo, String> {
    let v = json(path, &[])?;
    let mut info = parse(&v).ok_or_else(|| format!("« {} » ne contient pas d'image.", path.display()))?;
    let fps = info.fps();
    info.variable |= irregular(&packet_times(path), fps);
    Ok(info)
}

pub fn has_audio(path: &Path) -> bool {
    json(path, &[]).is_ok_and(|v| !audio_labels(&v).is_empty())
}

fn streams(v: &Value) -> impl Iterator<Item = &Value> {
    v["streams"].as_array().into_iter().flatten()
}

fn number(v: &Value) -> Option<f64> {
    v.as_str()?.parse().ok()
}

fn audio_labels(v: &Value) -> Vec<String> {
    streams(v).filter(|s| s["codec_type"] == "audio").enumerate().map(|(i, s)| {
        let mut l = format!("Piste {}", i + 1);
        for k in ["language", "title"] {
            if let Some(t) = s["tags"][k].as_str().filter(|t| *t != "und" && !t.trim().is_empty()) {
                l.push_str(&format!(" · {t}"));
            }
        }
        if let Some(c) = s["channels"].as_u64() {
            l.push_str(&match c {
                1 => " · mono".to_string(),
                2 => " · stéréo".to_string(),
                n => format!(" · {n} canaux"),
            });
        }
        l
    }).collect()
}

/// Cadence usuelle la plus proche, pour les flux qui en annoncent une fantaisiste.
fn usual_rate(fps: f64) -> (u32, u32) {
    [(24000, 1001), (24, 1), (25, 1), (30000, 1001), (30, 1), (50, 1), (60000, 1001), (60, 1)].into_iter()
        .min_by(|a, b| {
            let d = |r: &(u32, u32)| (r.0 as f64 / r.1 as f64 - fps).abs();
            d(a).total_cmp(&d(b))
        }).unwrap()
}

fn parse(v: &Value) -> Option<MediaInfo> {
    let s = streams(v).find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1)?;
    let value = |r: (u32, u32)| r.0 as f64 / r.1 as f64;
    let avg = s["avg_frame_rate"].as_str().and_then(fraction);
    let base = s["r_frame_rate"].as_str().and_then(fraction);
    let sane = |r: &(u32, u32)| (1.0..=120.0).contains(&value(*r));
    let (mut num, mut den) = avg.filter(sane).or(base.filter(sane)).unwrap_or((25, 1));
    let mut variable = false;
    if let (Some(a), Some(b)) = (avg, base) {
        // Entrelacé : la cadence de base peut valoir le double de la moyenne.
        let ratio = value(b) / value(a);
        if (ratio - 1.0).abs() > 0.01 && (ratio - 2.0).abs() > 0.01 {
            variable = true;
            (num, den) = if sane(&b) && value(b) <= 60.0 { b } else { usual_rate(value(a)) };
        }
    }
    let duration = number(&s["duration"]).or_else(|| number(&v["format"]["duration"])).unwrap_or(0.0);
    let frames = s["nb_frames"].as_str().and_then(|n| n.parse::<i64>().ok()).filter(|n| *n > 0)
        .unwrap_or((duration * num as f64 / den as f64).round() as i64);
    let tc = streams(v).map(|s| &s["tags"]).chain([&v["format"]["tags"]]).find_map(|t| t["timecode"].as_str().or(t["TIMECODE"].as_str())).map(str::to_string);

    let (mut w, mut h) = (s["width"].as_u64()? as f64, s["height"].as_u64()? as f64);
    if let Some((n, d)) = s["sample_aspect_ratio"].as_str().and_then(|r| fraction(&r.replace(':', "/"))) {
        w *= n as f64 / d as f64;
    }
    let rotation = s["side_data_list"].as_array().into_iter().flatten().find_map(|d| d["rotation"].as_f64()).unwrap_or(0.0);
    if (rotation.rem_euclid(180.0) - 90.0).abs() < 1.0 {
        std::mem::swap(&mut w, &mut h);
    }
    if w < 1.0 || h < 1.0 {
        return None;
    }
    let audio_tracks = audio_labels(v);
    Some(MediaInfo {
        width: w.round() as u32,
        height: h.round() as u32,
        fps_num: num,
        fps_den: den,
        frames,
        duration,
        video_start: (number(&s["start_time"]).unwrap_or(0.0) - number(&v["format"]["start_time"]).unwrap_or(0.0)).max(0.0),
        variable,
        container: v["format"]["format_name"].as_str().unwrap_or("").to_string(),
        has_audio: !audio_tracks.is_empty(),
        audio_tracks,
        timecode: tc,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(s: &str) -> MediaInfo {
        parse(&serde_json::from_str(s).unwrap()).unwrap()
    }

    #[test]
    fn parses_ffprobe_output() {
        let i = from(r#"{"streams":[{"codec_type":"audio","channels":2,"tags":{"language":"jpn"}},
            {"codec_type":"video","width":720,"height":576,"avg_frame_rate":"0/0","r_frame_rate":"30000/1001","duration":"10.0","tags":{"timecode":"01:00:00;00"}}],
            "format":{}}"#);
        assert_eq!((i.width, i.frames, i.has_audio, i.variable), (720, 300, true, false));
        assert_eq!(i.audio_tracks, ["Piste 1 · jpn · stéréo"]);
        assert_eq!(i.rate(), Rate::new(30, true));
        assert_eq!(i.start_frame(Rate::default()), 90000);
        assert_eq!(i.start_frame(Rate::new(30, true)), 107892);
    }

    #[test]
    fn display_geometry() {
        let i = from(r#"{"streams":[{"codec_type":"video","width":720,"height":576,"sample_aspect_ratio":"64:45","avg_frame_rate":"25/1","r_frame_rate":"25/1"}]}"#);
        assert_eq!((i.width, i.height), (1024, 576));
        let i = from(r#"{"streams":[{"codec_type":"video","width":1920,"height":1080,"avg_frame_rate":"30/1","r_frame_rate":"30/1","side_data_list":[{"rotation":-90}]}]}"#);
        assert_eq!((i.width, i.height), (1080, 1920));
    }

    #[test]
    fn variable_rates() {
        let i = from(r#"{"streams":[{"codec_type":"video","width":8,"height":8,"avg_frame_rate":"2987/100","r_frame_rate":"90000/1"}]}"#);
        assert!(i.variable);
        assert_eq!((i.fps_num, i.fps_den), (30000, 1001));
        let i = from(r#"{"streams":[{"codec_type":"video","width":8,"height":8,"avg_frame_rate":"25/1","r_frame_rate":"50/1"}]}"#);
        assert!(!i.variable, "entrelacé");
        let regular: Vec<f64> = (0..200).map(|n| n as f64 * 0.04 + 0.0004 * (n % 2) as f64).collect();
        assert!(!irregular(&regular, 25.0));
        let holes: Vec<f64> = (0..200).filter(|n| n % 3 != 1).map(|n| n as f64 * 0.04).collect();
        assert!(irregular(&holes, 25.0));
    }

    #[test]
    fn cover_art_is_not_video() {
        let v = serde_json::from_str(r#"{"streams":[{"codec_type":"video","width":9,"height":9,"disposition":{"attached_pic":1}},{"codec_type":"audio"}]}"#).unwrap();
        assert!(parse(&v).is_none());
    }
}
