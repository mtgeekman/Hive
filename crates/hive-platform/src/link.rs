//! Opening a link from a transcript in the user's default browser or mail program.
//!
//! Hive itself fetches nothing (pillar 3): the link is handed to the shell, which starts the
//! program registered for it. Only `http`, `https` and `mailto` links are handed over; anything
//! else, a `file:` URL or a program's name among them, is refused, so a link in a transcript
//! cannot start a program on the user's machine.

use std::io;

/// The longest link handed to the shell, in bytes.
pub const MAX_LINK: usize = 4096;

/// Opens `url` with the program registered for its scheme, once [`check_link`] accepts it.
pub fn open_link(url: &str) -> io::Result<()> {
    check_link(url)?;
    imp::open(url)
}

/// Accepts an `http`, `https` or `mailto` link with no control characters or quotes, and
/// refuses everything else.
pub fn check_link(url: &str) -> io::Result<()> {
    let refuse = |why: &str| Err(io::Error::new(io::ErrorKind::InvalidInput, why.to_owned()));
    if url.len() > MAX_LINK {
        return refuse("the link is too long");
    }
    if url.chars().any(|c| c.is_control() || c == '"') {
        return refuse("the link holds a control character or a quote");
    }
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    let known = ["http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme));
    if !known {
        return refuse("only http, https and mailto links are opened");
    }
    Ok(())
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    pub fn open(url: &str) -> io::Result<()> {
        // ShellExecute can hand the link to a handler activated through COM, so its documentation
        // asks for COM to be initialized on the calling thread first. A thread already in COM
        // under another model answers RPC_E_CHANGED_MODE; it is used as it is, and only an
        // initialization made here is undone.
        // SAFETY: the reserved pointer must be null; the flags are a valid apartment model.
        #[allow(unsafe_code)]
        let com = unsafe {
            CoInitializeEx(
                std::ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        let opened = shell_open(url);
        if com >= 0 {
            // SAFETY: pairs with the successful CoInitializeEx above, on the same thread.
            #[allow(unsafe_code)]
            unsafe {
                CoUninitialize()
            };
        }
        opened
    }

    fn shell_open(url: &str) -> io::Result<()> {
        let wide = |s: &str| -> Vec<u16> {
            std::ffi::OsStr::new(s)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        };
        let verb = wide("open");
        let target = wide(url);
        // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call, and the other
        // pointer arguments may be null.
        #[allow(unsafe_code)]
        let code = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        // ShellExecuteW reports success as a value greater than 32.
        if code as usize > 32 {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "the shell could not open the link (code {})",
                code as usize
            )))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;

    pub fn open(_: &str) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "opening links is built for Windows only",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_and_mail_links_are_accepted() {
        for url in [
            "https://docs.rs/serde",
            "HTTP://example.com/a?b=c#d",
            "mailto:someone@example.com",
        ] {
            assert!(check_link(url).is_ok(), "{url}");
        }
    }

    #[test]
    fn anything_that_could_start_a_program_is_refused() {
        for url in [
            "file:///C:/Windows/System32/calc.exe",
            "C:\\Windows\\System32\\calc.exe",
            "calc",
            "javascript:alert(1)",
            "ms-settings:privacy",
            "\\\\server\\share\\tool.exe",
            "http:example.com",
            "",
        ] {
            assert!(check_link(url).is_err(), "{url}");
        }
    }

    #[test]
    fn quotes_control_characters_and_long_links_are_refused() {
        assert!(check_link("https://a.com/\"x").is_err());
        assert!(check_link("https://a.com/\nx").is_err());
        assert!(check_link(&format!("https://a.com/{}", "x".repeat(MAX_LINK))).is_err());
    }
}
