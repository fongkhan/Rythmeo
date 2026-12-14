//! Vidéo et son via FFmpeg (processus externes), sortie audio via cpal.

pub mod audio;
pub mod bwf;
pub mod dub;
pub mod extract;
pub mod mic;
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
    dirs.into_iter().map(|d| d.join(&file)).find(|p| p.is_file()).unwrap_or_else(|| PathBuf::from(file))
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
