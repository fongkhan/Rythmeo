//! Page web en lecture seule pour les tablettes : un petit serveur HTTP sur le réseau local.
//!
//! La page reçoit le document, l'état de la lecture et l'heure du serveur ; elle dessine elle-même la bande,
//! à sa propre cadence. Les images partent en avance, pour s'afficher au bon moment malgré le réseau.

use crate::rythmo::role_color;
use rythmeo_core::{layout, Document};
use rythmeo_media::video::Frame;
use serde_json::json;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const PAGE: &str = include_str!("remote.html");
/// Port proposé ; un autre est pris s'il est occupé.
const PORT: u16 = 8425;
const MAX_CONNECTIONS: usize = 64;
const MAX_REQUEST: usize = 8192;
const IMAGE_WIDTH: u32 = 960;
/// Avance donnée aux images pendant la lecture, en secondes.
pub const LEAD: f64 = 0.3;

/// Image prête à partir, avec sa place dans le document.
struct Picture {
    id: u64,
    frame: i64,
    source: Arc<Frame>,
    jpeg: Option<Arc<Vec<u8>>>,
}

struct State {
    /// Change à chaque nouvelle que la page ne peut pas deviner.
    seq: u64,
    pos: f64,
    /// Images du document par seconde réelle.
    speed: f64,
    /// Heure de `pos`, en ms depuis le lancement du serveur.
    at: f64,
    doc_rev: u64,
    doc_json: Arc<String>,
    has_video: bool,
    picture: Option<Picture>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    start: Instant,
    token: String,
    stop: AtomicBool,
    connections: AtomicUsize,
    /// Pages ouvertes.
    viewers: AtomicUsize,
}

impl Shared {
    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }
}

pub struct Server {
    shared: Arc<Shared>,
    port: u16,
    published: Document,
    checked: Instant,
}

impl Server {
    pub fn start(doc: &Document) -> std::io::Result<Server> {
        let any = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
        let listener = TcpListener::bind((any, PORT)).or_else(|_| TcpListener::bind((any, 0)))?;
        Self::with(listener, doc)
    }

    pub(crate) fn with(listener: TcpListener, doc: &Document) -> std::io::Result<Server> {
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                seq: 1, pos: 0.0, speed: 0.0, at: 0.0, doc_rev: 1, doc_json: Arc::new(document_json(doc)), has_video: false, picture: None,
            }),
            changed: Condvar::new(),
            start: Instant::now(),
            token: token(),
            stop: AtomicBool::new(false),
            connections: AtomicUsize::new(0),
            viewers: AtomicUsize::new(0),
        });
        let s = shared.clone();
        std::thread::Builder::new().name("tablettes".into()).spawn(move || accept(&listener, &s))?;
        Ok(Server { shared, port, published: doc.clone(), checked: Instant::now() })
    }

    /// Adresses où ouvrir la page, la plus probable en premier.
    pub fn addresses(&self) -> Vec<String> {
        local_ips().into_iter().map(|ip| self.url(ip)).collect()
    }

    pub(crate) fn url(&self, ip: Ipv4Addr) -> String {
        format!("http://{ip}:{}/{}/", self.port, self.shared.token)
    }

    pub fn viewers(&self) -> usize {
        self.shared.viewers.load(Relaxed)
    }

    /// À chaque image de l'application. `speed` : images du document par seconde réelle.
    pub fn publish(&mut self, doc: &Document, pos: f64, speed: f64, has_video: bool, picture: Option<(i64, Arc<Frame>)>) {
        // Comparer tout le document est rapide, mais inutile soixante fois par seconde.
        let mut doc_json = None;
        if self.checked.elapsed() > Duration::from_millis(150) {
            self.checked = Instant::now();
            if self.published != *doc {
                self.published = doc.clone();
                doc_json = Some(Arc::new(document_json(doc)));
            }
        }
        let now = self.shared.now();
        let mut s = self.shared.state.lock().unwrap();
        let expected = s.pos + s.speed * (now - s.at) / 1000.0;
        let mut news = speed != s.speed || (pos - expected).abs() > 0.75 || has_video != s.has_video;
        (s.pos, s.speed, s.at, s.has_video) = (pos, speed, now, has_video);
        if let Some(j) = doc_json {
            s.doc_json = j;
            s.doc_rev += 1;
            news = true;
        }
        if news {
            s.seq += 1;
        }
        let mut new_picture = false;
        match picture {
            Some((frame, source)) => {
                if s.picture.as_ref().is_none_or(|p| p.frame != frame || !Arc::ptr_eq(&p.source, &source)) {
                    let id = s.picture.as_ref().map_or(0, |p| p.id) + 1;
                    s.picture = Some(Picture { id, frame, source, jpeg: None });
                    new_picture = true;
                }
            }
            None if !has_video => s.picture = None,
            None => {}
        }
        if news || new_picture {
            drop(s);
            self.shared.changed.notify_all();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
        self.shared.changed.notify_all();
    }
}

