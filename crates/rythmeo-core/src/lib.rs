//! Cœur métier de Rythmeo : modèle de bande rythmo, formats de fichiers,
//! édition, vérification et exports. Aucune dépendance à l'interface ni à la vidéo.

pub mod det;
pub mod detx;
pub mod edit;
pub mod export;
pub mod layout;
pub mod model;
pub mod reactions;
pub mod search;
pub mod overlay;
pub mod stats;
pub mod subtitles;
pub mod timecode;
pub mod ttal;
pub mod verify;

pub use model::*;
pub use timecode::Rate;

/// « 1 prise ajoutée », « 3 prises ajoutées » : chaque mot prend la marque du pluriel à partir de deux.
pub fn count(n: usize, what: &str) -> String {
    let s = if n > 1 { "s" } else { "" };
    what.split(' ').fold(n.to_string(), |t, w| format!("{t} {w}{s}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts_agree() {
        assert_eq!([0, 1, 2].map(|n| super::count(n, "prise ajoutée")), ["0 prise ajoutée", "1 prise ajoutée", "2 prises ajoutées"]);
    }
}
