//! Whether AI may run: the switch for all of it, the projects it is on for, and the budgets
//! (implementation plan §6.7). AI is off until the user turns it on, and off whenever the file
//! does not clearly say that it is on.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::AppDirs;
use crate::lock::{WAIT, lock};

/// The content of the settings file. A name it does not know is an error: a mistyped budget
/// must not leave the default one in force unnoticed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct AiSettings {
    /// The switch for everything: false stops the in-app agent and every MCP server.
    pub enabled: bool,
    /// Canonical paths of the projects AI is on for.
    pub projects: BTreeSet<PathBuf>,
    pub budgets: Budgets,
}

/// Spending limits, in millionths of a US dollar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Budgets {
    /// Most that one task may cost; `null`: the limit of its playbook.
    pub task_micro_usd: Option<u32>,
    /// Most that a calendar month (UTC) may cost.
    pub month_micro_usd: u32,
}

impl Default for Budgets {
    fn default() -> Self {
        Self {
            task_micro_usd: None,
            month_micro_usd: 20_000_000,
        }
    }
}

impl AiSettings {
    /// Turns AI on for `project`, which must exist.
    pub fn allow(&mut self, project: &Path) -> io::Result<()> {
        self.projects.insert(dunce::canonicalize(project)?);
        Ok(())
    }

    /// Turns AI off for `project`. One that cannot be reached now (deleted, on a drive that is
    /// not connected) must be given as it stands in the list; else this is an error, because it
    /// may be in the list under another path.
    pub fn deny(&mut self, project: &Path) -> io::Result<()> {
        let listed = self.projects.remove(&std::path::absolute(project)?);
        match dunce::canonicalize(project) {
            Ok(canonical) => {
                self.projects.remove(&canonical);
                Ok(())
            }
            Err(_) if listed => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn allows(&self, project: &Path) -> bool {
        dunce::canonicalize(project).is_ok_and(|path| self.projects.contains(&path))
    }
}

/// Why AI may not run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AiOff {
    #[error("AI is turned off")]
    Everywhere,
    #[error("AI is not turned on for this project")]
    ForProject,
    #[error("AI is off because its settings cannot be used: {0}")]
    Broken(String),
}

/// Why the settings cannot be read or changed. The texts name no path.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("cannot read the AI settings: {0}")]
    Read(io::Error),
    // serde's own text can quote a path from the file.
    #[error("the AI settings are not valid (line {}, column {})", .0.line(), .0.column())]
    Invalid(serde_json::Error),
    #[error("cannot make this change to the AI settings: {0}")]
    Change(io::Error),
    #[error("cannot write the AI settings: {0}")]
    Write(io::Error),
}

/// The settings file. Nothing is kept in memory, so a change by another process counts at once.
#[derive(Debug, Clone)]
pub struct AiSettingsFile {
    path: PathBuf,
}

impl AiSettingsFile {
    pub fn new(dirs: &AppDirs) -> Self {
        Self {
            path: dirs.ai_settings(),
        }
    }

