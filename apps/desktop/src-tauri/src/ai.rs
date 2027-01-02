//! AI egress commands (ADR-0009): ask for the OpenRouter API key in a native dialog, check and
//! forget it, forward a request through `tf-ai-host` and stream the response over a `Channel`, and abort it.
//! No command takes or returns the key: `tf-ai-host` gives this crate no way to read it.

use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, Runtime, State, WebviewWindow};
use tf_ai_host::{
    CredentialVault, EgressHost, EgressPolicy, ProxyEvent, ProxyRequest, UsageLedger,
};
use tf_platform::{AppDirs, PromptError, Secret, WindowHandle, confirm, prompt_secret};

/// The egress host for the app: production policy and keychain entry, ledger in app data.
pub fn host<R: Runtime>(app: &AppHandle<R>) -> Result<EgressHost, Box<dyn std::error::Error>> {
    let ledger = UsageLedger::new(AppDirs::at(app.path().app_data_dir()?).ai_usage());
    Ok(EgressHost::new(
        EgressPolicy::openrouter(),
        CredentialVault::production()?,
        ledger,
    )?)
}

/// Title of every dialog about the key.
const KEY_DIALOG: &str = "Typefaced: OpenRouter API key";

/// The window's native handle, for a dialog in front of it.
fn handle(window: &WebviewWindow) -> Option<WindowHandle> {
    #[cfg(windows)]
    return window.hwnd().ok().map(|hwnd| hwnd.0 as WindowHandle);
    #[cfg(not(windows))]
    {
        let _ = window;
        None
    }
}

/// Stores what `ask` gives, unless the user cancels. An earlier key is only replaced if
/// `replace` says yes: a dialog that opens while the user types could take the keystrokes for a
/// key. Returns whether a key is stored now.
fn prompt_key(
    vault: &CredentialVault,
    ask: impl FnOnce() -> Result<Option<Secret>, PromptError>,
    replace: impl FnOnce() -> Result<bool, PromptError>,
) -> Result<bool, String> {
    if let Some(key) = ask().map_err(|e| e.to_string())? {
        let stored = vault.has_key().map_err(|e| e.to_string())?;
        if !stored || replace().map_err(|e| e.to_string())? {
            vault.set_key(key.expose()).map_err(|e| e.to_string())?;
        }
    }
    vault.has_key().map_err(|e| e.to_string())
}

/// Deletes the key if there is one and `ask` says yes. Returns whether a key is stored now.
fn forget_key(
    vault: &CredentialVault,
    ask: impl FnOnce() -> Result<bool, PromptError>,
) -> Result<bool, String> {
    if vault.has_key().map_err(|e| e.to_string())? && ask().map_err(|e| e.to_string())? {
        vault.delete_key().map_err(|e| e.to_string())?;
    }
    vault.has_key().map_err(|e| e.to_string())
}

/// Asks for the OpenRouter API key in a native dialog and stores it in the OS keychain.
/// Replacing an earlier key asks once more. The webview never sees it. Returns whether a key
/// is stored now.
#[tauri::command(async)]
#[specta::specta]
pub fn ai_prompt_key(window: WebviewWindow, host: State<'_, EgressHost>) -> Result<bool, String> {
    prompt_key(
        host.vault(),
        || {
            prompt_secret(
                KEY_DIALOG,
                "Paste your OpenRouter API key into the password field. It is kept in Windows \
                 Credential Manager and sent only to openrouter.ai.",
                "OpenRouter",
                handle(&window),
            )
        },
        || {
            confirm(
                KEY_DIALOG,
                "Replace the stored OpenRouter API key with the one you just entered?",
                handle(&window),
            )
        },
    )
}

/// Whether an OpenRouter API key is stored.
#[tauri::command(async)]
#[specta::specta]
pub fn ai_has_key(host: State<'_, EgressHost>) -> Result<bool, String> {
    host.vault().has_key().map_err(|e| e.to_string())
}

