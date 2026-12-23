//! Ce que Windows, macOS et Linux offrent déjà : réglages d'accessibilité, correcteur, voix, écran allumé.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Réglages de l'ordinateur ; `dark` est absent quand egui le connaît déjà.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prefs {
    pub dark: Option<bool>,
    pub contrast: bool,
    /// Animations réduites.
    pub still: bool,
    /// Agrandissement du texte, 1 au départ.
    pub text: f32,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { dark: None, contrast: false, still: false, text: 1.0 }
    }
}

pub fn prefs() -> Prefs {
    if cfg!(test) { Prefs::default() } else { imp::prefs() }
}

/// Garde l'écran allumé, ou le rend à l'ordinateur.
pub fn awake(on: bool) {
    if !cfg!(test) {
        imp::awake(on);
    }
}

/// Ajoute un projet aux documents récents du système.
pub fn remember(p: &Path) {
    if !cfg!(test) {
        imp::remember(p);
    }
}

/// Montre un fichier dans l'Explorateur, le Finder ou le gestionnaire de fichiers.
pub fn reveal(p: &Path) {
    if !cfg!(test) {
        imp::reveal(p);
    }
}

pub const FILES: &str = if cfg!(windows) { "l'Explorateur" } else if cfg!(target_os = "macos") { "le Finder" } else { "son dossier" };

// ---- Correcteur -------------------------------------------------------------

/// Mot inconnu, en caractères.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Miss {
    pub from: usize,
    pub to: usize,
}

enum Ask {
    Check(String),
    Fixes(String),
    Learn(String),
}

enum Told {
    /// Aucun dictionnaire pour cette langue.
    Missing,
    Checked(String, Vec<Miss>),
    Fixes(String, Vec<String>),
}

fn answer(c: &mut imp::Checker, a: Ask) -> Option<Told> {
    match a {
        Ask::Check(t) => {
            let v = c.check(&t);
            Some(Told::Checked(t, v))
        }
        Ask::Fixes(w) => {
            let v = c.fixes(&w);
            Some(Told::Fixes(w, v))
        }
        Ask::Learn(w) => {
            c.learn(&w);
            None
        }
    }
}

/// Le correcteur du système. macOS ne l'offre qu'au fil principal ; ailleurs il travaille à part.
#[derive(Default)]
pub struct Speller {
    lang: String,
    pub missing: bool,
    /// Réponses attendues.
    pub waiting: usize,
    checked: HashMap<String, Option<Arc<Vec<Miss>>>>,
    fixes: HashMap<String, Option<Vec<String>>>,
    link: Option<(Sender<Ask>, Receiver<Told>)>,
    #[cfg(target_os = "macos")]
    here: Option<imp::Checker>,
}

impl Speller {
    pub fn set_lang(&mut self, lang: &str) {
        if self.lang != lang {
            *self = Speller { lang: lang.into(), ..Default::default() };
        }
    }

