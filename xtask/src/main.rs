//! Repository gates. Run with `cargo xtask <task>`; see `AGENTS.md`.

mod context;
mod corpus;
mod coverage;
mod deps;
mod differential;
mod licenses;
mod tools;
mod tools_json;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use cargo_metadata::{DependencyKind, Metadata, MetadataCommand};

const USAGE: &str = "usage: cargo xtask <check-deps | licenses-npm | coverage | \
     corpus fetch | corpus verify | tools fetch | tools verify | context check | context update | \
     tools-json | differential <ours> <reference>>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["check-deps"] => check_deps(),
        ["licenses-npm"] => licenses_npm(),
        ["coverage"] => run_coverage(),
        ["corpus", "fetch"] => corpus_fetch(),
        ["corpus", "verify"] => corpus_verify(),
        ["tools", "fetch"] => tools_fetch(),
        ["tools", "verify"] => tools_verify(),
        ["differential", ours, theirs] => differential_check(Path::new(ours), Path::new(theirs)),
        ["tools-json"] => tools_json(),
        ["context", "check"] => context_check(),
        ["context", "update"] => context_update(),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn tools_json() -> Result<(), String> {
    let path = workspace_root().join(tools_json::PATH);
    std::fs::write(&path, tools_json::render()?)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn metadata() -> Result<Metadata, String> {
    MetadataCommand::new()
        .manifest_path(workspace_root().join("Cargo.toml"))
        .no_deps()
        .exec()
        .map_err(|e| format!("cargo metadata failed: {e}"))
}

fn workspace_crates(metadata: &Metadata) -> Result<Vec<deps::Crate>, String> {
    metadata
        .workspace_packages()
        .into_iter()
        .map(|package| {
            let manifest = std::fs::read_to_string(&package.manifest_path)
                .map_err(|e| format!("cannot read {}: {e}", package.manifest_path))?;
            let manifest: toml::Table = toml::from_str(&manifest)
                .map_err(|e| format!("cannot parse {}: {e}", package.manifest_path))?;
            Ok(deps::Crate {
                name: package.name.clone(),
                layer: package.metadata["typefaced"]["layer"]
                    .as_str()
                    .map(String::from),
                template_problems: deps::template_problems(&manifest),
                dependencies: package
                    .dependencies
                    .iter()
                    .filter(|d| d.kind != DependencyKind::Development)
                    .map(|d| d.name.clone())
                    .collect(),
            })
        })
        .collect()
}

fn report(violations: &[String]) -> Result<(), String> {
    for violation in violations {
        eprintln!("  {violation}");
    }
    match violations.len() {
        0 => Ok(()),
        n => Err(format!("{n} violation(s)")),
    }
}

fn check_deps() -> Result<(), String> {
    let crates = workspace_crates(&metadata()?)?;
    report(&deps::violations(&crates))?;
    println!("check-deps: {} workspace crates ok", crates.len());
    Ok(())
}

fn licenses_npm() -> Result<(), String> {
    let root = workspace_root();
    let deny = std::fs::read_to_string(root.join("deny.toml"))
        .map_err(|e| format!("cannot read deny.toml: {e}"))?;
    let allowed = licenses::allow_list(&deny)?;
    // pnpm is a `.cmd` shim on Windows, which `Command` does not resolve by itself.
    let pnpm = if cfg!(windows) { "pnpm.cmd" } else { "pnpm" };
    let output = Command::new(pnpm)
        .args(["licenses", "list", "--json", "--prod"])
        .current_dir(&root)
        .output()
        .map_err(|e| format!("cannot run pnpm: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "pnpm licenses list failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let json = String::from_utf8_lossy(&output.stdout);
    report(&licenses::npm_violations(&json, &allowed)?)?;
    println!("licenses-npm: production npm packages ok");
    Ok(())
}

fn run_coverage() -> Result<(), String> {
    let metadata = metadata()?;
    let crates = workspace_crates(&metadata)?;
    report(&deps::violations(&crates))?;
    let root = &metadata.workspace_root;
    let covered = metadata
        .workspace_packages()
        .into_iter()
        .zip(&crates)
        .map(|(package, c)| {
            Ok(coverage::CoveredCrate {
                name: c.name.clone(),
                // check-deps above guarantees every layer parses.
                layer: c
                    .layer
                    .as_deref()
                    .and_then(deps::Layer::parse)
                    .unwrap_or(deps::Layer::Tool),
                dir: coverage::relative_dir(&package.manifest_path, root)?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    let gates = coverage::gates(&covered);
    let run = coverage::llvm_cov_args(&gates);
    if run.is_empty() {
        println!("coverage: no gated crates yet");
        return Ok(());
    }
    cargo(&["llvm-cov", "clean", "--workspace"])?;
    cargo(&run)?;
    let mut failed = Vec::new();
    for gate in gates {
        println!(
            "\ncoverage gate {} (>= {}% lines): {}",
            gate.label,
            gate.min_lines_percent,
            gate.crates.join(", ")
        );
        let min = gate.min_lines_percent.to_string();
        let args = [
            "llvm-cov",
            "report",
            "--fail-under-lines",
            &min,
            "--ignore-filename-regex",
            &gate.ignore_filename_regex,
        ];
        if cargo(&args).is_err() {
            failed.push(gate.label);
        }
    }
    match failed.as_slice() {
        [] => Ok(()),
        labels => Err(format!("coverage below target: {}", labels.join(", "))),
    }
}

fn cargo(args: &[&str]) -> Result<(), String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(&cargo)
        .args(args)
        .current_dir(workspace_root())
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo {} failed ({status})", args.join(" ")))
    }
}

/// Files git tracks, plus untracked files that are not ignored, as `/`-separated paths.
/// Files deleted from the working tree are left out.
fn repo_files() -> Result<Vec<String>, String> {
    let root = workspace_root();
    let args = [
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ];
    let listing = tool(&root, "git", &args)?;
    // `tool` decodes lossily; a replaced character means a path that is not UTF-8.
    if listing.contains(char::REPLACEMENT_CHARACTER) {
        return Err("git lists a path that is not valid UTF-8; rename it".into());
    }
    let files: std::collections::BTreeSet<String> = listing
        .split(char::from(0))
        .filter(|path| !path.is_empty() && root.join(path).is_file())
        .map(String::from)
        .collect();
    Ok(files.into_iter().collect())
}

/// Reads a text file with LF line endings, as the repository stores it.
fn read_text(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path)
        .map(|text| text.replace("\r\n", "\n"))
        .map_err(|e| format!("cannot read {}: {e}", path.display()))
}

fn context_check() -> Result<(), String> {
    let root = workspace_root();
    let files = repo_files()?;
    let texts = files
        .iter()
        .filter(|path| context::is_context(path) || path.ends_with(".rs"))
        .map(|path| Ok((path.clone(), read_text(&root.join(path))?)))
        .collect::<Result<_, String>>()?;
    let tree = context::Tree { files, texts };
    report(&context::violations(&tree))?;
    println!("context: {} files mapped", tree.files.len());
    Ok(())
}

fn context_update() -> Result<(), String> {
    let path = workspace_root().join(context::CONTEXT);
    let text = read_text(&path)?;
    let updated = context::with_file_map(&text, &repo_files()?)?;
    if updated == text {
        println!("context update: the file map is up to date");
        return Ok(());
    }
    std::fs::write(&path, updated).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    println!("context update: file map rewritten; run `cargo xtask context check`");
    Ok(())
}

/// Upper bound for one downloaded archive (1 GiB); the largest pinned one is about 21 MB.
const MAX_ARCHIVE_BYTES: u64 = 1 << 30;

fn corpus_dir() -> PathBuf {
    workspace_root().join("tests").join("corpus")
}

fn corpus_manifest() -> Result<Vec<corpus::Entry>, String> {
    let path = corpus_dir().join("manifest.toml");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    corpus::parse_manifest(&text)
}

fn corpus_fetch() -> Result<(), String> {
    let cache = corpus_dir().join(".cache");
    std::fs::create_dir_all(&cache)
        .map_err(|e| format!("cannot create {}: {e}", cache.display()))?;
    let failures: Vec<String> = corpus_manifest()?
        .iter()
        .filter_map(|entry| fetch_entry(&cache, entry).err())
        .collect();
    report(&failures)?;
    println!("corpus fetch: ok");
    Ok(())
}

fn corpus_verify() -> Result<(), String> {
    let cache = corpus_dir().join(".cache");
    let mut failures = Vec::new();
    for entry in corpus_manifest()? {
        let dir = cache.join(&entry.name);
        let result = if dir.is_dir() {
            tree_digest(&dir).and_then(|actual| corpus::check_digest(&entry, &actual))
        } else {
            Err(format!(
                "corpus {:?} is not fetched: run `cargo xtask corpus fetch`",
                entry.name
            ))
        };
        match result {
            Ok(()) => println!("{}: ok", entry.name),
            Err(e) => failures.push(e),
        }
    }
    report(&failures)?;
    println!("corpus verify: ok");
    Ok(())
}

/// Downloads the pinned archive, extracts only `entry.path` and `entry.extra` into a staging
/// directory, checks the digest and only then replaces the cached copy.
fn fetch_entry(cache: &Path, entry: &corpus::Entry) -> Result<(), String> {
    let dest = cache.join(&entry.name);
    if dest.symlink_metadata().is_ok() {
        match tree_digest(&dest).and_then(|actual| corpus::check_digest(entry, &actual)) {
            Ok(()) => {
                println!("{}: up to date", entry.name);
                return Ok(());
            }
            Err(e) => println!(
                "{}: fetching again because the cache is stale:\n{e}",
                entry.name
            ),
        }
    }
    // Entry names are `[a-z0-9-]+`, so these never collide with another entry.
    let archive = format!("{}.tar.gz", entry.name);
    let staging = cache.join(format!("{}.partial", entry.name));
    remove_dir(&staging)?;
    println!("{}: downloading {}", entry.name, entry.archive_url());
    let result = download_and_extract(cache, entry, &archive);
    // Cleanup failures are not reported: they would hide `result`, and the next
    // download overwrites the archive and removes the staging directory first.
    let _ = std::fs::remove_file(cache.join(&archive));
    if let Err(e) = result {
        let _ = remove_dir(&staging);
        return Err(e);
    }
    remove_dir(&dest)?;
    std::fs::rename(&staging, &dest).map_err(|e| {
        format!(
            "cannot move {} to {}: {e}",
            staging.display(),
            dest.display()
        )
    })?;
    println!("{}: fetched and verified", entry.name);
    Ok(())
}

/// Paths given to curl and tar are relative to `cache`, their working directory:
/// GNU tar would read `C:\...` as a remote host.
fn download_and_extract(cache: &Path, entry: &corpus::Entry, archive: &str) -> Result<(), String> {
    download(cache, &entry.archive_url(), archive)?;
    // `--max-filesize` cannot stop a download without a Content-Length header in
    // older curl versions, so check the size before tar reads the file.
    let size = std::fs::metadata(cache.join(archive))
        .map_err(|e| format!("cannot read {archive}: {e}"))?
        .len();
    if size > MAX_ARCHIVE_BYTES {
        return Err(format!(
            "{archive} is {size} bytes, over the {MAX_ARCHIVE_BYTES}-byte limit"
        ));
    }
    let names = tool(cache, "tar", &["-tzf", archive])?;
    let (members, strip) = corpus::archive_members(entry, names.lines())?;
    let members: Vec<&str> = members.iter().map(String::as_str).collect();
    let listing = [&["-tvzf", archive, "--"], &members[..]].concat();
    corpus::check_entry_types(&tool(cache, "tar", &listing)?)?;
    let staging = format!("{}.partial", entry.name);
    std::fs::create_dir(cache.join(&staging))
        .map_err(|e| format!("cannot create {staging}: {e}"))?;
    let strip = strip.to_string();
    #[rustfmt::skip]
    let tar = [
        "-xzf", archive, "-C", &staging, "--no-same-owner", "--no-same-permissions",
        "--strip-components", &strip, "--",
    ];
    tool(cache, "tar", &[&tar, &members[..]].concat())?;
    let actual = tree_digest(&cache.join(&staging))?;
    corpus::check_digest(entry, &actual)
}

fn tools_dir() -> PathBuf {
    workspace_root().join(".tools")
}

fn check_tool(tool: &tools::Tool) -> Result<(), String> {
    let path = tools_dir().join(tool.name).join(tool.program);
    let program = std::fs::read(&path).map_err(|e| {
        format!(
            "cannot read {}: {e}; run `cargo xtask tools fetch`",
            path.display()
        )
    })?;
    tool.check(&program)
}

fn tools_verify() -> Result<(), String> {
    let failures: Vec<String> = tools::TOOLS
        .iter()
        .filter_map(|tool| check_tool(tool).err())
        .collect();
    report(&failures)?;
    println!("tools verify: ok");
    Ok(())
}

fn tools_fetch() -> Result<(), String> {
    let cache = tools_dir();
    for tool in &tools::TOOLS {
        if check_tool(tool).is_ok() {
            println!("{}: up to date", tool.name);
            continue;
        }
        let folder = cache.join(tool.name);
        std::fs::create_dir_all(&folder)
            .map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
        println!("{}: downloading {}", tool.name, tool.url);
        let archive = format!("{}.7z", tool.name);
        download(&cache, tool.url, &archive)?;
        let bytes = std::fs::read(cache.join(&archive));
        // A leftover archive does no harm: the next download replaces it.
        let _ = std::fs::remove_file(cache.join(&archive));
        let program = tool.unpack(&bytes.map_err(|e| format!("cannot read {archive}: {e}"))?)?;
        let path = folder.join(tool.program);
        std::fs::write(&path, program)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        println!("{}: fetched and verified", tool.name);
    }
    println!("tools fetch: ok");
    Ok(())
}

/// Downloads `url` to the file `name` in `dir`. The path given to curl is relative to `dir`,
/// its working directory.
fn download(dir: &Path, url: &str, name: &str) -> Result<(), String> {
    let max = MAX_ARCHIVE_BYTES.to_string();
    #[rustfmt::skip]
    let curl = [
        "-q", "-fsSL", "--proto", "=https", "--proto-redir", "=https",
        "--connect-timeout", "30", "--max-time", "1800", "--max-filesize", &max,
        "-o", name, url,
    ];
    tool(dir, "curl", &curl).map(drop)
}

/// Runs a tool in `dir` and returns its standard output.
fn tool(dir: &Path, program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "{program} {} failed ({}): {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The corpus digest of the files under `root`. Links (including a linked
/// `root`) and special files are never followed, so nothing outside is read.
fn tree_digest(root: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut files = Vec::new();
    let walk = walkdir::WalkDir::new(root)
        .min_depth(1)
        .follow_root_links(false);
    for item in walk {
        let item = item.map_err(|e| format!("cannot walk {}: {e}", root.display()))?;
        let path = item.path();
        if item.file_type().is_dir() {
            continue;
        }
        if !item.file_type().is_file() {
            return Err(format!(
                "{} is not a regular file (links are not allowed in the corpus)",
                path.display()
            ));
        }
        let relative = path
            .strip_prefix(root)
            .ok()
            .and_then(|p| p.iter().map(|c| c.to_str()).collect::<Option<Vec<_>>>())
            .ok_or_else(|| format!("{} is not a UTF-8 path under the cache", path.display()))?
            .join("/");
        let mut hasher = Sha256::new();
        let mut file = std::fs::File::open(path)
            .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        std::io::copy(&mut file, &mut hasher)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        files.push((relative, format!("{:x}", hasher.finalize())));
    }
    Ok(corpus::digest(&files))
}

fn remove_dir(dir: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("cannot remove {}: {e}", dir.display()))
        }
        _ => Ok(()),
    }
}

/// Compares every font below `reference` with the one at the same path below `ours`.
fn differential_check(ours: &Path, reference: &Path) -> Result<(), String> {
    let read = |path: &Path| {
        std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
    };
    let known = workspace_root().join("tests/differential/known-differences.toml");
    let known = String::from_utf8(read(&known)?).map_err(|e| e.to_string())?;
    let known = differential::parse_known(&known)?;
    let mut found = Vec::new();
    for entry in walkdir::WalkDir::new(reference).sort_by_file_name() {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let relative = path.strip_prefix(reference).map_err(|e| e.to_string())?;
        let differences = differential::compare(&read(&ours.join(relative))?, &read(path)?)
            .map_err(|e| format!("{}: {e}", relative.display()))?;
        println!(
            "{}: {} glyphs differ",
            relative.display(),
            differences.len()
        );
        found.push((
            entry.file_name().to_string_lossy().into_owned(),
            differences,
        ));
    }
    if found.is_empty() {
        return Err(format!("no fonts in {}", reference.display()));
    }
    report(&differential::violations(&found, &known))?;
    println!(
        "differential: {} fonts, {} known differences",
        found.len(),
        known.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn scratch(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xtask-{test}-{}", std::process::id()));
        remove_dir(&dir).unwrap();
        std::fs::create_dir_all(dir.join("a").join("empty")).unwrap();
        dir
    }

    #[test]
    fn tree_digest_hashes_files_by_slash_separated_relative_path() {
        let dir = scratch("tree-digest");
        std::fs::write(dir.join("a").join("b.txt"), "x").unwrap();
        std::fs::write(dir.join("c.txt"), "y").unwrap();
        let sha = |s: &str| format!("{:x}", Sha256::digest(s));
        let expected = corpus::digest(&[("a/b.txt".into(), sha("x")), ("c.txt".into(), sha("y"))]);
        assert_eq!(tree_digest(&dir), Ok(expected));
        remove_dir(&dir).unwrap();
        assert_eq!(
            remove_dir(&dir),
            Ok(()),
            "a missing directory is not an error"
        );
    }

    #[cfg(unix)]
    #[test]
    fn tree_digest_rejects_links() {
        let dir = scratch("tree-digest-link");
        std::os::unix::fs::symlink("/etc/hostname", dir.join("a").join("link")).unwrap();
        assert!(
            tree_digest(&dir)
                .unwrap_err()
                .contains("not a regular file")
        );
        remove_dir(&dir).unwrap();
    }

    #[test]
    #[ignore = "needs corpus: cargo xtask corpus fetch"]
    fn cached_corpus_matches_the_manifest() {
        assert_eq!(corpus_verify(), Ok(()));
    }
}
