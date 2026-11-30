//! Liste des écrans, pour y placer l'écran comédien.

/// Vrai si les mesures sont en points, indépendants de la densité de l'écran.
pub const POINTS: bool = cfg!(target_os = "macos");

/// Un écran, en pixels du bureau (en points sur macOS).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Monitor {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
}

/// Écrans du principal aux autres, de gauche à droite. Vide si le système ne les donne pas.
pub fn list() -> Vec<Monitor> {
    let mut v = imp::list();
    v.sort_by_key(|m| (!m.primary, m.x, m.y));
    v
}

#[cfg(windows)]
mod imp {
    use super::Monitor;
    use core::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Info {
        size: u32,
        monitor: Rect,
        work: Rect,
        flags: u32,
    }

    type Callback = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut Rect, isize) -> i32;

    #[link(name = "user32")]
    extern "system" {
        fn EnumDisplayMonitors(dc: *mut c_void, clip: *const Rect, f: Callback, data: isize) -> i32;
        fn GetMonitorInfoW(monitor: *mut c_void, info: *mut Info) -> i32;
    }

    unsafe extern "system" fn add(monitor: *mut c_void, _: *mut c_void, _: *mut Rect, data: isize) -> i32 {
        // `data` est le vecteur de `list`, vivant pendant toute l'énumération, qui est synchrone.
        let v = unsafe { &mut *(data as *mut Vec<Monitor>) };
        let mut i = Info { size: size_of::<Info>() as u32, ..Default::default() };
        if unsafe { GetMonitorInfoW(monitor, &mut i) } != 0 {
            let m = i.monitor;
            v.push(Monitor { x: m.left, y: m.top, width: m.right - m.left, height: m.bottom - m.top, primary: i.flags & 1 != 0 });
        }
        1
    }

    pub fn list() -> Vec<Monitor> {
        let mut v: Vec<Monitor> = Vec::new();
        unsafe { EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), add, &mut v as *mut _ as isize) };
        v
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::Monitor;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGGetActiveDisplayList(max: u32, ids: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayBounds(id: u32) -> Rect;
        fn CGMainDisplayID() -> u32;
    }

    pub fn list() -> Vec<Monitor> {
        let mut ids = [0u32; 16];
        let mut n = 0u32;
        // Le système écrit au plus `max` identifiants.
        if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n) } != 0 {
            return Vec::new();
        }
        let main = unsafe { CGMainDisplayID() };
        ids[..(n as usize).min(ids.len())].iter().map(|id| {
            let r = unsafe { CGDisplayBounds(*id) };
            Monitor { x: r.x as i32, y: r.y as i32, width: r.width as i32, height: r.height as i32, primary: *id == main }
        }).collect()
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    pub fn list() -> Vec<super::Monitor> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_first_and_consistent() {
        let v = list();
        for m in &v {
            assert!(m.width > 0 && m.height > 0);
        }
        assert!(v.iter().skip(1).all(|m| !m.primary));
    }
}
