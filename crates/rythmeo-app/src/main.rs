#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
#[cfg(windows)]
mod association;
mod command;
mod ddd;
mod dialogs;
mod files;
mod icon;
mod sync;
#[cfg(target_os = "macos")]
mod mac;
mod monitors;
mod movie;
mod native;
mod package;
mod prefs;
mod rec;
mod remote;
mod rythmo;
mod settings;
mod transport;
mod typing;
mod updates;
#[cfg(test)]
mod ui_tests;
mod views;

fn main() -> eframe::Result {
    #[cfg(windows)]
    if let Some(code) = std::env::args_os().nth(1).and_then(|a| association_command(&a)) {
        std::process::exit(code);
    }
    files::init_clock();
    settings::migrate();
    let file = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            // Relie la fenêtre à son icône et à son nom dans les bureaux Linux.
            .with_app_id("io.github.fongkhan.Rythmeo")
            .with_title("Rythmeo")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([800.0, 520.0])
            .with_icon(icon())
            .with_drag_and_drop(true),
        // Mémorise la fenêtre et la taille des panneaux.
        persistence_path: Some(settings::data_dir().join("fenetre.ron")),
        #[cfg(target_os = "macos")]
        event_loop_builder: Some(Box::new(|_| mac::install())),
        ..Default::default()
    };
    eframe::run_native("Rythmeo", options, Box::new(|cc| Ok(Box::new(app::App::new(cc, file)))))
}

fn icon() -> eframe::egui::IconData {
    eframe::egui::IconData { rgba: icon::pixels(64), width: 64, height: 64 }
}

/// `--associer` et `--dissocier` : association des .detx sans ouvrir la fenêtre. Renvoie le code de sortie.
#[cfg(windows)]
fn association_command(arg: &std::ffi::OsStr) -> Option<i32> {
    let done = match arg.to_str()? {
        "--associer" => association::register(),
        // Une autre copie de Rythmeo a pu s'associer entre-temps : on n'y touche pas.
        "--dissocier" if !association::is_registered() => Ok(()),
        "--dissocier" => association::unregister(),
        _ => return None,
    };
    Some(done.is_err() as i32)
}
