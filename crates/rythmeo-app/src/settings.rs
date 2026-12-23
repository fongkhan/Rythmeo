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
    /// Sortie son choisie ; celle de l'ordinateur sinon.
    pub output_name: Option<String>,
    /// Timecode externe : MIDI ou entrée son, et laquelle.
    pub sync_midi: bool,
    pub sync_port: Option<String>,
    pub sync_input: Option<String>,
    pub sync_channel: usize,
    /// Langues de l'export TTAL.
    pub ttal_lang: String,
    pub ttal_original: String,
    pub dark: bool,
    /// Clair ou sombre comme l'ordinateur ; `dark` ne sert plus alors qu'à défaut.
    pub dark_auto: bool,
    /// Suivre le contraste, les animations et la taille du texte réglés sur l'ordinateur.
    pub follow_system: bool,
    /// Souligner les mots inconnus du correcteur du système.
    pub spell: bool,
    /// Agrandissement de toute l'interface, de 1 à 2.
    pub ui_scale: f32,
    /// Traits plus épais sur la bande, aucun rôle estompé.
    pub contrast: bool,
    /// Au lancement sans fichier, rouvrir le projet le plus récent.
    pub reopen_last: bool,
    /// Vue d'ensemble du film et barre de signes, au-dessus de la bande.
    pub overview: bool,
    pub sign_bar: bool,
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
    /// Enregistrement des voix : micro (celui du système par défaut), entrée, retard non annoncé.
    pub mic_name: Option<String>,
    pub mic_channel: usize,
    pub mic_latency_ms: i32,
    /// Son du film pendant une prise : 0 VO, 1 VI, 2 rien.
    pub rec_listen: u8,
    /// Son du film pendant une répétition, avec les mêmes valeurs.
    pub rehearse_listen: u8,
    /// Phrases enregistrées à l'heure, pour estimer la durée d'une séance.
    pub plan_rate: u32,
    /// Réplique suivante annoncée sur l'écran comédien.
    pub actor_next: bool,
    /// Entendre les voix retenues des autres rôles pendant une prise.
    pub rec_others: bool,
    pub rec_countdown: bool,
    pub rec_beep: bool,
    /// Défilement avant la phrase, en secondes.
    pub rec_preroll: f32,
    pub rec_repeat: bool,
    /// Amener les voix à −16 LUFS à l'écoute et à l'export.
    pub rec_level: bool,
    /// Allure de la bande rythmo.
    pub band: crate::rythmo::Style,
    /// Derniers réglages de l'export vidéo.
    pub movie: crate::movie::Options,
    /// Entendre les voix retenues pendant la lecture.
    pub hear_takes: bool,
    /// Serveur de test de DDD, dans une version de développement ; vide : le vrai site.
    #[cfg(debug_assertions)]
    ddd_site: String,
    /// Liaison facultative avec DDD : nom du compte, jamais de jeton.
    pub ddd_account: String,
    /// Adresse du proxy, sans identifiants.
    pub ddd_proxy: String,
    /// Comédiens qui acceptent que leurs prises partent vers DDD pour y être analysées.
    pub ddd_voices: Vec<String>,
    /// Analyser d'office les prises retenues.
    pub ddd_auto_analyse: bool,
    /// Position et taille de l'écran de contrôle.
    pub control_rect: Option<[f32; 4]>,
    /// Raccourcis changés : combinaison d'origine → nouvelle combinaison.
    pub keys: std::collections::BTreeMap<String, String>,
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
            dark_auto: false,
            follow_system: true,
            spell: true,
            ui_scale: 1.0,
            contrast: false,
            reopen_last: false,
            overview: true,
            sign_bar: true,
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
            output_name: None,
            sync_midi: false,
            sync_port: None,
            sync_input: None,
            sync_channel: 0,
            ttal_lang: "fr".into(),
            ttal_original: "en".into(),
            skip_version: None,
            actor_image: true,
            actor_zoom: 1.6,
            actor_at_start: None,
            mic_name: None,
            mic_channel: 0,
            mic_latency_ms: 0,
            rec_listen: 1,
            rehearse_listen: 0,
            plan_rate: 60,
            actor_next: true,
            rec_others: true,
            rec_countdown: true,
            rec_beep: true,
            rec_preroll: 2.0,
            rec_repeat: false,
            rec_level: false,
            band: Default::default(),
            movie: Default::default(),
            hear_takes: true,
            #[cfg(debug_assertions)]
            ddd_site: String::new(),
            ddd_account: String::new(),
            ddd_proxy: String::new(),
            ddd_voices: Vec::new(),
            ddd_auto_analyse: false,
            control_rect: None,
            keys: Default::default(),
        }
    }
}

/// Dernier échec d'écriture des réglages, à dire une fois.
static ERROR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn take_error() -> Option<String> {
    ERROR.lock().unwrap().take()
}

impl Settings {
    /// Site de DDD. Dans une version publiée, rien ne le change.
    pub fn ddd_site(&self) -> &str {
        #[cfg(debug_assertions)]
        if !self.ddd_site.is_empty() {
            return &self.ddd_site;
        }
        rythmeo_ddd::SITE
    }

    /// Autre site, pour une version de développement ; `SITE` ou vide : le vrai.
    #[cfg(debug_assertions)]
    pub fn set_ddd_site(&mut self, s: &str) {
        self.ddd_site = if s == rythmeo_ddd::SITE { String::new() } else { s.into() };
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

/// Cache de la liaison avec DDD : envois à reprendre, résultats des traitements.
pub fn ddd_cache() -> PathBuf {
    if std::env::var_os("RYTHMEO_DATA").is_some() {
        return data_dir().join("DDD");
    }
    dirs::cache_dir().unwrap_or_else(data_dir).join("Rythmeo").join("DDD")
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
        let Ok(b) = std::fs::read(Self::file()) else { return Self::default() };
        serde_json::from_slice(&b).unwrap_or_else(|_| {
            // Illisible : mis de côté avant que des réglages neufs le remplacent.
            let _ = std::fs::rename(Self::file(), Self::file().with_extension("abime.json"));
            Self::default()
        })
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(data_dir());
        if let Ok(s) = serde_json::to_string_pretty(self) {
            if let Err(e) = crate::files::write_atomic(&Self::file(), &s) {
                *ERROR.lock().unwrap() = Some(e);
            }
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
