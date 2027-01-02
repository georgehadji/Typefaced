//! Includes: feature code may only pull in files from the project folder or from a shared
//! folder the caller names. fontc follows an `include` to any path and quotes the file it
//! finds in its error message.
//!
//! [`FeatureFiles::load`] finds each file as fontc does, with fea-rs, but follows it only once
//! its real path (links resolved) is known to be inside. [`check`] then reports the rest.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use fea_rs::Kind;
use fea_rs::parse::{FileSystemResolver, SourceLoadError, SourceResolver, parse_root};

use tf_qa::export::{Measured, Node, measure};

use super::Finding;

/// The most feature code, in bytes, that is read from all files together, and that one file
/// may expand to with its includes.
const MAX_BYTES: u64 = 16 << 20;
/// The most feature files that are read.
const MAX_FILES: usize = 10_000;

/// The feature files of a project and how they include each other.
pub(crate) struct FeatureFiles {
    files: Vec<PathBuf>,
    /// The text of each file, with the path in every include replaced by [`copy_name`].
    copies: Vec<String>,
    /// For `files`, in bytes. A file that was not read has none and includes nothing.
    graph: Measured,
    problems: Vec<(PathBuf, Problem)>,
}

/// Why a file was not read, or cannot be.
enum Problem {
    /// The path as written, outside of the folders (shown in the message).
    Outside(PathBuf, Vec<PathBuf>),
    Missing(PathBuf),
    NotAFile(PathBuf),
    Unreadable(std::io::Error),
    SharedFolder(std::io::Error),
    TooMuch,
}

/// A feature file to read: the folder its includes are relative to first, and its path.
type Key = (PathBuf, PathBuf);

struct Loader {
    /// The real paths of the folders that files may come from.
    allowed: Vec<PathBuf>,
    /// The same folders as the user wrote them.
    folders: Vec<PathBuf>,
    /// The bytes left to read; `None` once there is too much.
    left: Option<u64>,
    numbers: HashMap<Key, usize>,
    queue: Vec<Key>,
    /// The text of the first files, where it is not on disk.
    texts: Vec<Arc<str>>,
    problems: Vec<(PathBuf, Problem)>,
}

impl FeatureFiles {
    /// Reads `features.fea` of every UFO in `ufos` and the files they include. `folder` holds
    /// the source, `shared` is another folder that files may come from.
    pub fn load(ufos: &[PathBuf], folder: &Path, shared: Option<&Path>) -> Self {
        let mut loader = Loader::new(Some(folder), shared);
        for ufo in ufos {
            loader.add_root(ufo);
        }
        loader.read_all()
    }

    /// As [`Self::load`], for feature code that is not on disk: for each UFO, where it would be
    /// and its feature code. They are the first files, in this order.
    pub fn load_texts(
        ufos: Vec<(PathBuf, Arc<str>)>,
        folder: Option<&Path>,
        shared: Option<&Path>,
    ) -> Self {
        let mut loader = Loader::new(folder, shared);
        for (ufo, text) in ufos {
            let root = ufo.parent().unwrap_or(Path::new("")).to_path_buf();
            loader.queue.push((root, ufo.join("features.fea")));
            loader.texts.push(text);
        }
        loader.read_all()
    }

    /// The text of each file, for a project where the file with the number `n` is at
    /// [`copy_name`]`(n)` next to the UFOs.
    pub fn into_copies(self) -> Vec<String> {
        self.copies
    }
}

/// Where the copy of a file is, relative to the folder that holds the UFOs.
pub(crate) fn copy_name(number: usize) -> String {
    format!("typefaced-includes/{number}.fea")
}

impl Loader {
    fn new(folder: Option<&Path>, shared: Option<&Path>) -> Self {
        let mut loader = Loader {
            allowed: Vec::new(),
            folders: Vec::new(),
            left: Some(MAX_BYTES),
            numbers: HashMap::new(),
            queue: Vec::new(),
            texts: Vec::new(),
            problems: Vec::new(),
        };
        // The path of a source in the current folder has an empty parent.
        let folder = folder.map(|folder| match folder.as_os_str().is_empty() {
            true => Path::new("."),
            false => folder,
        });
        for folder in [folder, shared].into_iter().flatten() {
            match folder.canonicalize() {
                Ok(real) => {
                    loader.allowed.push(real);
                    loader.folders.push(folder.to_path_buf());
                }
                Err(error) => {
                    let problem = Problem::SharedFolder(error);
                    loader.problems.push((folder.to_path_buf(), problem));
                }
            }
        }
        loader
    }

