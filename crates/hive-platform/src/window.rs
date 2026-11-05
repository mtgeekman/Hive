//! What Hive asks of the desktop around its window: a folder picker for Add project, and the
//! badge on Hive's taskbar button while a session needs the user (decided 2026-10-20 at the Phase
//! 5b open: a flash of the button plus a badge, not a toast; the flash is Tauri's own
//! `request_user_attention`).
//!
//! Also sending the bench's window below every other (`send_to_bottom`). All take the window as a
//! raw window handle, so the shell names no Windows type.

use std::io;
use std::path::{Path, PathBuf};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The badge's colour: honey, the canvas's "needs you" (`#F2B33D`).
pub const HONEY: [u8; 3] = [0xF2, 0xB3, 0x3D];
/// The badge's size in pixels; Windows draws taskbar overlays at 16 by 16.
pub const BADGE_SIZE: u32 = 16;

/// Asks the user for a folder, with `owner` disabled while the dialog is open, opening in `start`
/// when given (Phase 7b.5: Add project's folder from the settings page). A `start` the shell
/// cannot open (gone, or not a folder) is passed over: the dialog opens where Windows would.
/// `None` when the user cancelled.
pub fn pick_folder(
    owner: &impl HasWindowHandle,
    title: &str,
    start: Option<&Path>,
) -> io::Result<Option<PathBuf>> {
    imp::pick_folder(handle(owner)?, title, start.filter(|p| p.is_dir()))
}

/// Shows the badge on `window`'s taskbar button while `waiting` sessions need the user, with
/// `description` for screen readers; takes it away at 0.
pub fn set_badge(window: &impl HasWindowHandle, waiting: u32, description: &str) -> io::Result<()> {
    imp::set_badge(handle(window)?, waiting, description)
}

/// Puts `window` below every other window, without activating it, moving or sizing it. Tauri's
/// always-on-bottom asks for this while the window is being created, which Windows does not keep:
/// the window is shown at the top and stays there until other windows are used (seen 2026-11-05
/// with a z-order watcher through a launch bench). Once the window exists this holds, and the
/// always-on-bottom flag keeps any later reordering at the bottom.
pub fn send_to_bottom(window: &impl HasWindowHandle) -> io::Result<()> {
    imp::send_to_bottom(handle(window)?)
}

/// The window's handle as a number (a Win32 `HWND`).
fn handle(window: &impl HasWindowHandle) -> io::Result<isize> {
    let handle = window
        .window_handle()
        .map_err(|e| io::Error::other(format!("the window has no handle: {e}")))?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Ok(win32.hwnd.get()),
        _ => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the badge and the folder picker are built for Windows windows only",
        )),
    }
}

