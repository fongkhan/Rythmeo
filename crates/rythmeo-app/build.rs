//! Donne une icône à l'exécutable Windows.

#[path = "src/icon.rs"]
mod icon;

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let path = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("rythmeo.ico");
    std::fs::write(&path, ico(&[16, 32, 48, 64])).unwrap();
    #[cfg(windows)]
    {
        let mut r = winresource::WindowsResource::new();
        r.set_icon(path.to_str().unwrap()).set("ProductName", "Rythmeo").set("FileDescription", "Rythmeo")
            .set("CompanyName", "Projet Rythmeo").set("LegalCopyright", "Logiciel libre, GNU GPL version 3")
            .set("OriginalFilename", "rythmeo.exe").set("InternalName", "rythmeo");
        if let Err(e) = r.compile() {
            // Sans le SDK Windows, l'application se construit quand même, sans icône.
            println!("cargo:warning=icône non intégrée : {e}");
        }
    }
}

/// Fichier ICO contenant des images BGRA 32 bits.
fn ico(sizes: &[usize]) -> Vec<u8> {
    let mut head = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut body = Vec::new();
    for &n in sizes {
        let rgba = icon::pixels(n);
        let mask = n.div_ceil(32) * 4 * n;
        let len = 40 + rgba.len() + mask;
        head.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        head.extend((len as u32).to_le_bytes());
        head.extend(((6 + 16 * sizes.len() + body.len()) as u32).to_le_bytes());
        body.extend(40u32.to_le_bytes());
        body.extend((n as u32).to_le_bytes());
        body.extend((2 * n as u32).to_le_bytes());
        body.extend([1, 0, 32, 0]);
        body.extend([0; 24]);
        // Lignes de bas en haut.
        for row in rgba.chunks(n * 4).rev() {
            for p in row.chunks(4) {
                body.extend([p[2], p[1], p[0], p[3]]);
            }
        }
        body.extend(std::iter::repeat_n(0, mask));
    }
    head.extend(body);
    head
}
