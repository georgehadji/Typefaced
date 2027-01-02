//! OS services (adapter layer, implementation plan §5.18): the per-user data folder
//! ([`AppDirs`]), the AI settings with their kill switch ([`AiSettingsFile`]), the audit log
//! ([`AuditFile`]) and the JSON-lines file under both logs of the app ([`JsonLines`]).

mod ai_settings;
mod app_dirs;
mod audit;
mod json_lines;
mod lock;
#[cfg(test)]
mod test_folder;

pub use ai_settings::{AiOff, AiSettings, AiSettingsFile, Budgets, SettingsError};
pub use app_dirs::AppDirs;
pub use audit::AuditFile;
pub use json_lines::JsonLines;
