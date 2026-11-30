//! Import de l'ancien format binaire `.det` (Cappella 1).
//! Structure reconstituée par analyse statique, jamais confrontée à un vrai fichier.

use crate::detx::cp1252;
use crate::model::*;
use crate::timecode::Rate;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("fichier .det tronqué")]
    Truncated,
    #[error("fichier .det invalide ou corrompu : {0}")]
    Corrupt(&'static str),
}

struct R<'a>(&'a [u8]);

impl<'a> R<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if self.0.len() < n {
            return Err(Error::Truncated);
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    /// Chaîne MFC : longueur sur 1 octet, ou 0xFF puis 2 octets.
    fn str(&mut self) -> Result<String, Error> {
        let n = match self.u8()? {
            0xff => self.u16()? as usize,
            n => n as usize,
        };
        Ok(cp1252(self.take(n)?))
    }
}

fn kind(code: u32) -> SignKind {
    use SignKind::*;
    match code {
        3 => InOpen,
        4 => OutOpen,
        5 => InClose,
        6 => OutClose,
        7 => Mpb,
        8 => Fvr,
        9 => Weuque,
        16 => A,
        17 => I,
        18 => O,
        _ => Neutral,
    }
}

pub fn load(bytes: &[u8]) -> Result<Document, Error> {
    let mut r = R(bytes);
    if !matches!(r.u32()?, 0x66 | 0x68) {
        return Err(Error::Corrupt("en-tête"));
    }
    if r.str()? != "CRythmo" {
        return Err(Error::Corrupt("objet CRythmo absent"));
    }
    if r.u32()? != 0x69 {
        return Err(Error::Corrupt("version de CRythmo"));
    }
    let mut doc = Document::new();
    doc.header.title = r.str()?;
    // Rôle exact de ces quatre champs non établi : conservés dans les notes.
    let mut notes = Vec::new();
    for _ in 0..4 {
        notes.push(r.str()?);
    }
    doc.header.notes = notes.into_iter().filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join("\n");
    let fps = r.u32()?;
    let drop = r.u32()? != 0;
    doc.rate = if (1..=120).contains(&fps) { Rate::new(fps, drop) } else { Rate::default() };
    let (nr, nl, ns) = (r.u32()? as usize, r.u32()? as usize, r.u32()? as usize);
    let index = (|| nr.checked_add(nl)?.checked_mul(8)?.checked_add(ns.checked_mul(7)?))();
    r.take(index.ok_or(Error::Corrupt("compteurs"))?)?;

    let mut ids = Vec::new();
    for _ in 0..nr {
        let has_image = match r.u16()? {
            0x65 => false,
            0x66 => true,
            _ => return Err(Error::Corrupt("rôle")),
        };
        let (d1, d2, name) = (r.str()?, r.str()?, r.str()?);
        let color = [r.u8()?, r.u8()?, r.u8()?];
        let gender = r.u8()?;
        r.u32()?;
        let image = if has_image { Some(r.str()?).filter(|s| !s.is_empty()) } else { None };
        let name = if name.trim().is_empty() { format!("Rôle {}", ids.len() + 1) } else { name };
        let id = match doc.role_by_name(&clean(&name)) {
            Some(x) => x.id.clone(),
            None => doc.add_role(&name).map_err(|_| Error::Corrupt("nom de rôle"))?,
        };
        let role = doc.roles.iter_mut().find(|x| x.id == id).unwrap();
        role.description = clean(&format!("{d1} {d2}"));
        role.color = color;
        role.gender = match gender {
            1 => Gender::Male,
            2 => Gender::Female,
            _ => Gender::Neutral,
        };
        role.image = image;
        ids.push(id);
    }

    let mut lines = Vec::new();
    for _ in 0..nl {
        if r.u16()? != 0x66 {
            return Err(Error::Corrupt("ligne"));
        }
        let track = r.u32()?.min(TRACKS as u32 - 1) as u8;
        let text = r.str()?.replace("\r\n", "\n");
        let off = r.u32()? != 0;
        let role = ids.get(r.u32()? as usize).cloned();
        let n = r.u32()? as usize;
        r.take(n.checked_mul(4).ok_or(Error::Corrupt("ligne"))?)?;
        lines.push(Line { role, track, off, text, ..Default::default() });
    }

    for _ in 0..ns {
        if r.u16()? != 0x66 {
            return Err(Error::Corrupt("signe"));
        }
        let code = r.u32()?;
        r.u32()?;
        let frame = r.u32()? as i64;
        let pos = r.u32()? as i32;
        r.u32()?;
        let line = r.u32()? as usize;
        match code {
            0 => doc.shots.push(frame),
            1 => doc.loops.push(Loop { frame, number: 0 }),
            2..=0x19 => {
                let l: &mut Line = lines.get_mut(line).ok_or(Error::Corrupt("signe sans ligne"))?;
                let k = kind(code);
                let len = l.char_len();
                let anchor = if k.is_in() {
                    Some(0)
                } else if k.is_out() {
                    Some(len)
                } else {
                    usize::try_from(pos).ok().map(|p| p.min(len))
                };
                l.signs.push(Sign { frame, kind: k, anchor });
            }
            _ => return Err(Error::Corrupt("type de signe")),
        }
    }
    doc.lines = lines.into_iter().filter(|l| !l.signs.is_empty()).collect();
    if let Ok(ts) = r.u32() {
        doc.header.timestamp = ts as i64;
        doc.header.last_frame = ts as i64;
        doc.header.video = r.str().unwrap_or_default();
    }
    doc.sort();
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &mut Vec<u8>, t: &[u8]) {
        v.push(t.len() as u8);
        v.extend(t);
    }
    fn w(v: &mut Vec<u8>, n: u32) {
        v.extend(n.to_le_bytes());
    }

    fn sample() -> Vec<u8> {
        let mut v = Vec::new();
        w(&mut v, 0x68);
        s(&mut v, b"CRythmo");
        w(&mut v, 0x69);
        for t in [&b"Titre"[..], b"", b"", b"", b""] {
            s(&mut v, t);
        }
        for n in [25, 0, 1, 1, 4] {
            w(&mut v, n);
        }
        v.extend([0; 2 * 8 + 4 * 7]);
        v.extend(0x65u16.to_le_bytes());
        s(&mut v, b"");
        s(&mut v, b"desc");
        s(&mut v, b"Zo\xe9");
        v.extend([10, 20, 30, 2]);
        w(&mut v, 0);
        v.extend(0x66u16.to_le_bytes());
        w(&mut v, 1);
        s(&mut v, b"salut");
        for n in [1, 0, 0] {
            w(&mut v, n);
        }
        for (code, frame, pos) in [(3u32, 100u32, 0u32), (7, 110, 2), (4, 120, 5), (1, 90, 0)] {
            v.extend(0x66u16.to_le_bytes());
            for n in [code, 0, frame, pos, 0, 0] {
                w(&mut v, n);
            }
        }
        w(&mut v, 50);
        s(&mut v, b"a.mov");
        v
    }

    #[test]
    fn reads_reconstructed_layout() {
        let d = load(&sample()).unwrap();
        assert_eq!(d.roles[0].name, "Zoé");
        assert_eq!(d.roles[0].gender, Gender::Female);
        assert_eq!(d.lines[0].text, "salut");
        assert_eq!(d.lines[0].signs.iter().map(|s| (s.frame, s.anchor)).collect::<Vec<_>>(),
            [(100, Some(0)), (110, Some(2)), (120, Some(5))]);
        assert_eq!(d.loops, [Loop { frame: 90, number: 1 }]);
        assert_eq!(d.header.video, "a.mov");
    }

    #[test]
    fn never_panics_on_damage() {
        let v = sample();
        for n in 0..v.len() {
            let _ = load(&v[..n]);
            let mut c = v.clone();
            c[n] = 0xff;
            let _ = load(&c);
        }
    }
}
