//! Référence temporelle des fichiers Broadcast Wave (bloc `bext`).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Heure de début du fichier, en secondes depuis minuit. `None` si ce n'est pas un BWF.
pub fn time_reference(path: &Path) -> Option<f64> {
    read(&mut File::open(path).ok()?)
}

fn read<R: Read + Seek>(f: &mut R) -> Option<f64> {
    let mut h = [0u8; 12];
    f.read_exact(&mut h).ok()?;
    if &h[..4] != b"RIFF" && &h[..4] != b"RF64" || &h[8..] != b"WAVE" {
        return None;
    }
    let (mut rate, mut reference) = (None, None);
    while rate.is_none() || reference.is_none() {
        let mut c = [0u8; 8];
        f.read_exact(&mut c).ok()?;
        let len = u32::from_le_bytes(c[4..].try_into().unwrap()) as i64;
        let start = f.stream_position().ok()?;
        match &c[..4] {
            b"fmt " if len >= 8 => {
                let mut b = [0u8; 8];
                f.read_exact(&mut b).ok()?;
                rate = Some(u32::from_le_bytes(b[4..].try_into().unwrap()));
            }
            b"bext" if len >= 346 => {
                f.seek(SeekFrom::Current(338)).ok()?;
                let mut b = [0u8; 8];
                f.read_exact(&mut b).ok()?;
                reference = Some(u64::from_le_bytes(b));
            }
            _ => {}
        }
        f.seek(SeekFrom::Start(start as u64 + (len + (len & 1)) as u64)).ok()?;
    }
    let rate = rate.filter(|r| *r > 0)?;
    Some(reference? as f64 / rate as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn reads_bext() {
        let mut v = b"RIFF\0\0\0\0WAVEbext".to_vec();
        v.extend(346u32.to_le_bytes());
        v.extend([0; 338]);
        v.extend((48000u64 * 3600).to_le_bytes());
        v.extend(b"fmt ");
        v.extend(16u32.to_le_bytes());
        v.extend([1, 0, 2, 0]);
        v.extend(48000u32.to_le_bytes());
        v.extend([0; 8]);
        assert_eq!(read(&mut Cursor::new(&v)), Some(3600.0));
        assert_eq!(read(&mut Cursor::new(b"RIFF\0\0\0\0WAVE")), None);
    }
}
