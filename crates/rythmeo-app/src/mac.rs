//! Ce que winit ne fait pas sur macOS : ouvrir un fichier depuis le Finder, et demander avant de quitter.

use block2::RcBlock;
use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
use objc2::{class, msg_send, sel};
use std::ffi::{c_char, CStr, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use eframe::egui::Context;

static FILES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static QUIT: AtomicBool = AtomicBool::new(false);
static UNSAVED: AtomicBool = AtomicBool::new(false);
static CONTEXT: OnceLock<Context> = OnceLock::new();

/// À appeler sur le fil principal, avant la boucle d'événements.
pub fn install() {
    unsafe {
        // Sans cela, maintenir une lettre ouvre le menu des accents au lieu de prolonger la réaction.
        let defaults: *mut AnyObject = msg_send![class!(NSUserDefaults), standardUserDefaults];
        let key = string(c"ApplePressAndHoldEnabled");
        let _: () = msg_send![defaults, setBool: Bool::NO, forKey: key];

        // Le délégué de winit n'existe pas encore, et le fichier à ouvrir arrive avant la fin du lancement.
        let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
        let name = string(c"NSApplicationWillFinishLaunchingNotification");
        let block = RcBlock::new(|_: *mut AnyObject| extend_delegate());
        // L'observateur, gardé par le centre, dure autant que le processus.
        let _: *mut AnyObject = msg_send![
            center,
            addObserverForName: name,
            object: null_mut::<AnyObject>(),
            queue: null_mut::<AnyObject>(),
            usingBlock: &*block
        ];
    }
}

/// Rafraîchit `ctx` quand macOS demande quelque chose.
pub fn attach(ctx: &Context) {
    let _ = CONTEXT.set(ctx.clone());
}

/// À chaque image : y a-t-il quelque chose à perdre en quittant ?
pub fn set_unsaved(v: bool) {
    UNSAVED.store(v, Relaxed);
}

/// Fichiers demandés par le Finder depuis le dernier appel.
pub fn take_files() -> Vec<PathBuf> {
    std::mem::take(&mut *FILES.lock().unwrap())
}

pub fn take_quit() -> bool {
    QUIT.swap(false, Relaxed)
}

fn wake() {
    if let Some(c) = CONTEXT.get() {
        c.request_repaint();
    }
}

unsafe fn string(s: &CStr) -> *mut AnyObject {
    unsafe { msg_send![class!(NSString), stringWithUTF8String: s.as_ptr()] }
}

/// Ajoute au délégué de winit les deux méthodes qu'il n'a pas.
fn extend_delegate() {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let delegate: *mut AnyObject = msg_send![app, delegate];
        if delegate.is_null() {
            return;
        }
        let class = (*delegate).class() as *const AnyClass as *mut AnyClass;
        let open: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject) = open_urls;
        let quit: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize = should_terminate;
        class_addMethod(class, sel!(application:openURLs:), std::mem::transmute(open), c"v@:@@".as_ptr());
        class_addMethod(class, sel!(applicationShouldTerminate:), std::mem::transmute(quit), c"Q@:@".as_ptr());
        // AppKit retient ce que sait faire le délégué au moment où il le reçoit.
        let _: () = msg_send![app, setDelegate: null_mut::<AnyObject>()];
        let _: () = msg_send![app, setDelegate: delegate];
    }
}

unsafe extern "C-unwind" fn open_urls(_: *mut AnyObject, _: Sel, _: *mut AnyObject, urls: *mut AnyObject) {
    let mut files = FILES.lock().unwrap();
    unsafe {
        let n: usize = msg_send![urls, count];
        for i in 0..n {
            let url: *mut AnyObject = msg_send![urls, objectAtIndex: i];
            let is_file: Bool = msg_send![url, isFileURL];
            if is_file.as_bool() {
                let p: *const c_char = msg_send![url, fileSystemRepresentation];
                if !p.is_null() {
                    files.push(PathBuf::from(OsStr::from_bytes(CStr::from_ptr(p).to_bytes())));
                }
            }
        }
    }
    drop(files);
    wake();
}

/// Menu Quitter, ⌘Q, Dock, fermeture de session : rien n'est perdu sans l'avoir demandé.
unsafe extern "C-unwind" fn should_terminate(_: *mut AnyObject, _: Sel, _: *mut AnyObject) -> usize {
    const CANCEL: usize = 0;
    const NOW: usize = 1;
    // Boîte de dialogue ouverte : winit est au milieu d'un événement, et ne supporterait pas d'être arrêté.
    let modal: *mut AnyObject = unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        msg_send![app, modalWindow]
    };
    if !modal.is_null() {
        return CANCEL;
    }
    if !UNSAVED.load(Relaxed) {
        return NOW;
    }
    QUIT.store(true, Relaxed);
    wake();
    CANCEL
}