/// Code imprévisible placé dans l'adresse : il faut l'avoir reçu pour ouvrir la page.
fn token() -> String {
    use std::hash::{BuildHasher, Hasher};
    // Les clés de `RandomState` viennent du générateur aléatoire du système. Sans caractères ambigus.
    const CHARS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u32(std::process::id());
    let mut n = h.finish();
    (0..10).map(|_| {
        let c = CHARS[(n % 32) as usize] as char;
        n /= 32;
        c
    }).collect()
}

/// Adresses IPv4 de cette machine sur ses réseaux locaux.
fn local_ips() -> Vec<Ipv4Addr> {
    // Aucun paquet n'est émis : demande seulement par quelle carte passerait le trafic.
    let default = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()
        .and_then(|s| s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok().and_then(|_| s.local_addr().ok()))
        .map(|a| a.ip());
    let mut v: Vec<Ipv4Addr> = if_addrs::get_if_addrs().unwrap_or_default().into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(a) if a.is_private() || a.is_link_local() => Some(a),
            _ => None,
        }).collect();
    v.sort_by_key(|a| (Some(IpAddr::V4(*a)) != default, a.is_link_local(), *a));
    v.dedup();
    v
}

/// Ce que la page doit savoir du document : ni photos des rôles, ni chemins, ni notes.
fn document_json(doc: &Document) -> String {
    let color = |c: [u8; 3]| {
        let c = role_color(c, true);
        format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
    };
    let mut lines: Vec<_> = doc.lines.iter().filter(|l| !l.signs.is_empty()).map(|l| {
        let chars: Vec<char> = l.text.chars().collect();
        let segs: Vec<_> = layout::segments(l).iter().map(|s| {
            let t: String = chars[s.char_start..s.char_end].iter().map(|&c| if c == '\n' { '↵' } else { c }).collect();
            json!([t, s.frame_start, s.frame_end])
        }).collect();
        (l.start(), json!({ "t": l.track, "r": l.role, "o": l.off, "a": l.start(), "b": l.last_frame(), "open": l.is_open(), "s": segs }))
    }).collect();
    lines.sort_by_key(|l| l.0);
    json!({
        "title": doc.header.title,
        "fps": doc.rate.fps,
        "roles": doc.roles.iter().map(|r| json!({ "id": r.id, "name": r.name, "color": color(r.color) })).collect::<Vec<_>>(),
        "lines": lines.into_iter().map(|l| l.1).collect::<Vec<_>>(),
        "loops": doc.loops.iter().map(|l| json!([l.frame, l.number])).collect::<Vec<_>>(),
        "shots": doc.shots,
    }).to_string()
}

fn accept(listener: &TcpListener, shared: &Arc<Shared>) {
    while !shared.stop.load(Relaxed) {
        match listener.accept() {
            Ok((stream, from)) => {
                if !allowed(&from) || shared.connections.load(Relaxed) >= MAX_CONNECTIONS {
                    continue;
                }
                let s = shared.clone();
                shared.connections.fetch_add(1, Relaxed);
                let spawned = std::thread::Builder::new().name("tablette".into()).spawn(move || {
                    let _ = serve(stream, &s);
                    s.connections.fetch_sub(1, Relaxed);
                });
                if spawned.is_err() {
                    shared.connections.fetch_sub(1, Relaxed);
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Seulement le réseau local, même si la machine a une adresse publique.
fn allowed(from: &SocketAddr) -> bool {
    match from.ip() {
        IpAddr::V4(a) => a.is_private() || a.is_loopback() || a.is_link_local(),
        IpAddr::V6(_) => false,
    }
}

/// Lit une requête ; `None` à la fermeture de la connexion.
fn request(stream: &mut TcpStream, shared: &Shared) -> std::io::Result<Option<String>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    let begun = Instant::now();
    loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]);
            return Ok(head.lines().next().map(str::to_string));
        }
        if buf.len() > MAX_REQUEST || shared.stop.load(Relaxed) || begun.elapsed() > Duration::from_secs(20) {
            return Ok(None);
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(None),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(e),
        }
    }
}

