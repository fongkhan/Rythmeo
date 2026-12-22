//! Association des fichiers `.detx` dans Windows, pour l'utilisateur courant (sans droits administrateur).
//!
//! Windows protège le choix fait par l'utilisateur (« Ouvrir avec ») : l'application se déclare,
//! et si un autre choix existe déjà, c'est à l'utilisateur de confirmer dans les Paramètres.

#[cfg(windows)]
pub use imp::*;

#[cfg(windows)]
mod imp {
    use std::io;
    use std::path::Path;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    use winreg::RegKey;

    const PROG_ID: &str = "Rythmeo.DetX";
    const APP: &str = "Rythmeo";
    const CAPABILITIES: &str = r"Rythmeo\Capabilities";
    const PREVIOUS: &str = "Rythmeo.Previous";
    const SETTINGS: &str = "ms-settings:defaultapps?registeredAppUser=Rythmeo";

    fn software() -> io::Result<RegKey> {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags("Software", winreg::enums::KEY_ALL_ACCESS)
    }

    fn exe() -> io::Result<std::path::PathBuf> {
        std::env::current_exe()
    }

    pub fn register() -> io::Result<()> {
        register_in(&software()?, &exe()?)?;
        notify();
        Ok(())
    }

    pub fn unregister() -> io::Result<()> {
        unregister_in(&software()?)?;
        notify();
        Ok(())
    }

    /// Vrai si l'association déclarée désigne cet exécutable.
    pub fn is_registered() -> bool {
        (|| -> io::Result<bool> {
            let s = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags("Software", KEY_READ)?;
            Ok(registered_command(&s)? == command(&exe()?))
        })().unwrap_or(false)
    }

    /// Programme que Windows utilise vraiment, si l'utilisateur en a choisi un.
    pub fn user_choice() -> Option<String> {
        let k = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.detx\UserChoice").ok()?;
        k.get_value::<String, _>("ProgId").ok()
    }

    /// Un autre programme a été choisi : seul l'utilisateur peut changer cela.
    pub fn needs_confirmation() -> bool {
        user_choice().is_some_and(|p| p != PROG_ID)
    }

    pub fn open_settings() {
        let _ = open::that(SETTINGS);
    }

    fn command(exe: &Path) -> String {
        format!("\"{}\" \"%1\"", exe.display())
    }

    fn registered_command(software: &RegKey) -> io::Result<String> {
        software.open_subkey(format!(r"Classes\{PROG_ID}\shell\open\command"))?.get_value("")
    }

    /// `software` : la clé `HKCU\Software` (ou une clé d'essai).
    pub(super) fn register_in(software: &RegKey, exe: &Path) -> io::Result<()> {
        let classes = software.create_subkey("Classes")?.0;
        let prog = classes.create_subkey(PROG_ID)?.0;
        prog.set_value("", &"Bande rythmo DetX")?;
        prog.create_subkey("DefaultIcon")?.0.set_value("", &format!("\"{}\",-2", exe.display()))?;
        prog.create_subkey(r"shell\open\command")?.0.set_value("", &command(exe))?;

        let ext = classes.create_subkey(".detx")?.0;
        ext.create_subkey("OpenWithProgids")?.0.set_value(PROG_ID, &"")?;
        let old: String = ext.get_value("").unwrap_or_default();
        if old != PROG_ID {
            // L'association précédente est rétablie par « retirer ».
            // L'ancien nom de cette application n'est pas un programme à rétablir.
            if !old.is_empty() && old != "CappellaRust.DetX" {
                ext.set_value(PREVIOUS, &old)?;
            }
            ext.set_value("", &PROG_ID)?;
        }

        // Présence dans Paramètres > Applications par défaut.
        let cap = software.create_subkey(CAPABILITIES)?.0;
        cap.set_value("ApplicationName", &APP)?;
        cap.set_value("ApplicationDescription", &"Détection et bande rythmo pour le doublage")?;
        cap.create_subkey("FileAssociations")?.0.set_value(".detx", &PROG_ID)?;
        software.create_subkey("RegisteredApplications")?.0.set_value(APP, &format!(r"Software\{CAPABILITIES}"))
    }

    /// Ne retire que ce que `register_in` a écrit.
    pub(super) fn unregister_in(software: &RegKey) -> io::Result<()> {
        let classes = software.create_subkey("Classes")?.0;
        if let Ok(ext) = classes.open_subkey_with_flags(".detx", winreg::enums::KEY_ALL_ACCESS) {
            if ext.get_value::<String, _>("").is_ok_and(|v| v == PROG_ID) {
                match ext.get_value::<String, _>(PREVIOUS) {
                    Ok(p) => ext.set_value("", &p)?,
                    Err(_) => ext.delete_value("")?,
                }
            }
            ignore_missing(ext.delete_value(PREVIOUS))?;
            if let Ok(o) = ext.open_subkey_with_flags("OpenWithProgids", winreg::enums::KEY_ALL_ACCESS) {
                ignore_missing(o.delete_value(PROG_ID))?;
                prune(&ext, "OpenWithProgids");
            }
            prune(&classes, ".detx");
        }
        ignore_missing(classes.delete_subkey_all(PROG_ID))?;
        ignore_missing(software.delete_subkey_all("Rythmeo"))?;
        if let Ok(r) = software.open_subkey_with_flags("RegisteredApplications", winreg::enums::KEY_ALL_ACCESS) {
            ignore_missing(r.delete_value(APP))?;
        }
        Ok(())
    }