    /// Queues the `features.fea` of a UFO, if it has one.
    fn add_root(&mut self, ufo: &Path) {
        let path = ufo.join("features.fea");
        if !path.is_file() {
            return;
        }
        // A UFO may lie outside the folder (a designspace can name any). Its own feature file
        // is then still its own, unless it is a link that leads out.
        let inside_ufo = match (path.canonicalize(), ufo.canonicalize()) {
            (Ok(file), Ok(ufo)) => file.starts_with(ufo),
            _ => false,
        };
        if inside_ufo || self.is_allowed(&path) {
            // fontc resolves includes against the folder that holds the UFO.
            let root = ufo.parent().unwrap_or(Path::new("")).to_path_buf();
            self.number((root, path));
        } else {
            let written = PathBuf::from("features.fea");
            let problem = Problem::Outside(written, self.folders.clone());
            self.problems.push((path, problem));
        }
    }

    /// Whether the real file at `path` is in an allowed folder.
    fn is_allowed(&self, path: &Path) -> bool {
        path.canonicalize()
            .is_ok_and(|real| self.allowed.iter().any(|folder| real.starts_with(folder)))
    }

    /// Whether `path` is in an allowed folder as far as its text says. Asks the disk nothing.
    fn may_hold(&self, path: &Path) -> bool {
        let path = without_dots(path);
        let mut folders = self.folders.iter().map(|folder| without_dots(folder));
        path.is_some_and(|path| {
            folders.any(|folder| folder.is_some_and(|folder| path.starts_with(folder)))
                || self.allowed.iter().any(|folder| path.starts_with(folder))
        })
    }

    /// The number of a file, which is queued to be read the first time.
    fn number(&mut self, key: Key) -> usize {
        let next = self.queue.len();
        *self.numbers.entry(key).or_insert_with_key(|key| {
            self.queue.push(key.clone());
            next
        })
    }

    fn read_all(mut self) -> FeatureFiles {
        let mut files = Vec::new();
        let mut nodes = Vec::new();
        let mut copies = Vec::new();
        // `queue` keeps every file, in the order of their numbers.
        while let Some((root, path)) = self.queue.get(files.len()).cloned() {
            let (node, copy) = self.read(files.len(), &root, &path);
            nodes.push(node);
            copies.push(copy);
            files.push(path);
        }
        FeatureFiles {
            files,
            copies,
            graph: measure(nodes),
            problems: self.problems,
        }
    }

    /// Reads one file and numbers the files it includes. Returns its copy as well.
    fn read(&mut self, number: usize, root: &Path, path: &Path) -> (Node, String) {
        let given = self.texts.get(number).cloned();
        let size = match &given {
            Some(text) => u64::try_from(text.len()).unwrap_or(u64::MAX),
            None => match path.metadata() {
                Ok(metadata) => metadata.len(),
                Err(error) => return self.unread(path, Problem::Unreadable(error)),
            },
        };
        let Some(left) = self.left else {
            // The one message is about all files together.
            return Default::default();
        };
        self.left = left.checked_sub(size);
        if self.left.is_none() || self.queue.len() > MAX_FILES {
            self.left = None;
            return self.unread(path, Problem::TooMuch);
        }
        let text = match given.map_or_else(|| std::fs::read_to_string(path).map(Arc::from), Ok) {
            Ok(text) => text,
            Err(error) => return self.unread(path, Problem::Unreadable(error)),
        };
        let mut copy = String::with_capacity(text.len());
        let mut copied = 0;
        let mut uses: BTreeMap<usize, u64> = BTreeMap::new();
        for (place, written) in includes_of(&text) {
            match self.find(root, path, &written) {
                Ok(found) => {
                    let number = self.number((root.to_path_buf(), found));
                    *uses.entry(number).or_default() += 1;
                    copy.push_str(&text[copied..place.start]);
                    copy.push_str(&copy_name(number));
                    copied = place.end;
                }
                Err(problem) => self.problems.push((path.to_path_buf(), problem)),
            }
        }
        copy.push_str(&text[copied..]);
        let node = Node {
            own: size,
            uses: uses.into_iter().collect(),
        };
        (node, copy)
    }

    fn unread(&mut self, path: &Path, problem: Problem) -> (Node, String) {
        self.problems.push((path.to_path_buf(), problem));
        Default::default()
    }