    #[cfg(target_os = "macos")]
    fn ask(&mut self, a: Ask) {
        if self.here.is_none() && !self.missing {
            self.here = imp::Checker::open(&self.lang);
            self.missing = self.here.is_none();
        }
        // Pas encore prêt : la question est oubliée ici, et reposée à la prochaine image.
        if let (Some(c), Ask::Check(t)) = (&mut self.here, &a) {
            if !c.ready() {
                self.checked.remove(t);
                self.waiting = 1;
                return;
            }
            self.waiting = 1;
        }
        if let Some(t) = self.here.as_mut().and_then(|c| answer(c, a)) {
            self.hear(t);
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn ask(&mut self, a: Ask) {
        let lang = self.lang.clone();
        let (tx, _) = self.link.get_or_insert_with(|| {
            let (tx, asks) = channel::<Ask>();
            let (tell, rx) = channel();
            std::thread::spawn(move || {
                let Some(mut c) = imp::Checker::open(&lang) else {
                    let _ = tell.send(Told::Missing);
                    return;
                };
                for a in asks {
                    if answer(&mut c, a).is_some_and(|t| tell.send(t).is_err()) {
                        return;
                    }
                }
            });
            (tx, rx)
        });
        let _ = tx.send(a);
    }

    fn hear(&mut self, t: Told) {
        self.waiting = self.waiting.saturating_sub(1);
        match t {
            Told::Missing => (self.missing, self.waiting) = (true, 0),
            Told::Checked(t, v) => {
                self.checked.insert(t, Some(Arc::new(v)));
            }
            Told::Fixes(w, v) => {
                self.fixes.insert(w, Some(v));
            }
        }
    }

    fn poll(&mut self) {
        let told: Vec<Told> = self.link.iter().flat_map(|l| l.1.try_iter()).collect();
        told.into_iter().for_each(|t| self.hear(t));
    }

    /// Mots inconnus de `text`, dès que le système a répondu.
    pub fn check(&mut self, text: &str) -> Option<Arc<Vec<Miss>>> {
        self.poll();
        if self.missing || text.trim().is_empty() {
            return None;
        }
        if !self.checked.contains_key(text) {
            // shortcut: oublie tout au-delà de 20 000 textes, à revoir si un projet en a davantage
            if self.checked.len() > 20_000 {
                self.checked.clear();
            }
            self.checked.insert(text.into(), None);
            self.waiting += 1;
            self.ask(Ask::Check(text.into()));
        }
        self.checked.get(text).cloned().flatten()
    }

    /// Attend les réponses pour tous ces textes, au plus `limit`. Faux s'il en manque.
    pub fn wait(&mut self, texts: &[String], limit: Duration) -> bool {
        let t = Instant::now();
        texts.iter().for_each(|x| {
            self.check(x);
        });
        while !self.missing && t.elapsed() < limit {
            if texts.iter().all(|x| x.trim().is_empty() || self.check(x).is_some()) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    /// Corrections proposées, dès qu'elles sont connues.
    pub fn fixes(&mut self, word: &str) -> Option<Vec<String>> {
        self.poll();
        if !self.fixes.contains_key(word) {
            self.fixes.insert(word.into(), None);
            self.waiting += 1;
            self.ask(Ask::Fixes(word.into()));
        }
        self.fixes.get(word).cloned().flatten()
    }

    /// Ajoute le mot au dictionnaire personnel du système.
    pub fn learn(&mut self, word: &str) {
        self.checked.clear();
        self.ask(Ask::Learn(word.into()));
    }
}

/// Position en caractères d'une position en UTF-16, l'unité de Windows et de macOS.
#[cfg(any(test, windows, target_os = "macos"))]
fn char_at(text: &str, utf16: usize) -> usize {
    let mut n = 0;
    text.chars().take_while(|c| {
        n += c.len_utf16();
        n <= utf16
    }).count()
}

/// Mots signalés par `hunspell -a`, retrouvés dans l'ordre du texte.
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
fn ispell_misses(text: &str, answer: &[String]) -> Vec<Miss> {
    let mut at = 0;
    answer.iter().filter(|l| l.starts_with(['&', '#'])).filter_map(|l| {
        let word = l.split(' ').nth(1)?;
        let b = at + text[at..].find(word)?;
        at = b + word.len();
        let from = text[..b].chars().count();
        Some(Miss { from, to: from + word.chars().count() })
    }).collect()
}

#[cfg(any(test, not(any(windows, target_os = "macos"))))]
fn ispell_fixes(answer: &[String]) -> Vec<String> {
    answer.iter().find(|l| l.starts_with('&')).and_then(|l| l.split_once(": ")).map(|(_, f)| f.split(", ").map(str::to_string).collect()).unwrap_or_default()
}

/// Première voix de `say -v ?` pour une langue : « Thomas              fr_FR    # Bonjour… ».
#[cfg(any(test, target_os = "macos"))]
fn voice_for(list: &str, lang: &str) -> Option<String> {
    let lang = lang.replace('-', "_");
    let rows: Vec<(&str, &str)> = list.lines().filter_map(|l| l.split('#').next()?.trim_end().rsplit_once(' ')).map(|(n, l)| (n.trim(), l)).collect();
    let own = |exact: bool| rows.iter().find(|(_, l)| if exact { *l == lang } else { l.split('_').next() == lang.split('_').next() });
    own(true).or_else(|| own(false)).map(|r| r.0.to_string())
}

// ---- Voix -------------------------------------------------------------------

/// Lecture à voix haute par la voix du système.
#[derive(Default)]
pub struct Voice {
    link: Option<Sender<Option<(String, String)>>>,
    failed: Arc<Mutex<Option<String>>>,
    /// Demandes traitées, et dernière demande en attente : (son rang, quand).
    done: Arc<AtomicUsize>,
    sent: usize,
    since: Option<Instant>,
    /// Sortie son choisie dans Rythmeo ; Windows seulement, ailleurs la voix prend celle de l'ordinateur.
    pub output: Option<String>,
    /// Dernier texte demandé.
    pub last: String,
}

impl Voice {
    pub fn say(&mut self, text: &str, lang: &str, output: Option<&str>) {
        if self.output.as_deref() != output {
            self.hush();
            (self.link, self.output) = (None, output.map(Into::into));
        }
        self.last = text.into();
        self.send(Some((text.into(), lang.into())));
    }

    pub fn hush(&mut self) {
        if !self.last.is_empty() {
            self.last.clear();
            self.send(None);
        }
    }

    fn send(&mut self, m: Option<(String, String)>) {
        if cfg!(test) {
            return;
        }
        let (failed, answered, output) = (self.failed.clone(), self.done.clone(), self.output.clone());
        // À part : une carte son bloquée ne doit pas figer la fenêtre.
        let tx = self.link.get_or_insert_with(|| {
            let (tx, rx) = channel::<Option<(String, String)>>();
            std::thread::spawn(move || {
                let mut mouth: Option<imp::Mouth> = None;
                let mut last = String::new();
                for m in rx {
                    let speaking = mouth.as_mut().is_some_and(|v| v.speaking());
                    let done = match (&mut mouth, m) {
                        (None, None) => Ok(()),
                        (Some(v), None) => {
                            v.hush();
                            Ok(())
                        }
                        // Le même texte redemandé pendant qu'il est lu : on se tait.
                        (Some(v), Some((t, _))) if speaking && t == last => {
                            v.hush();
                            Ok(())
                        }
                        (_, Some((t, l))) => (|| {
                            if mouth.is_none() {
                                mouth = Some(imp::Mouth::open(output.as_deref())?);
                            }
                            last = t;
                            mouth.as_mut().unwrap().say(&last, &l)
                        })(),
                    };
                    if let Err(e) = done {
                        *failed.lock().unwrap() = Some(e);
                    }
                    answered.fetch_add(1, Relaxed);
                }
            });
            tx
        });
        let _ = tx.send(m);
        self.sent += 1;
        self.since.get_or_insert_with(Instant::now);
    }

    /// Ce qui a empêché de parler, une seule fois.
    pub fn error(&mut self) -> Option<String> {
        if self.done.load(Relaxed) >= self.sent {
            self.since = None;
        } else if self.since.is_some_and(|t| t.elapsed() > Duration::from_secs(5)) {
            // Le fil bloqué est abandonné ; la prochaine demande repart à neuf.
            *self = Voice { output: self.output.take(), ..Default::default() };
            return Some("La voix ne répond pas : la sortie son semble bloquée. Relancez-la, ou choisissez-en une autre dans Édition, Préférences.".into());
        }
        self.failed.lock().unwrap().take()
    }
}

#[cfg(windows)]
mod imp {
    use super::{char_at, Miss, Prefs};
    use std::os::windows::{ffi::OsStrExt, process::CommandExt};
    use std::path::Path;
    use windows::core::{HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::S_OK;
    use windows::Win32::Globalization::{ISpellChecker, ISpellCheckerFactory, LocaleNameToLCID, ResolveLocaleName, SpellCheckerFactory};
    use windows::Win32::Graphics::Gdi::{GetSysColor, COLOR_WINDOW};
    use windows::Win32::Media::Speech::{ISpObjectToken, ISpObjectTokenCategory, ISpVoice, SpObjectTokenCategory, SPCAT_AUDIOOUT, SpVoice, SPF_ASYNC, SPF_IS_XML, SPF_PURGEBEFORESPEAK, SPRS_DONE, SPVOICESTATUS};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED};
    use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::Shell::{SHAddToRecentDocs, SHARD_PATHW};
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST};

    pub fn prefs() -> Prefs {
        let mut p = Prefs::default();
        unsafe {
            let size = size_of::<HIGHCONTRASTW>() as u32;
            let mut h = HIGHCONTRASTW { cbSize: size, ..Default::default() };
            if SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, Some(&mut h as *mut _ as _), Default::default()).is_ok() {
                p.contrast = h.dwFlags.contains(HCF_HIGHCONTRASTON);
            }
            let mut moves = 1i32;
            if SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut moves as *mut _ as _), Default::default()).is_ok() {
                p.still = moves == 0;
            }
            if p.contrast {
                // Un thème de contraste a son propre fond, quel que soit le mode clair ou sombre.
                let c = GetSysColor(COLOR_WINDOW);
                p.dark = Some((c & 255) + (c >> 8 & 255) + (c >> 16 & 255) < 384);
            }
        }
        let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\Accessibility");
        if let Ok(n) = key.and_then(|k| k.get_value::<u32, _>("TextScaleFactor")) {
            p.text = (n as f32 / 100.0).clamp(1.0, 2.25);
        }
        p
    }

