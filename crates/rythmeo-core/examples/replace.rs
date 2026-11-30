//! Essaie un remplacement aller-retour : `cargo run -p rythmeo-core --example replace -- fichier.detx ancien nouveau`.

use rythmeo_core::{detx, search::Query};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let original = detx::load(&detx::decode(&std::fs::read(&a[1]).expect("lecture")), None).expect("DetX invalide");
    let mut d = original.clone();
    let q = |t: &str| Query { text: t.into(), case: true, ..Default::default() };
    let there = d.replace_all(&q(&a[2]), &a[3]);
    let ordered = d.lines.iter().all(|l| {
        let v: Vec<usize> = l.signs.iter().filter_map(|s| s.anchor).collect();
        v.windows(2).all(|w| w[0] <= w[1]) && v.last().is_none_or(|x| *x <= l.char_len())
    });
    let back = d.replace_all(&q(&a[3]), &a[2]);
    println!("aller {there:?}, retour {back:?}, accroches ordonnées : {ordered}, identique à l'original : {}", d == original);
}