    /// The file that `include(written)` in the file `including` names.
    fn find(&self, root: &Path, including: &Path, written: &Path) -> Result<PathBuf, Problem> {
        let outside = || Problem::Outside(written.to_path_buf(), self.folders.clone());
        // The places fea-rs looks in, in its order. It panics when it joins a path that
        // climbs above `/` or names a drive, so such a path must not reach it.
        let parent = including.parent().unwrap_or(Path::new(""));
        let bases = [root, parent];
        // Before the disk is asked anything: the answer would tell whether the file exists, and
        // on Windows, to ask for `//server/share/file` signs in to that server.
        let inside = bases.map(|base| self.may_hold(&base.join(written)));
        let missing = || match inside {
            [true, true] => Problem::Missing(written.to_path_buf()),
            // A font that was never saved has no folder to name.
            _ if self.folders.is_empty() => Problem::Missing(written.to_path_buf()),
            _ => outside(),
        };
        if inside == [false, false] {
            return Err(missing());
        }
        let base = bases.into_iter().find(|base| base.join(written).exists());
        if written.is_relative() && base.is_some_and(|base| leaves_the_disk(base, written)) {
            return Err(outside());
        }
        let found =
            FileSystemResolver::new(root.to_path_buf()).resolve_raw_path(written, Some(including));
        if !found.exists() {
            return Err(missing());
        }
        if !self.is_allowed(&found) {
            return Err(outside());
        }
        // Opening a pipe or a device could wait forever.
        if !found.is_file() {
            return Err(Problem::NotAFile(written.to_path_buf()));
        }
        Ok(found)
    }
}

/// The absolute path of `path` with every `..` taken from its text, links unseen.
fn without_dots(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in std::path::absolute(path).ok()?.components() {
        match part {
            Component::ParentDir => drop(out.pop()),
            part => out.push(part),
        }
    }
    Some(out)
}

/// Whether joining `path` to `base` name by name climbs above the root of the disk, or meets a
/// part that is no name (a Windows drive).
fn leaves_the_disk(base: &Path, path: &Path) -> bool {
    let is_name = |part: &Component| matches!(part, Component::Normal(_));
    let mut depth = base.components().filter(is_name).count();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::Normal(_) => depth += 1,
            Component::ParentDir if depth > 0 => depth -= 1,
            // A relative base can climb as far as it likes: `..` stays in the path.
            Component::ParentDir => return base.has_root(),
            Component::RootDir | Component::Prefix(_) => return true,
        }
    }
    false
}

/// The paths in the `include` statements of `text`, as written, and where they are.
///
/// What fontc reads as an include depends on where the file is included, because fea-rs skips
/// some tokens after a syntax error. So this takes the path after every `include(`, wherever
/// it is: it may find more than fontc follows, never less.
fn includes_of(text: &Arc<str>) -> Vec<(Range<usize>, PathBuf)> {
    let file = Path::new("features");
    let text = text.clone();
    // Parses this file alone: no include is opened here.
    let only_this = move |path: &Path| match path == file {
        true => Ok(text.clone()),
        false => Err(SourceLoadError::new(path.to_path_buf(), "not opened")),
    };
    let Ok((tree, _)) = parse_root(file.to_path_buf(), None, Box::new(only_this)) else {
        return Vec::new();
    };
    tree.root()
        .iter_tokens()
        .filter(|token| token.kind == Kind::Path)
        .map(|token| (token.range(), PathBuf::from(token.text.trim_ascii())))
        .collect()
}

/// Reports the files that were not read, and the includes that loop or multiply.
pub(crate) fn check(features: &FeatureFiles, out: &mut Vec<Finding>) {
    out.extend(features.problems.iter().map(|(path, p)| p.finding(path)));

    let name = |file: usize| match features.files.get(file) {
        Some(path) => path.display().to_string(),
        None => String::new(),
    };
    let mut report = |file: usize, problem: String, fix: &str| {
        out.push(Finding {
            source: features.files.get(file).cloned().unwrap_or_default(),
            glyph: None,
            problem,
            fix: fix.into(),
            outside_project: false,
        });
    };
    for found in &features.graph.loops {
        if let Some(&first) = found.nodes.first() {
            let problem = format!("it includes itself ({})", found.text(name));
            report(first, problem, "Remove one of these include statements");
        }
    }
    for file in features.graph.first_over(MAX_BYTES) {
        let problem = format!("with its includes it is larger than {MAX_BYTES} bytes");
        report(file, problem, "Include each file once");
    }
}

