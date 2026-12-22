//! Écrit l'icône en PNG, aux noms qu'attend `iconutil` sur macOS, ou un paquet MSIX.
//!
//!     cargo run -p rythmeo-app --example icon -- Rythmeo.iconset
//!     cargo run -p rythmeo-app --example icon -- Detx.iconset detx
//!     cargo run -p rythmeo-app --example icon -- Assets msix

#[path = "../src/icon.rs"]
mod icon;

use image::RgbaImage;

fn square(n: usize, draw: fn(usize) -> Vec<u8>) -> RgbaImage {
    RgbaImage::from_raw(n as u32, n as u32, draw(n)).unwrap()
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args_os().nth(1).expect("dossier de sortie"));
    std::fs::create_dir_all(&dir).unwrap();
    let kind = std::env::args().nth(2);
    if kind.as_deref() == Some("msix") {
        for (n, name) in [(50, "StoreLogo"), (44, "Square44x44Logo"), (150, "Square150x150Logo")] {
            square(n, icon::pixels).save(dir.join(format!("{name}.png"))).unwrap();
        }
        square(256, icon::document).save(dir.join("DetxLogo.png")).unwrap();
        // Pour la fiche du Store, hors du paquet.
        if let Some(store) = std::env::args_os().nth(3) {
            square(300, icon::pixels).save(store).unwrap();
        }
        let mut wide = RgbaImage::new(310, 150);
        image::imageops::overlay(&mut wide, &square(120, icon::pixels), 95, 15);
        wide.save(dir.join("Wide310x150Logo.png")).unwrap();
        return;
    }
    let draw = if kind.as_deref() == Some("detx") { icon::document } else { icon::pixels };
    for n in [16, 32, 128, 256, 512] {
        for (k, suffix) in [(1, ""), (2, "@2x")] {
            square(n * k, draw).save(dir.join(format!("icon_{n}x{n}{suffix}.png"))).unwrap();
        }
    }
}
