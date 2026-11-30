//! Lit un DetX et le réécrit : `cargo run -p rythmeo-core --example rewrite -- entrée.detx sortie.detx`.
//! Sert à comparer la sortie avec un fichier d'origine.

use rythmeo_core::{detx, verify, Document};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let text = detx::decode(&std::fs::read(&a[1]).expect("lecture"));
    let doc: Document = detx::load(&text, None).expect("DetX invalide");
    let out = detx::store(&doc, "test");
    assert_eq!(detx::load(&out, None).expect("relecture"), doc, "aller-retour instable");
    std::fs::write(&a[2], out).expect("écriture");

    println!("{} | {} rôles, {} phrases, {} boucles, {} plans", doc.rate, doc.roles.len(), doc.lines.len(), doc.loops.len(), doc.shots.len());
    let overlaps = doc.lines.iter().enumerate().filter(|(i, l)| {
        doc.lines[i + 1..].iter().any(|m| m.track == l.track && m.start() < l.last_frame())
    }).count();
    let same = doc.lines.windows(2).filter(|w| w[0].track == w[1].track && w[0].start() == w[1].start()).count();
    let dup = doc.lines.iter().filter(|l| l.signs.windows(2).any(|w| w[0].frame == w[1].frame)).count();
    println!("chevauchements sur une piste : {overlaps}, débuts identiques : {same}, signes superposés : {dup}, erreurs : {}", verify::verify(&doc).iter().filter(|p| p.is_error()).count());
}