impl Problem {
    fn finding(&self, file: &Path) -> Finding {
        let (problem, fix) = match self {
            Self::Outside(written, folders) => {
                let folders: Vec<String> = folders.iter().map(|f| format!("{f:?}")).collect();
                (
                    format!(
                        "it reads {written:?}, a file outside the folder {}",
                        folders.join(" and ")
                    ),
                    "Copy that file into the folder, or name its folder as the shared feature \
                     folder if you trust this font",
                )
            }
            Self::Missing(written) => (
                format!("it includes {written:?}, which cannot be found"),
                "Correct the path, or add the file",
            ),
            Self::NotAFile(written) => (
                format!("it includes {written:?}, which is not a file"),
                "Correct the path",
            ),
            Self::Unreadable(error) => (
                format!("it cannot be read: {error}"),
                "Repair this file, or remove it from the font",
            ),
            Self::SharedFolder(error) => (
                format!("this folder for feature files cannot be opened: {error}"),
                "Name a folder that exists",
            ),
            Self::TooMuch => (
                format!("the feature files hold more than {MAX_BYTES} bytes or {MAX_FILES} files"),
                "Remove feature code the font does not need",
            ),
        };
        Finding {
            source: file.to_path_buf(),
            glyph: None,
            problem,
            fix: fix.into(),
            outside_project: matches!(self, Self::Outside(..)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeSet;
    use std::rc::Rc;

    use super::*;

    /// The paths fea-rs itself follows from `features.fea`, where every path it includes
    /// leads to a file with the text `included`.
    fn followed(text: &str, included: &str) -> BTreeSet<PathBuf> {
        struct Spy {
            text: Arc<str>,
            included: Arc<str>,
            opened: Rc<RefCell<BTreeSet<PathBuf>>>,
        }
        impl SourceResolver for Spy {
            fn get_contents(&self, path: &Path) -> Result<Arc<str>, SourceLoadError> {
                if path == Path::new("features.fea") {
                    return Ok(self.text.clone());
                }
                self.opened.borrow_mut().insert(path.to_path_buf());
                Ok(self.included.clone())
            }
        }
        let opened = Rc::new(RefCell::new(BTreeSet::new()));
        let spy = Spy {
            text: text.into(),
            included: included.into(),
            opened: opened.clone(),
        };
        // The files are opened before the step that can panic (joining the trees).
        let parse = move || parse_root("features.fea".into(), None, Box::new(spy)).is_ok();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(parse));
        opened.borrow().clone()
    }

    #[test]
    fn every_path_that_fea_rs_follows_is_found() {
        // Pieces that put an include in every kind of place, valid or not.
        let pieces = [
            "include(a.fea);",
            "include ( b c.fea )",
            "include(../d.fea",
            "include(\n/e\n);",
            "include;",
            "feature liga {",
            "} liga;",
            "lookup x {",
            "} x;",
            "table OS/2 {",
            "} OS/2;",
            "anon z {",
            "} z;",
            "sub A by B;",
            "sub A",
            "pos A 1;",
            "@c = [A",
            "];",
            "\"",
            "# comment\n",
            "\n",
            "\\",
            "markClass",
            "}",
            "{",
        ];
        // A fixed pseudo-random sequence (Numerical Recipes' generator).
        let mut seed = 1_u32;
        let mut pick = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            pieces[(seed >> 16) as usize % pieces.len()]
        };
        let mut checked = 0;
        for _ in 0..3000 {
            let text: Vec<&str> = (0..8).map(|_| pick()).collect();
            let text = text.join(" ");
            let included: Vec<&str> = (0..4).map(|_| pick()).collect();
            let included = included.join(" ");

            // fea-rs panics on a few broken texts. Then the compile ends before fontc runs.
            let paths = |text: &str| {
                let found = includes_of(&text.into()).into_iter();
                found.map(|(_, path)| path).collect::<Vec<_>>()
            };
            let all = || [paths(&text), paths(&included)].concat();
            let Ok(found) = std::panic::catch_unwind(all) else {
                continue;
            };
            let found: BTreeSet<PathBuf> = found.into_iter().collect();
            checked += 1;

            let followed = followed(&text, &included);
            assert!(
                followed.is_subset(&found),
                "{followed:?} in {text:?} and {included:?}, found {found:?}"
            );
        }
        assert!(checked > 2000, "only {checked} texts were checked");
    }

    #[test]
    fn includes_in_comments_and_strings_are_not_found() {
        let text = "# include(a.fea);\nname 1 \"include(b.fea)\";\n include( c.fea );";

        let found = includes_of(&text.into());

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1, PathBuf::from("c.fea"));
        assert_eq!(text[found[0].0.clone()].trim(), "c.fea");
    }

    #[test]
    fn a_path_that_climbs_above_the_root_is_noticed() {
        let base = Path::new("/a/b");
        assert!(!leaves_the_disk(base, Path::new("../../c")));
        assert!(leaves_the_disk(base, Path::new("../../../c")));
        assert!(!leaves_the_disk(base, Path::new("./c/../../../d")));
        assert!(!leaves_the_disk(Path::new("a"), Path::new("../../c")));
    }
}
