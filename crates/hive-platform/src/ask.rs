//! A question in a box of Windows' own (Phase 7b.53), for when Hive's page cannot draw one.
//!
//! The box has no owner window: a page that hangs shares the owner's input queue and could hold
//! the box up with it. Windows' task dialog lets the buttons say what they do. It is looked up as
//! it is needed, since only a program whose manifest asks for the newer common controls has it
//! (Hive does, a test program does not), and a plain message box stands in for it.

use std::io;

/// A question: up to three buttons, the last of them the one that changes nothing, which Esc and
/// the box's X stand for and which has the focus.
#[derive(Debug, Clone, Copy)]
pub struct Question<'a> {
    pub title: &'a str,
    pub heading: &'a str,
    pub text: &'a str,
    pub buttons: &'a [&'a str],
}

/// Asks, and answers with the index of the button clicked. Holds its thread until then.
pub fn ask(question: Question<'_>) -> io::Result<usize> {
    if question.buttons.is_empty() || question.buttons.len() > 3 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a question has one to three buttons",
        ));
    }
    imp::ask(question)
}

/// Brings the box that is up to the front: with no owner, a click on Hive's window covers it.
pub fn raise_box() {
    imp::raise_box();
}

/// Takes the box that is up away, as its last button would.
pub fn dismiss_box() {
    imp::dismiss_box();
}

