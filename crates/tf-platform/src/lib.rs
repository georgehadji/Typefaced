//! OS services (adapter layer, implementation plan §5.18): the per-user data folder
//! ([`AppDirs`]), the AI settings with their kill switch ([`AiSettingsFile`]), the audit log
//! ([`AuditFile`]), the JSON-lines file under both logs of the app ([`JsonLines`]), and the
//! native dialogs for secrets and confirmations ([`prompt_secret`], [`confirm`]).

mod ai_settings;
mod app_dirs;
mod audit;
mod json_lines;
mod lock;
mod prompt;
#[cfg(test)]
mod test_folder;

pub use ai_settings::{AiOff, AiSettings, AiSettingsFile, Budgets, SettingsError};
pub use app_dirs::AppDirs;
pub use audit::AuditFile;
pub use json_lines::JsonLines;
pub use prompt::{PromptError, Secret, WindowHandle, confirm, prompt_secret};