    /// Supprime une sous-clé devenue vide ; laisse tout ce qui contient autre chose.
    fn prune(parent: &RegKey, name: &str) {
        let empty = parent.open_subkey(name).is_ok_and(|k| k.enum_keys().next().is_none() && k.enum_values().next().is_none());
        if empty {
            let _ = parent.delete_subkey(name);
        }
    }

    fn ignore_missing(r: io::Result<()>) -> io::Result<()> {
        match r {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }

    /// Prévient l'Explorateur que les associations ont changé.
    fn notify() {
        #[link(name = "shell32")]
        extern "system" {
            fn SHChangeNotify(event: i32, flags: u32, a: *const core::ffi::c_void, b: *const core::ffi::c_void);
        }
        // SHCNE_ASSOCCHANGED, SHCNF_IDLIST : aucun pointeur n'est lu.
        unsafe { SHChangeNotify(0x0800_0000, 0, std::ptr::null(), std::ptr::null()) }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Clé d'essai isolée, jamais la vraie association.
        struct Sandbox(RegKey, String);
        impl Sandbox {
            fn new(name: &str) -> Self {
                let path = format!(r"Software\RythmeoTests\{name}-{}", std::process::id());
                Sandbox(RegKey::predef(HKEY_CURRENT_USER).create_subkey(&path).unwrap().0, path)
            }
        }
        impl Drop for Sandbox {
            fn drop(&mut self) {
                let hkcu = RegKey::predef(HKEY_CURRENT_USER);
                let _ = hkcu.delete_subkey_all(&self.1);
                let _ = hkcu.delete_subkey(r"Software\RythmeoTests");
            }
        }

        #[test]
        fn registers_and_leaves_no_trace() {
            let s = Sandbox::new("propre");
            let exe = Path::new(r"E:\Program Files\x y\rythmeo.exe");
            for _ in 0..2 {
                register_in(&s.0, exe).unwrap();
            }
            assert_eq!(registered_command(&s.0).unwrap(), "\"E:\\Program Files\\x y\\rythmeo.exe\" \"%1\"");
            let icon: String = s.0.open_subkey(r"Classes\Rythmeo.DetX\DefaultIcon").unwrap().get_value("").unwrap();
            assert_eq!(icon, "\"E:\\Program Files\\x y\\rythmeo.exe\",-2", "l'icône des documents");
            let d: String = s.0.open_subkey(r"Classes\.detx").unwrap().get_value("").unwrap();
            assert_eq!(d, PROG_ID);
            let cap: String = s.0.open_subkey("RegisteredApplications").unwrap().get_value(APP).unwrap();
            assert_eq!(cap, r"Software\Rythmeo\Capabilities");
            for _ in 0..2 {
                unregister_in(&s.0).unwrap();
            }
            assert!(s.0.open_subkey(r"Classes\.detx").is_err());
            assert!(s.0.open_subkey(r"Classes\Rythmeo.DetX").is_err());
            assert!(s.0.open_subkey("Rythmeo").is_err());
            assert_eq!(s.0.open_subkey("RegisteredApplications").unwrap().enum_values().count(), 0);
        }

        #[test]
        fn restores_the_previous_program() {
            let s = Sandbox::new("precedent");
            let ext = s.0.create_subkey(r"Classes\.detx").unwrap().0;
            ext.set_value("", &"Cappella").unwrap();
            ext.create_subkey("OpenWithProgids").unwrap().0.set_value("Autre", &"").unwrap();
            for _ in 0..2 {
                register_in(&s.0, Path::new("a.exe")).unwrap();
            }
            unregister_in(&s.0).unwrap();
            assert_eq!(ext.get_value::<String, _>("").unwrap(), "Cappella");
            assert!(ext.get_value::<String, _>(PREVIOUS).is_err());
            assert!(ext.open_subkey("OpenWithProgids").unwrap().get_value::<String, _>("Autre").is_ok());
        }

        #[test]
        fn former_name_is_not_restored() {
            let s = Sandbox::new("ancien-nom");
            let ext = s.0.create_subkey(r"Classes\.detx").unwrap().0;
            ext.set_value("", &"CappellaRust.DetX").unwrap();
            register_in(&s.0, Path::new("a.exe")).unwrap();
            unregister_in(&s.0).unwrap();
            assert!(s.0.open_subkey(r"Classes\.detx").is_err());
        }

        #[test]
        fn never_undoes_a_later_choice() {
            let s = Sandbox::new("autre");
            register_in(&s.0, Path::new("a.exe")).unwrap();
            let ext = s.0.create_subkey(r"Classes\.detx").unwrap().0;
            ext.set_value("", &"AutreLogiciel").unwrap();
            unregister_in(&s.0).unwrap();
            assert_eq!(ext.get_value::<String, _>("").unwrap(), "AutreLogiciel");
        }
    }
}
