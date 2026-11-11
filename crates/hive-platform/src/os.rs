//! The Windows build Hive runs on (Phase 7b.25, item 257): a project's terminal draws through
//! xterm.js on a ConPTY, which redraws its screen itself when the dock is resized, and xterm.js
//! takes that into account only when told the backend and the build (its `windowsPty` option;
//! reflow differs from build 21376 on). Without it, growing the dock drew lines from the scrollback
//! a second time, under ConPTY's own redraw.

/// The Windows build number (`CurrentBuildNumber`, such as 26200), or `None` off Windows or when
/// the registry does not say.
pub fn windows_build() -> Option<u32> {
    imp::windows_build()
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    pub fn windows_build() -> Option<u32> {
        let key = wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        let value = wide("CurrentBuildNumber");
        let mut buf = [0u16; 32];
        let mut size = (buf.len() * 2) as u32;
        // SAFETY: `key` and `value` are NUL-terminated; `buf` holds `size` bytes, which the call
        // may fill.
        let code = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if code != ERROR_SUCCESS {
            return None;
        }
        let len = (size as usize / 2).saturating_sub(1);
        String::from_utf16_lossy(&buf[..len]).trim().parse().ok()
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn windows_build() -> Option<u32> {
        None
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn the_build_is_read_on_windows() {
        let build = super::windows_build().expect("Windows names its build");
        // Windows 10's first build was 10240; every later one is higher.
        assert!(build >= 10240, "{build}");
    }

    #[cfg(not(windows))]
    #[test]
    fn off_windows_there_is_no_build() {
        assert_eq!(super::windows_build(), None);
    }
}
