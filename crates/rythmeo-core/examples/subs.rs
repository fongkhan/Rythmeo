//! Essaie l'import de sous-titres : `cargo run -p rythmeo-core --example subs -- fichiers…`

use rythmeo_core::{detx, subtitles, Document};

fn main() {
    for p in std::env::args().skip(1) {
        let cues = subtitles::parse(&detx::decode(&std::fs::read(&p).expect("lecture")));
        let mut d = Document::new();
        d.header.timestamp = 90000;
        let r = d.import_subtitles(&cues, subtitles::Options { offset: 0, roles: true, strip_sdh: false });
        let tracks: Vec<usize> = (0..4).map(|t| d.lines.iter().filter(|l| l.track == t).count()).collect();
        let again = detx::load(&detx::store(&d, "test"), None).expect("relecture");
        assert_eq!(again.lines, d.lines);
        println!("{:4} sous-titres, {r:?}, pistes {tracks:?}", cues.len());
        for l in d.lines.iter().take(3) {
            println!("     {} {} : {}", d.rate.format(l.start()), d.role_name(l), l.text);
        }
    }
}