/// The text of the plain box, whose buttons cannot be named: it says what each stands for.
#[cfg_attr(not(windows), allow(dead_code))]
fn plain_text(question: Question<'_>) -> String {
    let names: &[&str] = match question.buttons.len() {
        1 => &[],
        2 => &["OK", "Cancel"],
        _ => &["Yes", "No", "Cancel"],
    };
    let mut text = format!("{}\n\n{}", question.heading, question.text);
    for (at, (name, means)) in names.iter().zip(question.buttons).enumerate() {
        text.push_str(if at == 0 { "\n\n" } else { "\n" });
        text.push_str(&format!("{name}: {means}"));
    }
    text
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::io;
    use std::ptr;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Controls::{
        TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TDF_ALLOW_DIALOG_CANCELLATION, TDN_CREATED,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumThreadWindows, IDNO, IDOK, IDYES, IsWindowVisible, MB_DEFBUTTON2, MB_DEFBUTTON3,
        MB_ICONWARNING, MB_OK, MB_OKCANCEL, MB_SETFOREGROUND, MB_YESNOCANCEL, MessageBoxW,
        PostMessageW, SetForegroundWindow, WM_CLOSE,
    };

    use super::{Question, plain_text};

    /// The first button's id; Windows' own (OK, Cancel) are below it.
    const FIRST: i32 = 100;

    type TaskDialogIndirect =
        unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut i32) -> i32;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// The thread whose box is up; 0 with none.
    static ASKING: AtomicU32 = AtomicU32::new(0);

    pub fn ask(question: Question<'_>) -> io::Result<usize> {
        // SAFETY: no conditions.
        ASKING.store(unsafe { GetCurrentThreadId() }, SeqCst);
        let answer = match task_dialog(question) {
            Some(clicked) => Ok(clicked),
            None => plain(question),
        };
        ASKING.store(0, SeqCst);
        answer
    }

    /// The windows of the asking thread: the box, and nothing else shows there.
    fn boxes() -> Vec<HWND> {
        unsafe extern "system" fn each(window: HWND, found: LPARAM) -> i32 {
            // SAFETY: `found` is the vector below, alive for the enumeration.
            unsafe {
                if IsWindowVisible(window) != 0 {
                    (*(found as *mut Vec<HWND>)).push(window);
                }
            }
            1
        }
        let mut found: Vec<HWND> = Vec::new();
        let thread = ASKING.load(SeqCst);
        if thread != 0 {
            // SAFETY: the callback matches, and the vector outlives the call.
            unsafe { EnumThreadWindows(thread, Some(each), &raw mut found as LPARAM) };
        }
        found
    }

    pub fn raise_box() {
        for window in boxes() {
            // SAFETY: a window that has gone since is refused.
            unsafe { SetForegroundWindow(window) };
        }
    }

    pub fn dismiss_box() {
        for window in boxes() {
            // SAFETY: as above.
            unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
        }
    }

    /// The task dialog comes to the front as it opens, as the plain box does.
    unsafe extern "system" fn opened(
        window: HWND,
        what: u32,
        _: WPARAM,
        _: LPARAM,
        _: isize,
    ) -> i32 {
        if what == TDN_CREATED as u32 {
            // SAFETY: the dialog's own live window.
            unsafe { SetForegroundWindow(window) };
        }
        0
    }

    fn task_dialog(question: Question<'_>) -> Option<usize> {
        // SAFETY: the name is a whole wide string and the flag has Windows take its own library;
        // the library stays loaded, so the function's address stays good.
        let found = unsafe {
            let library = LoadLibraryExW(
                wide("comctl32.dll").as_ptr(),
                ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if library.is_null() {
                return None;
            }
            GetProcAddress(library, c"TaskDialogIndirect".as_ptr().cast())?
        };
        // SAFETY: this is the signature Windows documents for that name.
        let show: TaskDialogIndirect = unsafe { std::mem::transmute(found) };
        let (title, heading, text) = (
            wide(question.title),
            wide(question.heading),
            wide(question.text),
        );
        let labels: Vec<Vec<u16>> = question.buttons.iter().map(|b| wide(b)).collect();
        let buttons: Vec<TASKDIALOG_BUTTON> = labels
            .iter()
            .zip(FIRST..)
            .map(|(label, id)| TASKDIALOG_BUTTON {
                nButtonID: id,
                pszButtonText: label.as_ptr(),
            })
            .collect();
        let last = question.buttons.len() - 1;
        // SAFETY: a configuration of zeroes is a valid one: no window, no icon, no callback.
        let mut config: TASKDIALOGCONFIG = unsafe { std::mem::zeroed() };
        config.cbSize = size_of::<TASKDIALOGCONFIG>() as u32;
        config.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION;
        config.pszWindowTitle = title.as_ptr();
        config.pszMainInstruction = heading.as_ptr();
        config.pszContent = text.as_ptr();
        config.cButtons = buttons.len() as u32;
        config.pButtons = buttons.as_ptr();
        config.nDefaultButton = FIRST + last as i32;
        config.pfCallback = Some(opened);
        let mut clicked = 0;
        // SAFETY: the configuration points at strings and buttons that outlive the call.
        let result = unsafe { show(&config, &mut clicked, ptr::null_mut(), ptr::null_mut()) };
        if result < 0 {
            return None;
        }
        // Esc and the X answer with Windows' own Cancel, which no button here has.
        Some(usize::try_from(clicked - FIRST).map_or(last, |at| at.min(last)))
    }

    fn plain(question: Question<'_>) -> io::Result<usize> {
        let last = question.buttons.len() - 1;
        let style = match last {
            0 => MB_OK,
            1 => MB_OKCANCEL | MB_DEFBUTTON2,
            _ => MB_YESNOCANCEL | MB_DEFBUTTON3,
        };
        // SAFETY: both strings are whole wide strings that outlive the call.
        let clicked = unsafe {
            MessageBoxW(
                ptr::null_mut(),
                wide(&plain_text(question)).as_ptr(),
                wide(question.title).as_ptr(),
                style | MB_ICONWARNING | MB_SETFOREGROUND,
            )
        };
        match clicked {
            0 => Err(io::Error::last_os_error()),
            IDOK | IDYES => Ok(0),
            IDNO => Ok(1),
            _ => Ok(last),
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;

    use super::Question;

    pub fn ask(_: Question<'_>) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Hive's own box is built for Windows only",
        ))
    }

    pub fn raise_box() {}

    pub fn dismiss_box() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASKED: Question<'_> = Question {
        title: "Hive",
        heading: "Stuck",
        text: "What now?",
        buttons: &["Reload", "Close", "Wait"],
    };

    #[test]
    fn the_plain_box_says_what_each_button_stands_for() {
        assert_eq!(
            plain_text(ASKED),
            "Stuck\n\nWhat now?\n\nYes: Reload\nNo: Close\nCancel: Wait"
        );
        let two = Question {
            buttons: &["Close", "Wait"],
            ..ASKED
        };
        assert!(plain_text(two).ends_with("\n\nOK: Close\nCancel: Wait"));
        let one = Question {
            buttons: &["Fine"],
            ..ASKED
        };
        assert_eq!(plain_text(one), "Stuck\n\nWhat now?");
    }

    #[test]
    fn a_question_with_no_button_or_four_is_refused_before_a_box_shows() {
        for buttons in [&[][..], &["a", "b", "c", "d"][..]] {
            let refused = ask(Question { buttons, ..ASKED }).unwrap_err();
            assert_eq!(refused.kind(), io::ErrorKind::InvalidInput);
        }
    }
}
