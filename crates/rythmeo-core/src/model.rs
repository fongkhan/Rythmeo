//! Modèle de document : rôles, phrases, signes, boucles, plans, positions.

use crate::timecode::Rate;

pub const TRACKS: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignKind {
    InOpen,
    InClose,
    OutOpen,
    OutClose,
    Mpb,
    Fvr,
    Weuque,
    A,
    I,
    O,
    Neutral,
}

impl SignKind {
    pub const ALL: [SignKind; 11] = [
        SignKind::InOpen, SignKind::InClose, SignKind::OutOpen, SignKind::OutClose, SignKind::Mpb,
        SignKind::Fvr, SignKind::Weuque, SignKind::A, SignKind::I, SignKind::O, SignKind::Neutral,
    ];

    pub fn xml(self) -> &'static str {
        match self {
            SignKind::InOpen => "in_open",
            SignKind::InClose => "in_close",
            SignKind::OutOpen => "out_open",
            SignKind::OutClose => "out_close",
            SignKind::Mpb => "mpb",
            SignKind::Fvr => "fvr",
            SignKind::Weuque => "weuque",
            SignKind::A => "a",
            SignKind::I => "i",
            SignKind::O => "o",
            SignKind::Neutral => "neutral",
        }
    }

    /// Comme l'original, tout type inconnu est lu comme neutre.
    pub fn from_xml(s: &str) -> Self {
        Self::ALL.into_iter().find(|k| k.xml() == s).unwrap_or(SignKind::Neutral)
    }

    pub fn label(self) -> &'static str {
        match self {
            SignKind::InOpen => "Début de phrase, bouche ouverte",
            SignKind::InClose => "Début de phrase, bouche fermée",
            SignKind::OutOpen => "Fin de phrase, bouche ouverte",
            SignKind::OutClose => "Fin de phrase, bouche fermée",
            SignKind::Mpb => "Labiale m, b, p",
            SignKind::Fvr => "Demi-labiale f, v, r",
            SignKind::Weuque => "Cul de poule w, eu, que",
            SignKind::A => "Voyelle A",
            SignKind::I => "Voyelle I",
            SignKind::O => "Voyelle O",
            SignKind::Neutral => "Neutre",
        }
    }

    pub fn is_in(self) -> bool {
        matches!(self, SignKind::InOpen | SignKind::InClose)
    }
    pub fn is_out(self) -> bool {
        matches!(self, SignKind::OutOpen | SignKind::OutClose)
    }
    pub fn is_bound(self) -> bool {
        self.is_in() || self.is_out()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sign {
    pub frame: i64,
    pub kind: SignKind,
    /// Frontière de caractère à laquelle le signe est accroché, `None` s'il est libre.
    pub anchor: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Line {
    pub role: Option<String>,
    pub track: u8,
    pub off: bool,
    pub reac: bool,
    pub text: String,
    /// Toujours triés par image.
    pub signs: Vec<Sign>,
}

impl Line {
    pub fn char_len(&self) -> usize {
        self.text.chars().count()
    }
    pub fn start(&self) -> i64 {
        self.signs.first().map_or(0, |s| s.frame)
    }
    /// Image de fin si la phrase est fermée.
    pub fn out(&self) -> Option<i64> {
        self.signs.iter().rev().find(|s| s.kind.is_out()).map(|s| s.frame)
    }
    pub fn is_open(&self) -> bool {
        self.out().is_none()
    }
    pub fn last_frame(&self) -> i64 {
        self.signs.last().map_or(0, |s| s.frame)
    }
    pub fn contains(&self, frame: i64) -> bool {
        self.start() <= frame && frame <= self.last_frame()
    }
    /// Texte sans espaces superflues, pour le script et les exports.
    pub fn clean_text(&self) -> String {
        clean(&self.text)
    }
    pub fn sort_signs(&mut self) {
        self.signs.sort_by_key(|s| s.frame);
    }
    pub fn shift(&mut self, delta: i64) {
        for s in &mut self.signs {
            s.frame += delta;
        }
    }
}

pub fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Gender {
    #[default]
    Neutral,
    Male,
    Female,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Role {
    pub id: String,
    pub name: String,
    pub gender: Gender,
    pub color: [u8; 3],
    pub description: String,
    /// Photo encodée en base64, conservée telle quelle.
    pub image: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loop {
    pub frame: i64,
    pub number: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub frame: i64,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Person {
    pub name: String,
    pub firstname: String,
}

impl Person {
    pub fn full(&self) -> String {
        clean(&format!("{} {}", self.firstname, self.name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Header {
    pub title: String,
    pub title2: String,
    pub season: String,
    pub episode: String,
    pub episode_title: String,
    pub episode_title2: String,
    pub detector: Person,
    pub author1: Person,
    pub author2: Person,
    pub country: String,
    pub diffuser: String,
    pub director: String,
    pub actors: String,
    pub distributor: String,
    pub year: String,
    pub producer: String,
    pub notes: String,
    pub summary: String,
    pub video: String,
    pub audio: String,
    pub timestamp: i64,
    pub last_frame: i64,
    pub last_track: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Document {
    pub rate: Rate,
    pub header: Header,
    pub roles: Vec<Role>,
    pub lines: Vec<Line>,
    pub loops: Vec<Loop>,
    pub shots: Vec<i64>,
    pub bookmarks: Vec<Bookmark>,
    pub first_loop: i32,
}

pub const PALETTE: [[u8; 3]; 16] = [
    [0x1f, 0x5f, 0xbf], [0xc0, 0x2b, 0x2b], [0x1f, 0x8a, 0x3b], [0x8e, 0x3f, 0xb5],
    [0xb8, 0x66, 0x0d], [0x0f, 0x85, 0x8c], [0xb0, 0x2a, 0x75], [0x5b, 0x6b, 0x12],
    [0x3f, 0x4a, 0xa8], [0x7a, 0x44, 0x2b], [0x1c, 0x6e, 0x5a], [0x9c, 0x1f, 0x4e],
    [0x4a, 0x2f, 0x86], [0x6e, 0x58, 0x00], [0x2b, 0x52, 0x6e], [0x40, 0x40, 0x40],
];

impl Document {
    pub fn new() -> Self {
        Document { first_loop: 1, ..Default::default() }
    }

    pub fn role(&self, id: &str) -> Option<&Role> {
        self.roles.iter().find(|r| r.id == id)
    }
    pub fn role_by_name(&self, name: &str) -> Option<&Role> {
        let n = name.trim().to_lowercase();
        self.roles.iter().find(|r| r.name.to_lowercase() == n)
    }
    pub fn role_of(&self, line: &Line) -> Option<&Role> {
        line.role.as_deref().and_then(|id| self.role(id))
    }
    pub fn role_name(&self, line: &Line) -> &str {
        self.role_of(line).map_or("", |r| &r.name)
    }

    pub fn sort_roles(&mut self) {
        self.roles.sort_by_key(|r| r.name.to_lowercase());
    }

    pub fn sort(&mut self) {
        for l in &mut self.lines {
            l.sort_signs();
        }
        self.lines.sort_by_key(|l| (l.start(), l.track));
        self.loops.sort_by_key(|l| l.frame);
        self.loops.dedup_by_key(|l| l.frame);
        self.shots.sort_unstable();
        self.shots.dedup();
        self.bookmarks.sort_by_key(|b| b.frame);
        self.sort_roles();
        self.renumber_loops();
    }

    pub fn renumber_loops(&mut self) {
        for (i, l) in self.loops.iter_mut().enumerate() {
            l.number = self.first_loop + i as i32;
        }
    }

    /// Boucle contenant `frame`.
    pub fn loop_at(&self, frame: i64) -> Option<&Loop> {
        self.loops.iter().rev().find(|l| l.frame <= frame)
    }

    /// Fin de la boucle `i` : début de la suivante, ou dernière image utile.
    pub fn loop_end(&self, i: usize) -> Option<i64> {
        self.loops.get(i + 1).map(|l| l.frame).or_else(|| {
            let last = self.lines.iter().map(Line::last_frame).max()?;
            (last > self.loops[i].frame).then_some(last)
        })
    }

    pub fn lines_of(&self, role: &str) -> usize {
        self.lines.iter().filter(|l| l.role.as_deref() == Some(role)).count()
    }

    /// Plus grande image utilisée par le document.
    pub fn end(&self) -> i64 {
        self.lines.iter().map(Line::last_frame)
            .chain(self.loops.iter().map(|l| l.frame))
            .chain(self.shots.iter().copied())
            .max().unwrap_or(self.header.timestamp)
    }

    /// Change la cadence en conservant les timecodes affichés.
    pub fn set_rate(&mut self, rate: Rate) {
        if rate == self.rate {
            return;
        }
        let old = self.rate;
        let conv = |f: i64| -> i64 {
            let tc = old.format(f);
            rate.parse(&tc).unwrap_or_else(|| {
                // L'image n'existe pas à la nouvelle cadence : dernière image de la seconde.
                rate.parse(&format!("{}:{:02}", &tc[..8], rate.fps - 1)).unwrap_or(f)
            })
        };
        for l in &mut self.lines {
            for s in &mut l.signs {
                s.frame = conv(s.frame);
            }
        }
        for l in &mut self.loops {
            l.frame = conv(l.frame);
        }
        for s in &mut self.shots {
            *s = conv(*s);
        }
        for b in &mut self.bookmarks {
            b.frame = conv(b.frame);
        }
        self.header.timestamp = conv(self.header.timestamp);
        self.header.last_frame = conv(self.header.last_frame);
        self.rate = rate;
        self.sort();
    }

    /// Identifiant de rôle unique, dérivé du nom (minuscules sans accents).
    pub fn make_role_id(&self, name: &str) -> String {
        let base: String = name.to_lowercase().chars().map(|c| match c {
            'a'..='z' | '0'..='9' => c,
            'é' | 'è' | 'ê' | 'ë' | '&' => 'e',
            'à' | 'â' | 'ä' | '@' => 'a',
            'ç' => 'c',
            'ì' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            _ => '_',
        }).collect();
        // Un identifiant XML ne peut pas commencer par un chiffre.
        let base = if base.is_empty() || base.starts_with(|c: char| c.is_ascii_digit()) { format!("_{base}") } else { base };
        if self.role(&base).is_none() {
            return base;
        }
        (1..).map(|i| format!("{base}_{i}")).find(|id| self.role(id).is_none()).unwrap()
    }

    pub fn add_role(&mut self, name: &str) -> Result<String, String> {
        let name = clean(name);
        if name.is_empty() {
            return Err("Le nom est obligatoire.".into());
        }
        if self.role_by_name(&name).is_some() {
            return Err("Un rôle portant ce nom existe déjà.".into());
        }
        let id = self.make_role_id(&name);
        let color = PALETTE.into_iter().min_by_key(|c| self.roles.iter().filter(|r| r.color == *c).count()).unwrap();
        self.roles.push(Role { id: id.clone(), name, gender: Gender::Neutral, color, description: String::new(), image: None });
        self.sort_roles();
        Ok(id)
    }
}
