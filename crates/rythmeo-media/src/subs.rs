//! Sous-titres texte d'une vidéo ou d'un format rare, convertis en ASS par FFmpeg.

use crate::command;
use std::path::Path;

/// Formats lus directement, sans FFmpeg.
pub const PLAIN: &[&str] = &["srt", "ass", "ssa", "vtt", "ttal"];

/// Contenu ASS de la première piste de sous-titres.
pub fn extract(path: &Path) -> Result<Vec<u8>, String> {
    let out = command("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"]).arg(path)
        .args(["-map", "0:s:0", "-f", "ass", "pipe:1"])
        .output().map_err(|e| format!("FFmpeg est introuvable ({e})."))?;
    if out.status.success() && !out.stdout.is_empty() {
        Ok(out.stdout)
    } else {
        Err("Aucun sous-titre texte n'a été trouvé. Les sous-titres en image (DVD, Blu-ray) ne sont pas lisibles.".into())
    }
}
