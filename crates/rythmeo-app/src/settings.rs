use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub autosave: bool,
    pub autosave_minutes: u32,
    pub prefix_copies: bool,
    pub auto_close_reactions: bool,
    pub control_screen_at_start: bool,
    /// Décalage de l'écran principal par rapport à l'écran de contrôle, en millisecondes.
    pub main_delay_ms: i32,
    /// Retard du son ajouté à celui qu'annonce la carte son.
    pub audio_latency_ms: u32,
    pub dark: bool,
    pub zoom: f32,
    pub volume: f32,
    pub high_quality: bool,
    pub recent: Vec<PathBuf>,
    pub last_dir: Option<PathBuf>,
    pub video_dir: Option<PathBuf>,
    pub export_dir: Option<PathBuf>,
    pub shot_gap_ms: u32,
    /// Demander le rôle à chaque nouvelle phrase, comme l'original.
    pub ask_role: bool,
    pub waveform: bool,
    /// Chercher une nouvelle version au lancement, une fois par jour.
    pub check_updates: bool,
    /// La question a été posée : rien n'est demandé à GitHub avant.
    pub updates_asked: bool,
    /// Dernière recherche, en secondes Unix.
    pub last_update_check: u64,
    /// Version que l'utilisateur ne veut pas qu'on lui propose.
    pub skip_version: Option<String>,
    /// Écran comédien : image au-dessus de la bande, et agrandissement de la bande.
    pub actor_image: bool,
    pub actor_zoom: f32,
    /// Écran où ouvrir l'écran comédien au lancement.
    pub actor_at_start: Option<usize>,
    /// Position et taille de l'écran de contrôle.
    pub control_rect: Option<[f32; 4]>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            autosave: true,
            autosave_minutes: 5,
            prefix_copies: true,
            auto_close_reactions: false,
            control_screen_at_start: false,
            main_delay_ms: 0,
            dark: true,
            zoom: 6.0,
            volume: 1.0,
            high_quality: false,
            recent: Vec::new(),
            last_dir: None,
            video_dir: None,
            export_dir: None,
            shot_gap_ms: 200,
            ask_role: true,
            waveform: true,
            check_updates: true,
            updates_asked: false,
            last_update_check: 0,
            audio_latency_ms: 0,
            skip_version: None,
            actor_image: true,
            actor_zoom: 1.6,
            actor_at_start: None,
            control_rect: None,
        }
    }
}

/// `RYTHMEO_DATA` remplace le dossier de données (utile pour les essais).
pub fn data_dir() -> PathBuf {
    std::env::var_os("RYTHMEO_DATA").map(PathBuf::from)
        .unwrap_or_else(|| dirs::data_dir().unwrap_or_default().join("Rythmeo"))
}

pub fn autosave_dir() -> PathBuf {
    data_dir().join("Autosave")
}

/// Copies de travail des vidéos difficiles.
pub fn proxy_dir() -> PathBuf {
    if std::env::var_os("RYTHMEO_DATA").is_some() {
        return data_dir().join("Videos");
    }
    dirs::cache_dir().unwrap_or_else(data_dir).join("Rythmeo").join("Videos")
}

/// Reprend les réglages et sauvegardes de la version publiée sous l'ancien nom, une seule fois.
pub fn migrate() {
    if std::env::var_os("RYTHMEO_DATA").is_some() {
        return;
    }
    if let Some(d) = dirs::data_dir() {
        adopt(&d.join("Cappella-rust"), &data_dir());
    }
}

/// Copie `old` vers `new` si `new` n'existe pas ; l'ancien dossier est laissé en place.
/// Les copies de travail, volumineuses, ne sont pas reprises : elles se refont.
fn adopt(old: &Path, new: &Path) {
    if new.exists() || !old.is_dir() {
        return;
    }
    fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)?.flatten() {
            let (p, name) = (e.path(), e.file_name());
            if p.is_dir() {
                if name != "Videos" {
                    copy(&p, &to.join(name))?;
                }
            } else {
                std::fs::copy(&p, to.join(name))?;
            }
        }
        Ok(())
    }
    let _ = copy(old, new);
}

impl Settings {
    fn file() -> PathBuf {
        data_dir().join("settings.json")
    }

    pub fn load() -> Self {
        std::fs::read(Self::file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(data_dir());
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::file(), s);
        }
    }

    pub fn add_recent(&mut self, p: PathBuf) {
        self.recent.retain(|x| *x != p);
        self.recent.insert(0, p);
        self.recent.truncate(10);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn former_settings_are_adopted_once() {
        let d = std::env::temp_dir().join(format!("rythmeo-reprise-{}", std::process::id()));
        let (old, new) = (d.join("ancien"), d.join("nouveau"));
        std::fs::create_dir_all(old.join("Autosave")).unwrap();
        std::fs::create_dir_all(old.join("Videos")).unwrap();
        std::fs::write(old.join("settings.json"), "a").unwrap();
        std::fs::write(old.join("Autosave/x.bak"), "b").unwrap();
        adopt(&old, &new);
        assert!(new.join("Autosave/x.bak").exists() && !new.join("Videos").exists());
        std::fs::write(new.join("settings.json"), "modifié").unwrap();
        adopt(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("settings.json")).unwrap(), "modifié");
        assert!(old.join("settings.json").exists());
        std::fs::remove_dir_all(d).unwrap();
    }
}
