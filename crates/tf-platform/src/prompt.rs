//! Native dialogs for what the webview must not see or decide: [`prompt_secret`] asks for a
//! secret, [`confirm`] for a yes. Windows only so far; elsewhere both answer
//! [`PromptError::Unsupported`].

use std::sync::{Mutex, TryLockError};

use zeroize::Zeroizing;

/// A text the user typed into a secret field. It cannot be printed or serialized, and its
/// memory is overwritten when it is dropped.
pub struct Secret(Zeroizing<String>);

impl Secret {
    /// The text. Do not copy it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl From<String> for Secret {
    fn from(text: String) -> Self {
        Self(Zeroizing::new(text))
    }
}

/// Why a dialog gave no answer. No variant carries what was typed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PromptError {
    #[error("another prompt is open")]
    Busy,
    #[error("this platform has no native prompt yet")]
    Unsupported,
    #[error("the system dialog failed: {0}")]
    Failed(String),
}

/// The native handle of the window a dialog belongs to (`HWND` on Windows).
pub type WindowHandle = isize;

/// Held while a dialog is open.
static OPEN: Mutex<()> = Mutex::new(());

/// Runs `dialog` unless another one is open.
fn alone<T>(dialog: impl FnOnce() -> Result<T, PromptError>) -> Result<T, PromptError> {
    let _open = match OPEN.try_lock() {
        Ok(guard) => guard,
        // The lock guards no data that a panic could have spoilt.
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return Err(PromptError::Busy),
    };
    dialog()
}

/// Asks for a secret in the system's credential dialog and waits for the answer: `None` if the
/// user cancels. `account` is what the dialog shows as the user name.
pub fn prompt_secret(
    title: &str,
    message: &str,
    account: &str,
    parent: Option<WindowHandle>,
) -> Result<Option<Secret>, PromptError> {
    alone(|| system::prompt_secret(title, message, account, parent))
}

/// Asks for an OK, with "Cancel" chosen first, and waits for the answer.
pub fn confirm(
    title: &str,
    message: &str,
    parent: Option<WindowHandle>,
) -> Result<bool, PromptError> {
    alone(|| system::confirm(title, message, parent))
}

#[cfg(not(windows))]
mod system {
    use super::{PromptError, Secret, WindowHandle};

    pub fn prompt_secret(
        _title: &str,
        _message: &str,
        _account: &str,
        _parent: Option<WindowHandle>,
    ) -> Result<Option<Secret>, PromptError> {
        Err(PromptError::Unsupported)
    }

    pub fn confirm(
        _title: &str,
        _message: &str,
        _parent: Option<WindowHandle>,
    ) -> Result<bool, PromptError> {
        Err(PromptError::Unsupported)
    }
}