fn respond(stream: &mut TcpStream, status: &str, kind: &str, extra: &str, body: &[u8]) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\n\
         Content-Security-Policy: default-src 'none'; connect-src 'self'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src 'self' blob: data:\r\n{extra}\r\n",
        body.len());
    let mut out = head.into_bytes();
    out.extend_from_slice(body);
    stream.write_all(&out)
}

fn serve(mut stream: TcpStream, shared: &Shared) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    while let Some(line) = request(&mut stream, shared)? {
        let mut parts = line.split(' ');
        let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        if method != "GET" {
            return respond(&mut stream, "405 Method Not Allowed", "text/plain", "Connection: close\r\n", b"");
        }
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let Some(rest) = path.strip_prefix('/').and_then(|p| p.strip_prefix(shared.token.as_str())) else {
            // Ralentit celui qui chercherait le code au hasard.
            std::thread::sleep(Duration::from_millis(300));
            let m = "Adresse incomplète ou périmée : reprenez celle affichée dans Rythmeo.";
            return respond(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "Connection: close\r\n", m.as_bytes());
        };
        match rest {
            "" => respond(&mut stream, "302 Found", "text/plain", &format!("Location: /{}/\r\n", shared.token), b"")?,
            "/" => respond(&mut stream, "200 OK", "text/html; charset=utf-8", "", PAGE.as_bytes())?,
            "/time" => respond(&mut stream, "200 OK", "text/plain", "", format!("{:.3}", shared.now()).as_bytes())?,
            "/doc" => {
                let j = shared.state.lock().unwrap().doc_json.clone();
                respond(&mut stream, "200 OK", "application/json", "", j.as_bytes())?;
            }
            "/image" => {
                let after = query.strip_prefix("after=").and_then(|n| n.parse().ok()).unwrap_or(0);
                match picture(shared, after) {
                    Some((id, frame, jpeg)) => respond(&mut stream, "200 OK", "image/jpeg", &format!("X-Id: {id}\r\nX-Frame: {frame}\r\n"), &jpeg)?,
                    None => respond(&mut stream, "204 No Content", "text/plain", "", b"")?,
                }
            }
            "/events" => {
                shared.viewers.fetch_add(1, Relaxed);
                let r = events(&mut stream, shared);
                shared.viewers.fetch_sub(1, Relaxed);
                return r;
            }
            _ => respond(&mut stream, "404 Not Found", "text/plain", "", b"")?,
        }
    }
    Ok(())
}

/// Attend une image plus récente que `after`, au plus quelques secondes.
fn picture(shared: &Shared, after: u64) -> Option<(u64, i64, Arc<Vec<u8>>)> {
    let until = Instant::now() + Duration::from_secs(5);
    let mut s = shared.state.lock().unwrap();
    loop {
        if shared.stop.load(Relaxed) {
            return None;
        }
        match &s.picture {
            Some(p) if p.id != after => break,
            _ => {}
        }
        let left = until.checked_duration_since(Instant::now())?;
        s = shared.changed.wait_timeout(s, left.min(Duration::from_millis(500))).unwrap().0;
    }
    let p = s.picture.as_ref()?;
    let (id, frame, source) = (p.id, p.frame, p.source.clone());
    if let Some(j) = p.jpeg.clone() {
        return Some((id, frame, j));
    }
    // Compressé sans retenir l'application.
    drop(s);
    let jpeg = Arc::new(compress(&source)?);
    let mut s = shared.state.lock().unwrap();
    if let Some(p) = s.picture.as_mut().filter(|p| p.id == id) {
        p.jpeg = Some(jpeg.clone());
    }
    Some((id, frame, jpeg))
}

