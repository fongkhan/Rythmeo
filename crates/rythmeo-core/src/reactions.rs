//! Réactions insérées au clavier en mode Détection.

pub struct Reaction {
    /// Caractère tapé (la casse compte : `U` = Maj + U).
    pub key: char,
    pub text: &'static str,
}

const fn r(key: char, text: &'static str) -> Reaction {
    Reaction { key, text }
}

pub const REACTIONS: &[Reaction] = &[
    r('a', "ah"), r('e', "(effort)"), r('r', "(réac)"), r('t', "tst"), r('u', "euh"), r('U', "huh!"),
    r('i', "(rire)"), r('o', "oh"), r('O', "OUT"), r('p', "(peur)"), r('s', "snif"), r('f', "fff"),
    r('F', "(_fin)"), r('g', "grrr"), r('G', "argh!"), r('h', "hhh"), r('H', "han!"), r('j', "(joie)"),
    r('l', "(pleure)"), r('m', "mts"), r('M', "mmm"), r('x', "X"), r('c', "(course)"), r('?', "(réac ?)"),
];

pub fn find(key: char) -> Option<&'static str> {
    REACTIONS.iter().find(|r| r.key == key).map(|r| r.text)
}
