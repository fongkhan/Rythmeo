// Icône dessinée : quatre pistes et la barre de synchro.
// Partagé avec build.rs, qui en fait l'icône de l'exécutable.

pub fn pixels(size: usize) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(size * size * 4);
    for py in 0..size {
        for px in 0..size {
            // Dessin sur une grille de 64.
            let (x, y) = (px * 64 / size, py * 64 / size);
            let bar = (18..=21).contains(&x);
            let band = y % 16 >= 4 && y % 16 < 12 && (x > 26 + (y / 16) * 5) && x < 60 - (y / 16) * 4;
            let c: [u8; 4] = if bar {
                [230, 60, 50, 255]
            } else if band {
                [[70, 130, 230, 255], [60, 170, 90, 255], [220, 150, 40, 255], [160, 90, 200, 255]][y / 16]
            } else {
                [28, 32, 40, 255]
            };
            rgba.extend(c);
        }
    }
    rgba
}
