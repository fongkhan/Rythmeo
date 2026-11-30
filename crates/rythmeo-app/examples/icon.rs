//! Écrit l'icône en PNG, aux noms qu'attend `iconutil` sur macOS.
//!
//!     cargo run -p rythmeo-app --example icon -- Rythmeo.iconset

#[path = "../src/icon.rs"]
mod icon;

fn main() {
    let dir = std::path::PathBuf::from(std::env::args_os().nth(1).expect("dossier de sortie"));
    std::fs::create_dir_all(&dir).unwrap();
    for n in [16, 32, 128, 256, 512] {
        for (k, suffix) in [(1, ""), (2, "@2x")] {
            let s = n * k;
            let p = dir.join(format!("icon_{n}x{n}{suffix}.png"));
            image::RgbaImage::from_raw(s as u32, s as u32, icon::pixels(s)).unwrap().save(p).unwrap();
        }
    }
}