fn compress(f: &Frame) -> Option<Vec<u8>> {
    let (w, h) = (f.width as u32, f.height as u32);
    let full = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(w, h, &f.rgba)?;
    let rgb = if w > IMAGE_WIDTH {
        let small = image::imageops::thumbnail(&full, IMAGE_WIDTH, (h as u64 * IMAGE_WIDTH as u64 / w as u64).max(1) as u32);
        image::DynamicImage::ImageRgba8(small).to_rgb8()
    } else {
        image::RgbImage::from_fn(w, h, |x, y| {
            let p = full.get_pixel(x, y).0;
            image::Rgb([p[0], p[1], p[2]])
        })
    };
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 75).encode_image(&rgb).ok()?;
    Some(out)
}

/// Suite de nouvelles (Server-Sent Events) jusqu'au départ de la page.
fn events(stream: &mut TcpStream, shared: &Shared) -> std::io::Result<()> {
    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nX-Accel-Buffering: no\r\nConnection: close\r\n\r\nretry: 1000\n\n")?;
    let mut seen = 0;
    let mut sent = Instant::now();
    while !shared.stop.load(Relaxed) {
        let mut s = shared.state.lock().unwrap();
        // Un rappel régulier suffit tant que la page peut deviner la suite.
        while s.seq == seen && sent.elapsed() < Duration::from_millis(500) && !shared.stop.load(Relaxed) {
            s = shared.changed.wait_timeout(s, Duration::from_millis(250)).unwrap().0;
        }
        seen = s.seq;
        let m = json!({ "pos": s.pos, "speed": s.speed, "at": s.at, "doc": s.doc_rev, "video": s.has_video, "now": shared.now() });
        drop(s);
        stream.write_all(format!("data: {m}\n\n").as_bytes())?;
        sent = Instant::now();
        // Pendant une navigation rapide, seule la dernière position compte.
        std::thread::sleep(Duration::from_millis(12));
    }
    stream.write_all(b"event: end\ndata: {}\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rythmeo_core::SignKind;

    /// Sur la boucle locale seulement : aucun accès au réseau, aucune question du pare-feu.
    fn server(doc: &Document) -> Server {
        Server::with(TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap(), doc).unwrap()
    }

    fn get(s: &Server, request: &str) -> (String, Vec<u8>) {
        let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, s.port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
        c.write_all(format!("{request}\r\nHost: x\r\n\r\n").as_bytes()).unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..i]).to_string();
                let n: usize = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).map_or(0, |n| n.parse().unwrap());
                while buf.len() < i + 4 + n {
                    let k = c.read(&mut chunk).unwrap();
                    assert!(k > 0);
                    buf.extend_from_slice(&chunk[..k]);
                }
                return (head, buf[i + 4..i + 4 + n].to_vec());
            }
            let k = c.read(&mut chunk).unwrap();
            assert!(k > 0, "connexion fermée");
            buf.extend_from_slice(&chunk[..k]);
        }
    }

    fn doc() -> Document {
        let mut d = Document::new();
        let z = d.add_role("Zoé").unwrap();
        d.roles[0].image = Some("PHOTO".into());
        d.lines.push(rythmeo_core::Line {
            role: Some(z), track: 1, text: "Bonjour".into(),
            signs: vec![
                rythmeo_core::Sign { frame: 10, kind: SignKind::InOpen, anchor: None },
                rythmeo_core::Sign { frame: 40, kind: SignKind::OutOpen, anchor: Some(7) },
            ],
            ..Default::default()
        });
        d
    }

    #[test]
    fn only_the_right_address_opens_the_page() {
        let s = server(&doc());
        let t = s.shared.token.clone();
        assert_eq!(t.len(), 10);
        assert!(get(&s, &format!("GET /{t}/ HTTP/1.1")).0.starts_with("HTTP/1.1 200"));
        assert!(get(&s, &format!("GET /{t} HTTP/1.1")).0.contains(&format!("Location: /{t}/")));
        for bad in ["GET / HTTP/1.1", "GET /doc HTTP/1.1", "GET /aaaaaaaaaa/doc HTTP/1.1", "GET", "\u{1}"] {
            let (h, b) = get(&s, bad);
            assert!(h.starts_with("HTTP/1.1 404") || h.starts_with("HTTP/1.1 405"), "{bad} {h}");
            assert!(!String::from_utf8_lossy(&b).contains("Bonjour"));
        }
        for m in ["POST", "PUT", "DELETE"] {
            assert!(get(&s, &format!("{m} /{t}/doc HTTP/1.1")).0.starts_with("HTTP/1.1 405"), "lecture seule");
        }
        assert!(get(&s, &format!("GET /{t}/../../Cargo.toml HTTP/1.1")).0.starts_with("HTTP/1.1 404"));
    }

    #[test]
    fn document_is_sent_without_private_parts() {
        let mut d = doc();
        let mut s = server(&d);
        let path = format!("GET /{}/doc HTTP/1.1", s.shared.token);
        let v: serde_json::Value = serde_json::from_slice(&get(&s, &path).1).unwrap();
        assert_eq!(v["lines"][0]["s"], json!([["Bonjour", 10, 40]]));
        assert_eq!(v["roles"][0]["name"], "Zoé");
        assert!(!v.to_string().contains("PHOTO"));
        d.lines[0].text = "Bonsoir".into();
        std::thread::sleep(Duration::from_millis(200));
        s.publish(&d, 0.0, 0.0, false, None);
        assert!(String::from_utf8(get(&s, &path).1).unwrap().contains("Bonsoir"));
        assert_eq!(s.shared.state.lock().unwrap().doc_rev, 2);
    }

    #[test]
    fn only_surprises_are_announced() {
        let d = doc();
        let mut s = server(&d);
        let seq = |s: &Server| s.shared.state.lock().unwrap().seq;
        s.publish(&d, 100.0, 25.0, false, None);
        let n = seq(&s);
        std::thread::sleep(Duration::from_millis(40));
        let now = s.shared.now();
        let at = s.shared.state.lock().unwrap().at;
        s.publish(&d, 100.0 + (now - at) * 0.025, 25.0, false, None);
        assert_eq!(seq(&s), n, "la lecture suit son cours");
        s.publish(&d, 500.0, 25.0, false, None);
        assert_eq!(seq(&s), n + 1, "saut");
        s.publish(&d, 500.0, 0.0, false, None);
        assert_eq!(seq(&s), n + 2, "pause");
    }

    #[test]
    fn images_are_sent_once_each() {
        let d = doc();
        let mut s = server(&d);
        let t = s.shared.token.clone();
        let f = Arc::new(Frame { width: 1920, height: 1080, rgba: vec![200; 1920 * 1080 * 4] });
        s.publish(&d, 5.0, 0.0, true, Some((5, f.clone())));
        s.publish(&d, 5.0, 0.0, true, Some((5, f)));
        let (h, b) = get(&s, &format!("GET /{t}/image?after=0 HTTP/1.1"));
        assert!(h.contains("X-Id: 1") && h.contains("X-Frame: 5"), "{h}");
        let img = image::load_from_memory(&b).unwrap();
        assert_eq!((img.width(), img.height()), (960, 540));
        assert!(get(&s, &format!("GET /{t}/image?after=1 HTTP/1.1")).0.starts_with("HTTP/1.1 204"));
    }

    #[test]
    fn events_follow_playback_and_stop() {
        let d = doc();
        let mut s = server(&d);
        let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, s.port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        c.write_all(format!("GET /{}/events HTTP/1.1\r\n\r\n", s.shared.token).as_bytes()).unwrap();
        let mut got = String::new();
        let mut chunk = [0u8; 4096];
        let mut until = |what: &str, c: &mut TcpStream| {
            while !got.contains(what) {
                let n = c.read(&mut chunk).unwrap();
                assert!(n > 0, "fermé avant {what} : {got}");
                got.push_str(&String::from_utf8_lossy(&chunk[..n]));
            }
        };
        until("\"pos\":0.0", &mut c);
        assert_eq!(s.viewers(), 1);
        s.publish(&d, 321.5, 25.0, false, None);
        until("\"pos\":321.5", &mut c);
        let port = s.port;
        drop(s);
        until("event: end", &mut c);
        std::thread::sleep(Duration::from_millis(400));
        assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok(), "le port est rendu");
    }

    #[test]
    fn strangers_are_refused() {
        for (a, ok) in [("192.168.1.9:1", true), ("10.0.0.2:1", true), ("127.0.0.1:1", true), ("8.8.8.8:1", false), ("[::1]:1", false)] {
            assert_eq!(allowed(&a.parse().unwrap()), ok, "{a}");
        }
    }
}