/// Deletes the stored OpenRouter API key after a native question. Returns whether a key is
/// stored now.
#[tauri::command(async)]
#[specta::specta]
pub fn ai_forget_key(window: WebviewWindow, host: State<'_, EgressHost>) -> Result<bool, String> {
    forget_key(host.vault(), || {
        confirm(
            KEY_DIALOG,
            "Delete the stored OpenRouter API key from this computer? AI stops working until \
             you enter a key again.",
            handle(&window),
        )
    })
}

/// Forwards one request to OpenRouter with the stored key. `on_event` receives the
/// response head first, then the body chunks, then an end, error or aborted marker. The
/// command itself resolves when the response is over. Failures travel on the channel; the
/// `Result` is there because Tauri requires it for async commands that borrow `State`.
#[tauri::command]
#[specta::specta]
pub async fn ai_fetch(
    host: State<'_, EgressHost>,
    request: ProxyRequest,
    on_event: Channel<ProxyEvent>,
) -> Result<(), String> {
    host.fetch(request, |event| on_event.send(event).is_ok())
        .await;
    Ok(())
}

/// Cancels the in-flight request `request_id`. Returns whether there was one.
#[tauri::command]
#[specta::specta]
pub fn ai_abort(host: State<'_, EgressHost>, request_id: String) -> bool {
    host.abort(&request_id)
}

/// Windows only, like the key store.
#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;

    /// A test-only keychain entry, deleted at the end.
    struct TestVault(CredentialVault);

    impl TestVault {
        fn new(name: &str) -> Self {
            let account = format!("{name}-{}", std::process::id());
            Self(CredentialVault::os("com.typefaced.desktop.test", &account).unwrap())
        }
    }

    impl Drop for TestVault {
        fn drop(&mut self) {
            let _ = self.0.delete_key();
        }
    }

    fn typed(text: &str) -> Result<Option<Secret>, PromptError> {
        Ok(Some(Secret::from(text.to_owned())))
    }

    fn unasked() -> Result<bool, PromptError> {
        panic!("there is nothing to ask")
    }

    #[test]
    fn a_key_is_stored_only_when_the_user_gives_a_valid_one() {
        let TestVault(vault) = &TestVault::new("prompt");
        assert_eq!(prompt_key(vault, || Ok(None), unasked), Ok(false));
        assert!(prompt_key(vault, || typed(""), unasked).is_err());
        assert!(prompt_key(vault, || Err(PromptError::Busy), unasked).is_err());
        assert_eq!(vault.has_key(), Ok(false));
        assert_eq!(prompt_key(vault, || typed("not-real"), unasked), Ok(true));
    }

    #[test]
    fn an_earlier_key_is_replaced_only_after_a_yes() {
        let TestVault(vault) = &TestVault::new("replace");
        prompt_key(vault, || typed("not-real"), unasked).unwrap();
        assert_eq!(prompt_key(vault, || Ok(None), unasked), Ok(true));
        // An invalid key shows whether storing was tried: this crate cannot read the key.
        assert_eq!(prompt_key(vault, || typed("a b"), || Ok(false)), Ok(true));
        assert!(prompt_key(vault, || typed("a b"), || Ok(true)).is_err());
        assert!(prompt_key(vault, || typed("new"), || Err(PromptError::Busy)).is_err());
        assert_eq!(prompt_key(vault, || typed("new"), || Ok(true)), Ok(true));
    }

    #[test]
    fn a_key_is_deleted_only_after_a_yes() {
        let TestVault(vault) = &TestVault::new("forget");
        assert_eq!(forget_key(vault, unasked), Ok(false));
        prompt_key(vault, || typed("not-real"), unasked).unwrap();
        assert_eq!(forget_key(vault, || Ok(false)), Ok(true));
        assert!(forget_key(vault, || Err(PromptError::Busy)).is_err());
        assert_eq!(vault.has_key(), Ok(true));
        assert_eq!(forget_key(vault, || Ok(true)), Ok(false));
    }
}