/// The only `unsafe` code of the product (M3 gate G9): calls into `credui.dll` and
/// `user32.dll`. Rules from Microsoft's reference of `CredUIPromptForWindowsCredentialsW` and
/// `CredUnPackAuthenticationBufferW`.
#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use std::ffi::c_void;

    use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_SUCCESS, HWND, WIN32_ERROR};
    use windows::Win32::Security::Credentials::{
        CRED_PACK_FLAGS, CRED_PACK_GENERIC_CREDENTIALS, CREDUI_INFOW, CREDUIWIN_GENERIC,
        CredPackAuthenticationBufferW, CredUIPromptForWindowsCredentialsW,
        CredUnPackAuthenticationBufferW,
    };
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::WindowsAndMessaging::{
        IDOK, MB_DEFBUTTON2, MB_ICONWARNING, MB_OKCANCEL, MessageBoxW,
    };
    use windows::core::{HSTRING, PCWSTR, PWSTR};
    use zeroize::{Zeroize, Zeroizing};

    use super::{PromptError, Secret, WindowHandle};

    /// Characters of each text taken out of the dialog, with the final zero. The dialog's own
    /// limits are about half of it.
    const MAX_CHARS: usize = 1024;

    fn failed(error: windows::core::Error) -> PromptError {
        PromptError::Failed(error.message())
    }

    fn window(parent: Option<WindowHandle>) -> HWND {
        HWND(parent.unwrap_or_default() as *mut c_void)
    }

    /// The dialog's answer, in memory that COM allocated. Cleared and freed when dropped.
    struct Answer {
        data: *mut c_void,
        size: u32,
    }

    impl Answer {
        fn bytes(&mut self) -> &mut [u8] {
            if self.data.is_null() {
                return &mut [];
            }
            // SAFETY: the dialog returned `data` as a block of `size` bytes, and this value
            // owns it alone until `drop`.
            unsafe { std::slice::from_raw_parts_mut(self.data.cast(), self.size as usize) }
        }
    }

    impl Drop for Answer {
        fn drop(&mut self) {
            self.bytes().zeroize();
            // SAFETY: the reference says to free the block with `CoTaskMemFree`, which accepts
            // null. Nothing uses it afterwards.
            unsafe { CoTaskMemFree(Some(self.data)) };
        }
    }

    /// A credential with `account` as its user name and `secret` as its password.
    pub(super) fn pack(account: &str, secret: &str) -> Result<Zeroizing<Vec<u8>>, PromptError> {
        let (account, secret) = (HSTRING::from(account), HSTRING::from(secret));
        let mut size = 0;
        // SAFETY: both strings end with a zero and outlive the call. Without a buffer the
        // function only writes the size it needs, and reports that as an error.
        let _ = unsafe {
            CredPackAuthenticationBufferW(
                CRED_PACK_GENERIC_CREDENTIALS,
                &account,
                &secret,
                None,
                &mut size,
            )
        };
        let mut buffer = Zeroizing::new(vec![0; size as usize]);
        // SAFETY: as above, and `buffer` has `size` bytes.
        unsafe {
            CredPackAuthenticationBufferW(
                CRED_PACK_GENERIC_CREDENTIALS,
                &account,
                &secret,
                Some(buffer.as_mut_ptr()),
                &mut size,
            )
        }
        .map_err(failed)?;
        Ok(buffer)
    }

    /// The password in a credential.
    pub(super) fn unpack(credential: &[u8]) -> Result<Secret, PromptError> {
        // The user may have put the secret into the wrong field, so both are cleared.
        let mut account = Zeroizing::new(vec![0_u16; MAX_CHARS]);
        let mut secret = Zeroizing::new(vec![0_u16; MAX_CHARS]);
        let (mut account_size, mut secret_size) = (MAX_CHARS as u32, MAX_CHARS as u32);
        // SAFETY: `credential` is readable for its length. Each text buffer is writable for the
        // number of characters given with it; the domain is left out.
        unsafe {
            CredUnPackAuthenticationBufferW(
                CRED_PACK_FLAGS(0),
                credential.as_ptr().cast(),
                credential.len() as u32,
                Some(PWSTR(account.as_mut_ptr())),
                &mut account_size,
                None,
                None,
                Some(PWSTR(secret.as_mut_ptr())),
                &mut secret_size,
            )
        }
        .map_err(failed)?;
        // Large enough from the start: growing would leave a copy behind.
        let mut text = Zeroizing::new(String::with_capacity(MAX_CHARS * 3));
        let typed = secret.iter().copied().take_while(|&unit| unit != 0);
        for character in char::decode_utf16(typed) {
            text.push(character.unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        Ok(Secret(text))
    }

    pub fn prompt_secret(
        title: &str,
        message: &str,
        account: &str,
        parent: Option<WindowHandle>,
    ) -> Result<Option<Secret>, PromptError> {
        let (title, message) = (HSTRING::from(title), HSTRING::from(message));
        let filled_in = pack(account, "")?;
        let info = CREDUI_INFOW {
            cbSize: size_of::<CREDUI_INFOW>() as u32,
            hwndParent: window(parent),
            pszMessageText: PCWSTR(message.as_ptr()),
            pszCaptionText: PCWSTR(title.as_ptr()),
            ..Default::default()
        };
        let mut package = 0;
        let mut answer = Answer {
            data: std::ptr::null_mut(),
            size: 0,
        };
        // SAFETY: `info` and its two strings, which end with a zero, and `filled_in` outlive
        // the call; the three results are written to variables of ours. `CREDUIWIN_GENERIC`
        // asks for the texts as they were typed.
        let status = unsafe {
            CredUIPromptForWindowsCredentialsW(
                Some(&info),
                0,
                &mut package,
                Some(filled_in.as_ptr().cast()),
                filled_in.len() as u32,
                &mut answer.data,
                &mut answer.size,
                None,
                CREDUIWIN_GENERIC,
            )
        };
        match WIN32_ERROR(status) {
            ERROR_SUCCESS => unpack(answer.bytes()).map(Some),
            ERROR_CANCELLED => Ok(None),
            error => Err(failed(error.to_hresult().into())),
        }
    }

    pub fn confirm(
        title: &str,
        message: &str,
        parent: Option<WindowHandle>,
    ) -> Result<bool, PromptError> {
        // Not yes and no: in those a single letter typed by chance is an answer.
        let style = MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2;
        // SAFETY: both strings end with a zero and outlive the call. A window handle that is
        // no longer valid makes the call fail.
        let answer = unsafe {
            MessageBoxW(
                Some(window(parent)),
                &HSTRING::from(message),
                &HSTRING::from(title),
                style,
            )
        };
        if answer.0 == 0 {
            return Err(failed(windows::core::Error::from_thread()));
        }
        Ok(answer == IDOK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_dialog_is_refused_while_one_is_open() {
        let second = alone(|| Ok(alone(|| Ok(())))).unwrap();
        assert_eq!(second, Err(PromptError::Busy));
        assert_eq!(alone(|| Ok(1)), Ok(1));
    }

    #[test]
    fn a_secret_gives_its_text() {
        assert_eq!(Secret::from("not-a-key".to_owned()).expose(), "not-a-key");
    }

    #[cfg(windows)]
    #[test]
    fn what_was_typed_comes_out_of_the_systems_credential() {
        for typed in ["not-a-key", "", "ключ 🔑"] {
            let credential = system::pack("OpenRouter", typed).unwrap();
            assert_eq!(system::unpack(&credential).unwrap().expose(), typed);
        }
        let long = system::pack("OpenRouter", &"x".repeat(2000));
        assert!(long.is_err() || system::unpack(&long.unwrap()).is_err());
        assert!(system::unpack(b"no credential").is_err());
    }

    #[cfg(not(windows))]
    #[test]
    fn other_systems_say_that_they_have_no_dialog() {
        let unsupported = Some(PromptError::Unsupported);
        // Directly, without the lock that the other test holds for a moment.
        assert_eq!(system::prompt_secret("", "", "", None).err(), unsupported);
        assert_eq!(system::confirm("", "", None).err(), unsupported);
    }
}