    /// The settings; without a file the default ones, where AI is off.
    pub fn read(&self) -> Result<AiSettings, SettingsError> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(SettingsError::Invalid),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(AiSettings::default()),
            Err(error) => Err(SettingsError::Read(error)),
        }
    }

    /// Why AI may not run on `project` now, or `None` if it may. Ask before each call and about
    /// once a second while one runs: another process can turn AI off. It reads the file each
    /// time; a time stamp could miss a change, or that the file can no longer be read.
    pub fn revoked(&self, project: &Path) -> Option<AiOff> {
        match self.read() {
            Err(error) => Some(AiOff::Broken(error.to_string())),
            Ok(settings) if !settings.enabled => Some(AiOff::Everywhere),
            Ok(settings) if !settings.allows(project) => Some(AiOff::ForProject),
            Ok(_) => None,
        }
    }

    /// Changes the settings. Two processes that do so at once wait for each other, so neither
    /// change is lost. A file that cannot be read is left as it is, and so is one where `change`
    /// fails.
    pub fn update(
        &self,
        change: impl FnOnce(&mut AiSettings) -> io::Result<()>,
    ) -> Result<(), SettingsError> {
        let write = SettingsError::Write;
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder).map_err(write)?;
        }
        // A file of its own: the settings file is replaced while the lock is held.
        let guard = File::create(self.path.with_extension("lock")).map_err(write)?;
        lock(&guard, WAIT).map_err(write)?;

        let mut settings = self.read()?;
        change(&mut settings).map_err(SettingsError::Change)?;
        let text = serde_json::to_string_pretty(&settings).map_err(|e| write(e.into()))?;
        let temporary = self.path.with_extension("tmp");
        let mut file = File::create(&temporary).map_err(write)?;
        file.write_all(text.as_bytes()).map_err(write)?;
        file.sync_all().map_err(write)?;
        drop(file);
        std::fs::rename(&temporary, &self.path).map_err(write)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_folder::TestFolder;

    /// Settings in `folder`, and a project in it.
    fn setup(folder: &TestFolder) -> (AiSettingsFile, PathBuf) {
        let project = folder.join("a.ufo");
        std::fs::create_dir(&project).unwrap();
        (
            AiSettingsFile::new(&AppDirs::at(folder.join("data"))),
            project,
        )
    }

    fn turn_on(file: &AiSettingsFile, project: &Path) {
        file.update(|settings| {
            settings.enabled = true;
            settings.allow(project)
        })
        .unwrap();
    }

    #[test]
    fn ai_is_off_without_a_file_and_on_only_with_both_switches() {
        let folder = TestFolder::new("settings-switches");
        let (file, project) = setup(&folder);
        assert_eq!(file.revoked(&project), Some(AiOff::Everywhere));
        assert_eq!(file.read().unwrap(), AiSettings::default());

        file.update(|s| s.allow(&project)).unwrap();
        assert_eq!(file.revoked(&project), Some(AiOff::Everywhere));
        turn_on(&file, &project);
        assert_eq!(file.revoked(&project), None);
        // The same project by another path, and another project.
        assert_eq!(file.revoked(&folder.join("data/../a.ufo")), None);
        assert_eq!(file.revoked(&folder), Some(AiOff::ForProject));
        assert_eq!(file.revoked(&folder.join("none")), Some(AiOff::ForProject));

        file.update(|s| s.deny(&project)).unwrap();
        assert_eq!(file.revoked(&project), Some(AiOff::ForProject));
    }

    #[test]
    fn a_change_by_another_process_counts_at_the_next_question() {
        let folder = TestFolder::new("settings-other");
        let (file, project) = setup(&folder);
        turn_on(&file, &project);
        assert_eq!(file.revoked(&project), None);
        let other = AiSettingsFile::new(&AppDirs::at(folder.join("data")));
        other
            .update(|s| {
                s.enabled = false;
                Ok(())
            })
            .unwrap();
        assert_eq!(file.revoked(&project), Some(AiOff::Everywhere));
    }

    #[test]
    fn a_broken_file_means_off_and_is_never_overwritten() {
        let folder = TestFolder::new("settings-broken");
        let (file, project) = setup(&folder);
        turn_on(&file, &project);
        let path = folder.join("data/ai-settings.json");
        for broken in [
            "",
            "{\"enabled\":tr",
            "{\"enabled\":1}",
            "{\"enabled\":true,\"budgets\":{\"monthMicroUsd\":-1}}",
            // A mistyped limit.
            "{\"enabled\":true,\"budgets\":{\"monthUsd\":5}}",
            // A path without its brackets.
            "{\"enabled\":true,\"projects\":\"C:/Users/someone/a.ufo\"}",
        ] {
            std::fs::write(&path, broken).unwrap();
            let Some(AiOff::Broken(why)) = file.revoked(&project) else {
                panic!("AI is on: {broken}");
            };
            assert!(why.contains("line") && !why.contains("someone"), "{why}");
            assert!(matches!(
                file.update(|s| s.allow(&project)),
                Err(SettingsError::Invalid(_))
            ));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
        }
    }

    #[test]
    fn a_file_that_cannot_be_opened_means_off() {
        let folder = TestFolder::new("settings-unreadable");
        let (file, project) = setup(&folder);
        // A folder in its place.
        std::fs::create_dir_all(folder.join("data/ai-settings.json")).unwrap();
        let Some(AiOff::Broken(why)) = file.revoked(&project) else {
            panic!("AI is on");
        };
        assert!(!why.contains("data"), "{why}");
        assert!(matches!(
            file.update(|_| Ok(())),
            Err(SettingsError::Read(_))
        ));
    }

    #[cfg(windows)]
    #[test]
    fn a_file_another_program_has_locked_means_off() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = TestFolder::new("settings-locked");
        let (file, project) = setup(&folder);
        turn_on(&file, &project);
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(folder.join("data/ai-settings.json"))
            .unwrap();
        assert!(matches!(file.revoked(&project), Some(AiOff::Broken(_))));
        drop(held);
        assert_eq!(file.revoked(&project), None);
    }

    #[test]
    fn a_project_that_is_gone_can_be_denied_but_not_allowed() {
        let folder = TestFolder::new("settings-gone");
        let (file, project) = setup(&folder);
        turn_on(&file, &project);
        // The form that is stored, as a user reads it in the file.
        let stored = dunce::canonicalize(&project).unwrap();
        std::fs::remove_dir(&project).unwrap();
        assert!(matches!(
            file.update(|s| s.allow(&project)),
            Err(SettingsError::Change(_))
        ));
        // Not as it stands in the list: an error, not a silent nothing.
        assert!(matches!(
            file.update(|s| s.deny(&folder.join("b.ufo"))),
            Err(SettingsError::Change(_))
        ));
        assert_eq!(file.read().unwrap().projects.len(), 1);
        file.update(|s| s.deny(&stored)).unwrap();
        assert!(file.read().unwrap().projects.is_empty());
    }

    #[test]
    fn changes_at_the_same_time_are_all_kept_and_a_reader_never_sees_half_a_file() {
        let folder = TestFolder::new("settings-threads");
        let (file, project) = setup(&folder);
        turn_on(&file, &project);
        std::thread::scope(|scope| {
            for writer in 0..4 {
                let file = file.clone();
                scope.spawn(move || {
                    for i in 0..10 {
                        let path = PathBuf::from(format!("{writer}-{i}"));
                        file.update(|s| {
                            s.projects.insert(path);
                            Ok(())
                        })
                        .unwrap();
                    }
                });
            }
            for _ in 0..500 {
                assert_eq!(file.revoked(&project), None);
            }
        });
        assert_eq!(file.read().unwrap().projects.len(), 41);
    }

    #[test]
    fn the_file_is_readable_and_missing_fields_get_their_defaults() {
        let settings: AiSettings = serde_json::from_str("{\"enabled\":true}").unwrap();
        assert!(settings.enabled && settings.projects.is_empty());
        assert_eq!(settings.budgets, Budgets::default());
        assert_eq!(
            serde_json::to_value(AiSettings::default()).unwrap(),
            serde_json::json!({
                "enabled": false,
                "projects": [],
                "budgets": {"taskMicroUsd": null, "monthMicroUsd": 20_000_000}
            })
        );
    }
}
