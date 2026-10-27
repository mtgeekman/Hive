//! The font families installed on the machine (Phase 7b.5: the settings page offers them for the
//! conversation, decided 2026-10-27). Read from DirectWrite's system font collection, the list
//! Windows itself draws from; nothing is fetched (pillar 3).

use std::io;

/// Every installed font family's name, in its English (United States) form where the family has
/// one and its first name otherwise; sorted without regard to case, each once.
pub fn installed_fonts() -> io::Result<Vec<String>> {
    let mut names = imp::family_names()?;
    names.retain(|n| !n.trim().is_empty());
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    Ok(names)
}

#[cfg(windows)]
mod imp {
    use std::io;

    use windows::Win32::Graphics::DirectWrite::{
        DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection,
        IDWriteLocalizedStrings,
    };
    use windows::core::BOOL;
    use windows::core::w;

    fn io_error(context: &str, e: windows::core::Error) -> io::Error {
        io::Error::other(format!("{context}: {e}"))
    }

    pub fn family_names() -> io::Result<Vec<String>> {
        // SAFETY: the factory, the collection and each family are COM objects made, used and
        // released here; each name is copied out of a buffer sized from the length DirectWrite
        // gives, plus its terminating null.
        #[allow(unsafe_code)]
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| io_error("cannot reach DirectWrite", e))?;
            let mut collection: Option<IDWriteFontCollection> = None;
            factory
                .GetSystemFontCollection(&mut collection, false)
                .map_err(|e| io_error("cannot read the installed fonts", e))?;
            let collection = collection
                .ok_or_else(|| io::Error::other("DirectWrite gave no font collection"))?;
            let mut names = Vec::new();
            for i in 0..collection.GetFontFamilyCount() {
                let Ok(family) = collection.GetFontFamily(i) else {
                    continue;
                };
                let Ok(strings) = family.GetFamilyNames() else {
                    continue;
                };
                if let Some(name) = english_or_first(&strings) {
                    names.push(name);
                }
            }
            Ok(names)
        }
    }

    /// The family's name in English (United States), or its first name.
    #[allow(unsafe_code)]
    unsafe fn english_or_first(strings: &IDWriteLocalizedStrings) -> Option<String> {
        let mut index = 0u32;
        let mut exists = BOOL::default();
        // SAFETY: the out pointers point at locals; the buffer is the length asked for plus one.
        unsafe {
            if strings
                .FindLocaleName(w!("en-us"), &mut index, &mut exists)
                .is_err()
                || !exists.as_bool()
            {
                index = 0;
            }
            let length = strings.GetStringLength(index).ok()?;
            let mut buffer = vec![0u16; length as usize + 1];
            strings.GetString(index, &mut buffer).ok()?;
            Some(String::from_utf16_lossy(&buffer[..length as usize]))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;

    pub fn family_names() -> io::Result<Vec<String>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the installed fonts are read on Windows only",
        ))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Every Windows has Segoe UI and Arial; the list is sorted and holds each name once.
    #[test]
    fn the_installed_fonts_are_read_sorted_and_once_each() {
        let fonts = installed_fonts().unwrap();
        assert!(fonts.iter().any(|f| f == "Segoe UI"), "{fonts:?}");
        assert!(fonts.iter().any(|f| f == "Arial"), "{fonts:?}");
        let lower: Vec<String> = fonts.iter().map(|f| f.to_lowercase()).collect();
        let mut sorted = lower.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(lower, sorted);
    }
}
