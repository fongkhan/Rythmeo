//! Vidéo et son via FFmpeg (processus externes), sortie audio via cpal.

pub mod conform;
pub mod ltc;
pub mod sync;
pub mod audio;
pub mod bwf;
pub mod dub;
pub mod extract;
pub mod mic;
pub mod movie;
pub mod probe;
pub mod qc;
pub mod shots;
pub mod source;
pub mod subs;
pub mod takes;
pub mod video;
pub mod voices;
pub mod wave;

use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Option qui garde chaque image telle quelle : elle a changé de nom avec FFmpeg 5.1, et Ubuntu 22.04 a encore le 4.4.
pub fn fps_mode() -> &'static str {
    static NAME: std::sync::OnceLock<&str> = std::sync::OnceLock::new();
    // Ailleurs que sous Linux, FFmpeg est livré avec l'application.
    NAME.get_or_init(|| match cfg!(target_os = "linux").then(|| command("ffmpeg").arg("-version").output()) {
        Some(Ok(o)) if old(&String::from_utf8_lossy(&o.stdout)) => "-vsync",
        _ => "-fps_mode",
    })
}

fn old(version: &str) -> bool {
    version.strip_prefix("ffmpeg version ").is_some_and(|v| v.starts_with("4.") || v.starts_with("5.0"))
}

/// Exécutable FFmpeg : dossier `RYTHMEO_FFMPEG`, avec l'application, sinon le PATH.
pub fn tool(name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let mut dirs: Vec<PathBuf> = Vec::new();
    dirs.extend(std::env::var_os("RYTHMEO_FFMPEG").map(PathBuf::from));
    if let Some(d) = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)) {
        dirs.push(d.join("ffmpeg"));
        if cfg!(target_os = "macos") {
            // Contents/MacOS/rythmeo et Contents/Helpers/ffmpeg.
            dirs.push(d.join("../Helpers"));
        }
        dirs.push(d);
    }
    if cfg!(target_os = "macos") {
        // Une application lancée du Finder ne reçoit pas le PATH du terminal.
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    // Chemin entier : un export lance FFmpeg depuis son dossier de travail.
    let found = dirs.into_iter().map(|d| d.join(&file)).find(|p| p.is_file());
    found.map_or_else(|| PathBuf::from(file), |p| std::path::absolute(&p).unwrap_or(p))
}

pub(crate) fn command(name: &str) -> Command {
    let mut c = Command::new(tool(name));
    c.stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

pub fn available() -> bool {
    let ok = |n| command(n).arg("-version").stdout(Stdio::null()).status().is_ok_and(|s| s.success());
    ok("ffmpeg") && ok("ffprobe")
}

#[cfg(test)]
mod tests {
    #[test]
    fn old_ffmpeg_is_recognised() {
        assert!(super::old("ffmpeg version 4.4.2-0ubuntu0.22.04.1 Copyright"));
        for v in ["5.1.6-0+deb12u1", "7.1.1", "n8.1", "N-120000-g1234", "44.0"] {
            assert!(!super::old(&format!("ffmpeg version {v} Copyright")), "{v}");
        }
    }
}