/// The badge's pixels: a honey disc on a clear ground, `size` by `size`, top row first, each
/// pixel blue, green, red, alpha with straight (not premultiplied) alpha, as an icon's 32-bit
/// colour bitmap holds it, like an `.ico` (review R14). The rim is softened by how much of each
/// pixel the disc covers.
pub fn badge_pixels(size: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    let centre = size as f32 / 2.0;
    let radius = centre - 1.0;
    for y in 0..size {
        for x in 0..size {
            // Coverage from a 4 by 4 grid of samples inside the pixel.
            let mut inside = 0;
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = x as f32 + (sx as f32 + 0.5) / 4.0 - centre;
                    let py = y as f32 + (sy as f32 + 0.5) / 4.0 - centre;
                    if px * px + py * py <= radius * radius {
                        inside += 1;
                    }
                }
            }
            let alpha = (inside * 255 / 16) as u8;
            if alpha == 0 {
                pixels.extend([0, 0, 0, 0]);
            } else {
                pixels.extend([HONEY[2], HONEY[1], HONEY[0], alpha]);
            }
        }
    }
    pixels
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::path::{Path, PathBuf};

    use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
    use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        FILEOPENDIALOGOPTIONS, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog,
        IFileOpenDialog, IShellItem, ITaskbarList3, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
        TaskbarList,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconIndirect, DestroyIcon, HICON, HWND_BOTTOM, ICONINFO, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SetWindowPos,
    };
    use windows::core::{HRESULT, HSTRING};

    use super::{BADGE_SIZE, badge_pixels};

    /// Runs `f` with COM initialized on this thread for single-threaded use, as the shell's
    /// dialogs and the taskbar list need. A thread already in COM under another model is used
    /// as it is; only an initialization made here is undone.
    fn with_com<T>(f: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        // SAFETY: the reserved pointer is null and the flags are a valid apartment model.
        #[allow(unsafe_code)]
        let com =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        let result = f();
        if com.is_ok() {
            // SAFETY: pairs with the successful CoInitializeEx above, on the same thread.
            #[allow(unsafe_code)]
            unsafe {
                CoUninitialize()
            };
        }
        result
    }

    fn io_error(context: &str, e: windows::core::Error) -> io::Error {
        io::Error::other(format!("{context}: {e}"))
    }

    pub fn pick_folder(
        owner: isize,
        title: &str,
        start: Option<&Path>,
    ) -> io::Result<Option<PathBuf>> {
        with_com(|| {
            // SAFETY: COM is initialized on this thread; the dialog is used and released here;
            // the owner is a window handle the caller holds; the path the dialog allocates is
            // freed once copied.
            #[allow(unsafe_code)]
            unsafe {
                let dialog: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
                        .map_err(|e| io_error("cannot open the folder picker", e))?;
                let options = dialog
                    .GetOptions()
                    .map_err(|e| io_error("folder picker", e))?;
                dialog
                    .SetOptions(FILEOPENDIALOGOPTIONS(
                        options.0 | FOS_PICKFOLDERS.0 | FOS_FORCEFILESYSTEM.0,
                    ))
                    .map_err(|e| io_error("folder picker", e))?;
                dialog
                    .SetTitle(&HSTRING::from(title))
                    .map_err(|e| io_error("folder picker", e))?;
                // The start folder is a wish: one the shell cannot name opens where Windows would.
                if let Some(start) = start
                    && let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(
                        &HSTRING::from(start.as_os_str()),
                        None,
                    )
                {
                    let _ = dialog.SetFolder(&folder);
                }
                if let Err(e) = dialog.Show(Some(HWND(owner as *mut _))) {
                    if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                        return Ok(None);
                    }
                    return Err(io_error("the folder picker failed", e));
                }
                let item = dialog
                    .GetResult()
                    .map_err(|e| io_error("folder picker", e))?;
                let path = item
                    .GetDisplayName(SIGDN_FILESYSPATH)
                    .map_err(|e| io_error("the folder has no path", e))?;
                let text = path.to_string();
                CoTaskMemFree(Some(path.0 as *const _));
                let text = text.map_err(|e| io::Error::other(format!("the folder's path: {e}")))?;
                Ok(Some(PathBuf::from(text)))
            }
        })
    }

    pub fn set_badge(window: isize, waiting: u32, description: &str) -> io::Result<()> {
        with_com(|| {
            // SAFETY: COM is initialized on this thread; the taskbar list and the icon are made,
            // used and released here; the window handle is one the caller holds.
            #[allow(unsafe_code)]
            unsafe {
                let list: ITaskbarList3 =
                    CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)
                        .map_err(|e| io_error("cannot reach the taskbar", e))?;
                list.HrInit()
                    .map_err(|e| io_error("cannot reach the taskbar", e))?;
                let hwnd = HWND(window as *mut _);
                if waiting == 0 {
                    return list
                        .SetOverlayIcon(hwnd, HICON::default(), &HSTRING::new())
                        .map_err(|e| io_error("cannot clear the taskbar badge", e));
                }
                let icon = badge_icon()?;
                let set = list
                    .SetOverlayIcon(hwnd, icon, &HSTRING::from(description))
                    .map_err(|e| io_error("cannot set the taskbar badge", e));
                // The taskbar keeps its own copy.
                let _ = DestroyIcon(icon);
                set
            }
        })
    }

    pub fn send_to_bottom(window: isize) -> io::Result<()> {
        // SAFETY: the window handle is one the caller holds; the call only reorders it.
        #[allow(unsafe_code)]
        unsafe {
            SetWindowPos(
                HWND(window as *mut _),
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        }
        .map_err(|e| io_error("cannot send the window below the others", e))
    }

    /// The honey disc as an icon.
    fn badge_icon() -> io::Result<HICON> {
        let size = BADGE_SIZE as i32;
        let pixels = badge_pixels(BADGE_SIZE);
        // An all-clear mask: the colour bitmap's alpha decides what shows.
        let mask = vec![0u8; (BADGE_SIZE * BADGE_SIZE / 8) as usize];
        // SAFETY: both buffers hold exactly the bits the bitmaps' sizes and depths need and
        // outlive the calls; the bitmaps are deleted once the icon has copied them.
        #[allow(unsafe_code)]
        unsafe {
            let colour = CreateBitmap(size, size, 1, 32, Some(pixels.as_ptr().cast()));
            let mask = CreateBitmap(size, size, 1, 1, Some(mask.as_ptr().cast()));
            let info = ICONINFO {
                fIcon: true.into(),
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask,
                hbmColor: colour,
            };
            let icon = CreateIconIndirect(&info);
            let _ = DeleteObject(colour.into());
            let _ = DeleteObject(mask.into());
            icon.map_err(|e| io_error("cannot draw the taskbar badge", e))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;
    use std::path::{Path, PathBuf};

    fn unsupported() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "the badge and the folder picker are built for Windows only",
        )
    }

    pub fn pick_folder(_: isize, _: &str, _: Option<&Path>) -> io::Result<Option<PathBuf>> {
        Err(unsupported())
    }

    pub fn set_badge(_: isize, _: u32, _: &str) -> io::Result<()> {
        Err(unsupported())
    }

    pub fn send_to_bottom(_: isize) -> io::Result<()> {
        Err(unsupported())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
        let at = ((y * BADGE_SIZE + x) * 4) as usize;
        pixels[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn the_badge_is_a_honey_disc_on_a_clear_ground() {
        let pixels = badge_pixels(BADGE_SIZE);
        assert_eq!(pixels.len(), (BADGE_SIZE * BADGE_SIZE * 4) as usize);
        // Blue, green, red, alpha: honey, opaque, at the centre.
        assert_eq!(pixel(&pixels, 8, 8), [0x3D, 0xB3, 0xF2, 0xFF]);
        assert_eq!(pixel(&pixels, 0, 0), [0, 0, 0, 0], "a corner is clear");
    }

    /// Review R14: an icon's 32-bit colour bitmap holds straight alpha (as an `.ico` does), so the
    /// rim keeps the honey colour and only its alpha softens it; premultiplied colours there are
    /// darkened a second time when the icon is drawn.
    #[test]
    fn r14_the_badge_holds_straight_alpha() {
        let pixels = badge_pixels(BADGE_SIZE);
        let all: Vec<[u8; 4]> = pixels.chunks(4).map(|p| p.try_into().unwrap()).collect();
        assert!(
            all.iter().any(|&[_, _, _, a]| a > 0 && a < 0xFF),
            "a softened rim"
        );
        for &[b, g, r, a] in &all {
            if a > 0 {
                assert_eq!([r, g, b], HONEY, "alpha {a}");
            } else {
                assert_eq!([r, g, b], [0, 0, 0]);
            }
        }
    }

    #[test]
    fn a_window_without_a_handle_is_an_error_not_a_crash() {
        struct NoHandle;
        impl HasWindowHandle for NoHandle {
            fn window_handle(
                &self,
            ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError>
            {
                Err(raw_window_handle::HandleError::Unavailable)
            }
        }
        assert!(set_badge(&NoHandle, 1, "1 session needs you").is_err());
        assert!(pick_folder(&NoHandle, "Add project", None).is_err());
        assert!(send_to_bottom(&NoHandle).is_err());
    }
}
