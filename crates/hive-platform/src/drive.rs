//! Whether a drive letter is a network drive (7b.52): asked of Windows, which knows without
//! connecting to the server behind it.

/// Whether `letter` names a drive mapped to a share; never off Windows, which has no drives.
pub fn is_network_drive(letter: char) -> bool {
    letter.is_ascii_alphabetic() && imp::is_network_drive(letter)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;

    /// `DRIVE_REMOTE`, of `winbase.h`.
    const REMOTE: u32 = 4;

    pub fn is_network_drive(letter: char) -> bool {
        let root: Vec<u16> = format!("{letter}:\\\0").encode_utf16().collect();
        // SAFETY: `root` is NUL-terminated and outlives the call, which only reads it.
        unsafe { GetDriveTypeW(root.as_ptr()) == REMOTE }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn is_network_drive(_letter: char) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_drive_the_tests_run_from_is_no_network_drive() {
        let here = std::env::current_dir().unwrap();
        let letter = here.to_string_lossy().chars().next().unwrap();
        assert!(!super::is_network_drive(letter));
        assert!(!super::is_network_drive('/'));
    }
}
