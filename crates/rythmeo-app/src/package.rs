//! L'application vient-elle du Microsoft Store (paquet MSIX) ? Le Store gère alors mises à jour et associations.

#[cfg(windows)]
pub fn from_store() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentPackageFullName(length: *mut u32, name: *mut u16) -> i32;
    }
    const NO_PACKAGE: i32 = 15700;
    let mut n = 0u32;
    // Sans tampon, seule la longueur est écrite.
    unsafe { GetCurrentPackageFullName(&mut n, std::ptr::null_mut()) != NO_PACKAGE }
}

#[cfg(not(windows))]
pub fn from_store() -> bool {
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn tests_are_not_packaged() {
        assert!(!super::from_store());
    }
}