    pub fn awake(on: bool) {
        unsafe { SetThreadExecutionState(if on { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS }) };
    }

    pub fn remember(p: &Path) {
        let w: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
        unsafe { SHAddToRecentDocs(SHARD_PATHW.0 as u32, Some(w.as_ptr() as _)) };
    }

    pub fn reveal(p: &Path) {
        // Un nom de fichier Windows ne contient jamais de guillemet.
        let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
    }

    /// Nom complet d'une langue : « fr » devient « fr-FR ».
    fn full(lang: &str) -> HSTRING {
        let mut b = [0u16; 85];
        let n = unsafe { ResolveLocaleName(&HSTRING::from(lang), Some(&mut b)) };
        if n > 1 { HSTRING::from_wide(&b[..n as usize - 1]) } else { lang.into() }
    }

    pub struct Checker(ISpellChecker);

    impl Checker {
        pub fn open(lang: &str) -> Option<Self> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let f: ISpellCheckerFactory = CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_ALL).ok()?;
                let lang = full(lang);
                f.IsSupported(&lang).ok()?.as_bool().then(|| f.CreateSpellChecker(&lang).ok()).flatten().map(Checker)
            }
        }

        pub fn check(&mut self, text: &str) -> Vec<Miss> {
            let mut v = Vec::new();
            unsafe {
                let Ok(errors) = self.0.Check(&HSTRING::from(text)) else { return v };
                let mut e = None;
                while errors.Next(&mut e) == S_OK {
                    let Some(e) = e.take() else { break };
                    if let (Ok(a), Ok(n)) = (e.StartIndex(), e.Length()) {
                        v.push(Miss { from: char_at(text, a as usize), to: char_at(text, (a + n) as usize) });
                    }
                }
            }
            v
        }

        pub fn fixes(&mut self, word: &str) -> Vec<String> {
            let mut v = Vec::new();
            unsafe {
                let Ok(list) = self.0.Suggest(&HSTRING::from(word)) else { return v };
                let mut s = [PWSTR::null()];
                while list.Next(&mut s, None) == S_OK && !s[0].is_null() {
                    v.extend(s[0].to_string());
                    CoTaskMemFree(Some(s[0].0 as _));
                    s[0] = PWSTR::null();
                }
            }
            v
        }

        pub fn learn(&mut self, word: &str) {
            let _ = unsafe { self.0.Add(&HSTRING::from(word)) };
        }
    }

    /// Sortie son de ce nom, telle que la voix la connaît.
    fn sound(name: &str) -> Option<ISpObjectToken> {
        unsafe {
            let c: ISpObjectTokenCategory = CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL).ok()?;
            c.SetId(SPCAT_AUDIOOUT, false).ok()?;
            let list = c.EnumTokens(PCWSTR::null(), PCWSTR::null()).ok()?;
            let mut t = None;
            while list.Next(1, &mut t, None).is_ok() {
                let t = t.take()?;
                let s = t.GetStringValue(PCWSTR::null()).ok()?;
                let found = s.to_string().is_ok_and(|s| s == name);
                CoTaskMemFree(Some(s.0 as _));
                if found {
                    return Some(t);
                }
            }
            None
        }
    }

    pub struct Mouth(ISpVoice);

    impl Mouth {
        pub fn open(output: Option<&str>) -> Result<Self, String> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let v: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL).map_err(|e| format!("La voix de Windows n'est pas disponible : {}", e.message()))?;
                if let Some(t) = output.and_then(sound) {
                    let _ = v.SetOutput(&t, true);
                }
                Ok(Mouth(v))
            }
        }

        pub fn say(&mut self, text: &str, lang: &str) -> Result<(), String> {
            let id = unsafe { LocaleNameToLCID(&full(lang), 0) };
            let text = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            // Sans voix dans cette langue, celle de l'ordinateur lit quand même.
            let xml = HSTRING::from(format!("<voice optional=\"Language={id:X}\">{text}</voice>"));
            let flags = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0 | SPF_IS_XML.0) as u32;
            unsafe { self.0.Speak(&xml, flags, None) }.map_err(|e| format!("La voix de Windows n'a pas pu lire : {}", e.message()))
        }

        pub fn speaking(&self) -> bool {
            let mut s = SPVOICESTATUS::default();
            unsafe { self.0.GetStatus(&mut s, std::ptr::null_mut()) }.is_ok() && s.dwRunningState != SPRS_DONE.0 as u32
        }

        #[cfg(test)]
        pub fn mute(&self) {
            unsafe { self.0.SetVolume(0) }.unwrap();
        }

        pub fn hush(&mut self) {
            let _ = unsafe { self.0.Speak(PCWSTR::null(), (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32, None) };
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{char_at, voice_for, Miss, Prefs};
    use objc2::encode::{Encode, Encoding, RefEncode};
    use objc2::rc::autoreleasepool;
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};
    use std::ffi::{c_char, CStr, CString};
    use std::io::Write;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicPtr, Ordering::Relaxed};
    use std::time::{Duration, Instant};

    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Range {
        at: usize,
        len: usize,
    }

    // La forme de NSRange.
    unsafe impl Encode for Range {
        const ENCODING: Encoding = Encoding::Struct("_NSRange", &[usize::ENCODING, usize::ENCODING]);
    }
    unsafe impl RefEncode for Range {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }

    fn string(s: &str) -> *mut AnyObject {
        let c = CString::new(s.replace('\0', "")).unwrap_or_default();
        unsafe { msg_send![class!(NSString), stringWithUTF8String: c.as_ptr()] }
    }

    fn text(s: *mut AnyObject) -> String {
        let p: *const c_char = if s.is_null() { std::ptr::null() } else { unsafe { msg_send![s, UTF8String] } };
        if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
    }

    pub fn prefs() -> Prefs {
        autoreleasepool(|_| unsafe {
            let w: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            let contrast: Bool = msg_send![w, accessibilityDisplayShouldIncreaseContrast];
            let still: Bool = msg_send![w, accessibilityDisplayShouldReduceMotion];
            Prefs { contrast: contrast.as_bool(), still: still.as_bool(), ..Default::default() }
        })
    }

    pub fn awake(on: bool) {
        static ACTIVITY: AtomicPtr<AnyObject> = AtomicPtr::new(null_mut());
        // Lecture demandée par l'utilisateur, écran allumé.
        const OPTIONS: u64 = 0x00FF_FFFF | 1 << 40;
        autoreleasepool(|_| unsafe {
            let info: *mut AnyObject = msg_send![class!(NSProcessInfo), processInfo];
            let old = ACTIVITY.swap(null_mut(), Relaxed);
            if !old.is_null() {
                let _: () = msg_send![info, endActivity: old];
                let _: () = msg_send![old, release];
            }
            if on {
                let a: *mut AnyObject = msg_send![info, beginActivityWithOptions: OPTIONS, reason: string("Lecture du film")];
                let a: *mut AnyObject = msg_send![a, retain];
                ACTIVITY.store(a, Relaxed);
            }
        })
    }

    pub fn remember(p: &Path) {
        autoreleasepool(|_| unsafe {
            let url: *mut AnyObject = msg_send![class!(NSURL), fileURLWithPath: string(&p.to_string_lossy())];
            let c: *mut AnyObject = msg_send![class!(NSDocumentController), sharedDocumentController];
            let _: () = msg_send![c, noteNewRecentDocumentURL: url];
        })
    }

    pub fn reveal(p: &Path) {
        let _ = Command::new("/usr/bin/open").arg("-R").arg(p).spawn();
    }

    /// Fil principal seulement. Langue, et ouverture tant que le système n'a signalé aucune faute.
    pub struct Checker(String, Option<Instant>);

    impl Checker {
        fn shared() -> *mut AnyObject {
            unsafe { msg_send![class!(NSSpellChecker), sharedSpellChecker] }
        }

        pub fn open(lang: &str) -> Option<Self> {
            autoreleasepool(|_| unsafe {
                let langs: *mut AnyObject = msg_send![Self::shared(), availableLanguages];
                let n: usize = msg_send![langs, count];
                let all: Vec<String> = (0..n).map(|i| {
                    let s: *mut AnyObject = msg_send![langs, objectAtIndex: i];
                    text(s)
                }).collect();
                let want = lang.replace('-', "_");
                let root = want.split('_').next().unwrap_or_default().to_string();
                all.iter().find(|l| **l == want).or_else(|| all.iter().find(|l| l.split('_').next() == Some(&root))).cloned().map(|l| Checker(l, Some(Instant::now())))
            })
        }

        /// Au premier appel, le service de macOS peut démarrer encore et ne rien trouver à redire à rien.
        pub fn ready(&mut self) -> bool {
            // Au bout de dix secondes, on se contente de ses réponses.
            if self.1.is_some_and(|t| t.elapsed() > Duration::from_secs(10) || !self.check("xqzwkj").is_empty()) {
                self.1 = None;
            }
            self.1.is_none()
        }

        pub fn check(&mut self, t: &str) -> Vec<Miss> {
            autoreleasepool(|_| unsafe {
                let (s, lang) = (string(t), string(&self.0));
                let (mut v, mut at) = (Vec::new(), 0usize);
                let end = t.encode_utf16().count();
                while at < end {
                    let r: Range = msg_send![Self::shared(), checkSpellingOfString: s, startingAt: at as isize, language: lang,
                        wrap: Bool::NO, inSpellDocumentWithTag: 0isize, wordCount: null_mut::<isize>()];
                    if r.len == 0 || r.at >= end {
                        break;
                    }
                    v.push(Miss { from: char_at(t, r.at), to: char_at(t, r.at + r.len) });
                    at = r.at + r.len;
                }
                v
            })
        }

        pub fn fixes(&mut self, word: &str) -> Vec<String> {
            autoreleasepool(|_| unsafe {
                let r = Range { at: 0, len: word.encode_utf16().count() };
                let list: *mut AnyObject = msg_send![Self::shared(), guessesForWordRange: r, inString: string(word), language: string(&self.0), inSpellDocumentWithTag: 0isize];
                if list.is_null() {
                    return Vec::new();
                }
                let n: usize = msg_send![list, count];
                (0..n).map(|i| {
                    let s: *mut AnyObject = msg_send![list, objectAtIndex: i];
                    text(s)
                }).collect()
            })
        }

        pub fn learn(&mut self, word: &str) {
            autoreleasepool(|_| unsafe {
                let _: () = msg_send![Self::shared(), learnWord: string(word)];
            })
        }
    }

    pub struct Mouth {
        voices: String,
        now: Option<Child>,
    }

    impl Mouth {
        pub fn open(_: Option<&str>) -> Result<Self, String> {
            let out = Command::new("/usr/bin/say").args(["-v", "?"]).output().map_err(|e| format!("La voix de macOS n'est pas disponible : {e}"))?;
            Ok(Mouth { voices: String::from_utf8_lossy(&out.stdout).into_owned(), now: None })
        }

        pub fn say(&mut self, t: &str, lang: &str) -> Result<(), String> {
            self.hush();
            let mut c = Command::new("/usr/bin/say");
            if let Some(v) = voice_for(&self.voices, lang) {
                c.args(["-v", &v]);
            }
            let mut child = c.args(["-f", "-"]).stdin(Stdio::piped()).spawn().map_err(|e| format!("La voix de macOS n'a pas pu lire : {e}"))?;
            if let Some(mut i) = child.stdin.take() {
                let _ = i.write_all(t.as_bytes());
            }
            self.now = Some(child);
            Ok(())
        }

        pub fn speaking(&mut self) -> bool {
            self.now.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)))
        }

        pub fn hush(&mut self) {
            if let Some(mut c) = self.now.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use super::{ispell_fixes, ispell_misses, Miss, Prefs};
    use std::io::{BufRead, BufReader, Write};
    use std::path::Path;
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
    use std::sync::mpsc::{channel, Sender};
    use std::sync::{Mutex, Once, OnceLock};
    use std::time::Duration;
    use zbus::blocking::Connection;
    use zbus::zvariant::OwnedValue;

    fn setting(c: &Connection, space: &str, key: &str) -> Option<OwnedValue> {
        let m = c.call_method(Some("org.freedesktop.portal.Desktop"), "/org/freedesktop/portal/desktop", Some("org.freedesktop.portal.Settings"), "ReadOne", &(space, key)).ok()?;
        m.body().deserialize::<OwnedValue>().ok()
    }

    /// Relus à part : le bus de la session peut tarder à répondre.
    pub fn prefs() -> Prefs {
        static NOW: Mutex<Option<Prefs>> = Mutex::new(None);
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            std::thread::spawn(|| {
                let Ok(c) = Connection::session() else { return };
                const LOOK: &str = "org.freedesktop.appearance";
                loop {
                    let number = |k| setting(&c, LOOK, k).and_then(|v| u32::try_from(v).ok());
                    let moves = setting(&c, "org.gnome.desktop.interface", "enable-animations").and_then(|v| bool::try_from(v).ok());
                    let text = setting(&c, "org.gnome.desktop.interface", "text-scaling-factor").and_then(|v| f64::try_from(v).ok());
                    *NOW.lock().unwrap() = Some(Prefs {
                        dark: number("color-scheme").filter(|n| *n > 0).map(|n| n == 1),
                        contrast: number("contrast") == Some(1),
                        still: number("reduced-motion") == Some(1) || moves == Some(false),
                        text: text.map_or(1.0, |t| (t as f32).clamp(1.0, 2.25)),
                    });
                    std::thread::sleep(Duration::from_secs(5));
                }
            });
        });
        NOW.lock().unwrap().unwrap_or_default()
    }

    pub fn awake(on: bool) {
        static LINK: OnceLock<Sender<bool>> = OnceLock::new();
        let tx = LINK.get_or_init(|| {
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                // La demande tombe avec la connexion : elle reste donc ouverte.
                let Ok(c) = Connection::session() else { return };
                const NAME: &str = "org.freedesktop.ScreenSaver";
                let mut cookie: Option<u32> = None;
                for on in rx {
                    if let Some(k) = cookie.take() {
                        let _ = c.call_method(Some(NAME), "/org/freedesktop/ScreenSaver", Some(NAME), "UnInhibit", &(k,));
                    }
                    if on {
                        cookie = c.call_method(Some(NAME), "/org/freedesktop/ScreenSaver", Some(NAME), "Inhibit", &("Rythmeo", "Lecture du film")).ok()
                            .and_then(|m| m.body().deserialize().ok());
                    }
                }
            });
            tx
        });
        let _ = tx.send(on);
    }

    pub fn remember(_: &Path) {}

    pub fn reveal(p: &Path) {
        let _ = open::that(p.parent().unwrap_or(p));
    }

    pub struct Checker {
        child: Child,
        ask: ChildStdin,
        told: BufReader<ChildStdout>,
    }

    impl Checker {
        pub fn open(lang: &str) -> Option<Self> {
            let l = lang.replace('-', "_");
            let country = match l.as_str() { "en" => "en_US".into(), "pt" => "pt_PT".into(), x => format!("{x}_{}", x.to_uppercase()) };
            let names = if l.contains('_') { vec![l.clone(), l.split('_').next()?.into()] } else { vec![country, l] };
            names.iter().find_map(|n| {
                let mut child = Command::new("hunspell").args(["-a", "-i", "utf-8", "-d", n]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
                let mut c = Checker { ask: child.stdin.take()?, told: BufReader::new(child.stdout.take()?), child };
                // Se présente d'abord ; sans dictionnaire, s'arrête sans rien dire.
                let mut hello = String::new();
                (c.told.read_line(&mut hello).is_ok_and(|n| n > 0)).then_some(c)
            })
        }

        fn line(&mut self, text: &str) -> Vec<String> {
            let mut v = Vec::new();
            if writeln!(self.ask, "^{}", text.replace(['\n', '\r'], " ")).and_then(|_| self.ask.flush()).is_err() {
                return v;
            }
            loop {
                let mut l = String::new();
                match self.told.read_line(&mut l) {
                    Ok(n) if n > 0 && !l.trim().is_empty() => v.push(l.trim_end().to_string()),
                    _ => return v,
                }
            }
        }

        pub fn check(&mut self, text: &str) -> Vec<Miss> {
            let a = self.line(text);
            ispell_misses(text, &a)
        }

        pub fn fixes(&mut self, word: &str) -> Vec<String> {
            ispell_fixes(&self.line(word))
        }

        pub fn learn(&mut self, word: &str) {
            let _ = writeln!(self.ask, "*{word}\n#").and_then(|_| self.ask.flush());
        }
    }

    impl Drop for Checker {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    pub struct Mouth(Option<Child>);

    impl Mouth {
        pub fn open(_: Option<&str>) -> Result<Self, String> {
            Ok(Mouth(None))
        }

        pub fn say(&mut self, t: &str, lang: &str) -> Result<(), String> {
            self.hush();
            let lang = lang.split(['-', '_']).next().unwrap_or("fr");
            self.0 = Some(Command::new("spd-say").args(["-w", "-l", lang, "--", t]).spawn().map_err(|_| match std::env::var_os("FLATPAK_ID") {
                Some(_) => "La lecture à voix haute n'existe pas dans la version Flatpak.",
                None => "La lecture à voix haute demande « speech-dispatcher », absent de cet ordinateur.",
            })?);
            Ok(())
        }

        pub fn speaking(&mut self) -> bool {
            self.0.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)))
        }

        pub fn hush(&mut self) {
            if let Some(mut c) = self.0.take() {
                let _ = c.kill();
                let _ = c.wait();
                let _ = Command::new("spd-say").arg("-C").status();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read() {
        let a: Vec<String> = ["*", "& bonjou 3 0: bonjour, bijou, bonjours", "*", "# xqz 20"].map(String::from).to_vec();
        let t = "Été : bonjou à xqz";
        assert_eq!(ispell_misses(t, &a), [Miss { from: 6, to: 12 }, Miss { from: 15, to: 18 }]);
        assert_eq!(ispell_fixes(&a), ["bonjour", "bijou", "bonjours"]);
        assert_eq!(char_at("a🎬b", 3), 2);
        let v = "Amélie              fr_CA    # Bonjour\nThomas              fr_FR    # Bonjour\nEddy (Anglais (É.-U.)) en_US    # Hello";
        assert_eq!(voice_for(v, "fr-FR").as_deref(), Some("Thomas"));
        assert_eq!(voice_for(v, "fr").as_deref(), Some("Amélie"));
        assert_eq!(voice_for(v, "en").as_deref(), Some("Eddy (Anglais (É.-U.))"));
        assert_eq!(voice_for(v, "de"), None);
    }

    /// La vraie voix de Windows, volume à zéro : elle parle, puis se tait.
    #[cfg(windows)]
    #[test]
    fn the_windows_voice_speaks_and_stops() {
        let Ok(mut m) = imp::Mouth::open(std::env::var("RYTHMEO_SORTIE").ok().as_deref()) else { return eprintln!("pas de voix") };
        m.mute();
        if let Err(e) = m.say("Une phrase assez longue pour être interrompue, avec <des signes> & d'autres.", "fr") {
            return eprintln!("{e}");
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(m.speaking());
        m.hush();
        std::thread::sleep(Duration::from_millis(500));
        assert!(!m.speaking());
    }

    /// Le vrai correcteur du système, s'il a le français.
    #[test]
    fn the_system_checks_french() {
        let mut s = Speller::default();
        s.set_lang("fr");
        let t = "Il a mangé des bananess hier.".to_string();
        if !s.wait(std::slice::from_ref(&t), Duration::from_secs(20)) {
            assert!(s.missing, "ni réponse ni refus");
            return eprintln!("pas de dictionnaire français");
        }
        assert_eq!(*s.check(&t).unwrap(), [Miss { from: 15, to: 23 }]);
        let now = Instant::now();
        while s.fixes("bananess").is_none() && now.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(s.fixes("bananess").unwrap().contains(&"bananes".to_string()));
    }
}
