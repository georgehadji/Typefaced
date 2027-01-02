//! `tools-json`: the agent tools and the playbook table of `tf_commands::tools` as JSON, for
//! `packages/ai`. A test fails when the committed file is old.

use serde_json::json;
use tf_commands::tools;

/// The written file, from the workspace root.
pub const PATH: &str = "packages/ai/src/generated/tools.json";

/// The file's text: keys sorted, so that it does not depend on `serde_json`'s map features.
pub fn render() -> Result<String, String> {
    let mut value = json!({ "tools": tools::tools(), "playbooks": tools::playbooks() });
    value.sort_all_objects();
    let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
    Ok(text + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_committed_file_is_up_to_date() {
        let committed = std::fs::read_to_string(crate::workspace_root().join(PATH));
        assert!(
            committed.is_ok_and(|text| text == render().unwrap()),
            "{PATH} is old: run `cargo xtask tools-json` and commit it"
        );
    }
}
