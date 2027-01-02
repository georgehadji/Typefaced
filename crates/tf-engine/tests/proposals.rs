//! Proposals in files (M3 Step 5), on real projects through `tf-io`: what is accepted equals the
//! same edits made directly, a project that changed is refused, and so is a forged file.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use tf_commands::command::{
    DocSave, FeaturesSetCode, FontSetInfo, GlyphCreate, GlyphDelete, GlyphId, GlyphRename,
    GlyphSetCodepoints, GlyphSetOutline, GlyphSetWidth, InfoField, InfoValue, KerningPair,
    KerningSetPairs, LayerId, SourceId,
};
use tf_commands::packed::PackedOutline;
use tf_commands::sandbox::{Change, DiffLine};
use tf_commands::{Command, CommandError, ErrorCode};
use tf_engine::agent::{AgentSession, Caller, Limits, Setup};
use tf_engine::proposal::{self, Accepted, ProposalFile};
use tf_engine::{Engine, ExecCtx, Origin};
use tf_io::{ProposalFolder, Repository};
use tf_model::Font;
use tf_ports::{
    AuditEntry, AuditLog, FontRepository, Format, Loaded, PortError, ProposalStore, Saved,
    SessionId,
};

const DESIGNSPACE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<designspace format="5.0">
  <axes>
    <axis tag="wght" name="Weight" minimum="400" maximum="900" default="400"/>
  </axes>
  <sources>
    <source filename="masters/Light.ufo" name="Light">
      <location><dimension name="Weight" xvalue="400"/></location>
    </source>
    <source filename="masters/Bold.ufo" name="Bold">
      <location><dimension name="Weight" xvalue="900"/></location>
    </source>
  </sources>
</designspace>
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tf-proposal-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn store(&self) -> ProposalFolder {
        ProposalFolder::new(self.0.join("proposals"))
    }

    fn repository(&self) -> Repository {
        Repository::new(self.0.join("work"), Some(self.0.join("locks")), "0.1.0")
    }

    fn engine(&self) -> Engine {
        Engine::new().with_repository(Arc::new(self.repository()))
    }

    /// `min.ufo` in the folder `name`.
    fn ufo(&self, name: &str) -> String {
        let to = self.0.join(name).join("min.ufo");
        copy(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/min.ufo"),
            &to,
        );
        text(&to)
    }

    /// A designspace with two masters in the folder `name`.
    fn designspace(&self, name: &str) -> String {
        let ufo = PathBuf::from(self.ufo("source"));
        let root = self.0.join(name);
        copy(&ufo, &root.join("masters/Light.ufo"));
        copy(&ufo, &root.join("masters/Bold.ufo"));
        let path = root.join("min.designspace");
        std::fs::write(&path, DESIGNSPACE).unwrap();
        text(&path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Every file of the project at `path`, by its place in the project's folder.
fn files(path: &str) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, found);
            } else {
                let name = text(path.strip_prefix(root).unwrap());
                found.insert(name, std::fs::read(&path).unwrap());
            }
        }
    }
    let root = Path::new(path).parent().unwrap();
    let mut found = BTreeMap::new();
    walk(root, root, &mut found);
    found
}

fn create(name: &str) -> Command {
    Command::GlyphCreate(GlyphCreate {
        name: name.into(),
        codepoints: vec![],
        width: 500.0,
    })
}

fn family(name: &str) -> Command {
    Command::FontSetInfo(FontSetInfo {
        source: None,
        fields: vec![InfoField {
            key: "familyName".into(),
            value: Some(InfoValue::String(name.into())),
        }],
    })
}

fn features(text: &str) -> Command {
    Command::FeaturesSetCode(FeaturesSetCode {
        source: None,
        text: text.into(),
    })
}

/// Keeps a proposal of `commands` for the project at `path`.
fn propose(dir: &TempDir, path: &str, commands: Vec<Command>) -> String {
    let (_, base) = proposal::open(&dir.engine(), path).unwrap();
    let file = ProposalFile::new(
        7,
        "a client".into(),
        path.into(),
        "Did it".into(),
        base,
        commands,
    );
    proposal::write(&dir.store(), &file).unwrap()
}

fn accept(dir: &TempDir, id: &str) -> Result<Accepted, CommandError> {
    proposal::accept(&dir.engine(), &dir.store(), id, |_| true)
}

fn code<T: std::fmt::Debug>(result: Result<T, CommandError>) -> ErrorCode {
    result.unwrap_err().code
}

struct NoLog;

impl AuditLog for NoLog {
    fn record(&self, _: &AuditEntry<'_>) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn what_is_accepted_equals_the_same_edits_made_directly() {
    let dir = TempDir::new();
    for (path, direct) in [
        (dir.ufo("a"), dir.ufo("b")),
        (dir.designspace("c"), dir.designspace("d")),
    ] {
        let engine = dir.engine();
        let (created, base) = proposal::open(&engine, &path).unwrap();
        let mut session = AgentSession::new(
            created.handle.clone(),
            Setup {
                caller: Caller::Mcp {
                    client: 1,
                    name: "a client".into(),
                },
                project: PathBuf::from(&path),
                label: "changes".into(),
                tools: None,
                audit: Arc::new(NoLog),
                allowed: Arc::new(|| true),
                limits: Limits::default(),
            },
        )
        .unwrap();
        let glyph = json!({ "name": "f_i", "codepoints": [], "width": 510.0 });
        let code = json!({ "source": null, "text": "feature liga { sub A O by f_i; } liga;" });
        for (tool, args) in [
            ("glyph_create", glyph.clone()),
            // Refused: it must leave no trace in the proposal.
            ("glyph_create", glyph),
            ("features_setCode", code),
            ("glyph_rename", json!({ "id": 5, "name": "blank" })),
            ("glyph_delete", json!({ "ids": [2] })),
        ] {
            session.call(tool, args);
        }
        let found = session.finish("Added a ligature".into()).unwrap().unwrap();
        assert_eq!(found.commands.len(), 4);
        let commands = found.commands;
        drop((session, created));

        let store = dir.store();
        let file = ProposalFile::new(
            7,
            "a client".into(),
            path.clone(),
            found.summary,
            base,
            commands.clone(),
        );
        let id = proposal::write(&store, &file).unwrap();
        assert_eq!(accept(&dir, &id).unwrap(), Accepted::Saved(vec![]));
        assert!(store.list().unwrap().is_empty());

        let (created, _) = proposal::open(&engine, &direct).unwrap();
        let cli = ExecCtx::new(Origin::Cli, 0);
        for command in commands.iter().chain([&Command::DocSave(DocSave {})]) {
            created.handle.execute(&cli, command).unwrap();
        }
        assert!(files(&path) == files(&direct));
        assert!(
            files(&path)
                .values()
                .any(|file| { String::from_utf8_lossy(file).contains("sub A O by f_i") })
        );
    }
}

#[test]
fn a_review_says_what_changes_with_deletions_first() {
    let dir = TempDir::new();
    let path = dir.designspace("a");
    let id = propose(
        &dir,
        &path,
        vec![
            create("f_i"),
            family("New"),
            features("# one"),
            Command::KerningSetPairs(KerningSetPairs {
                source: Some(SourceId(1)),
                pairs: vec![KerningPair {
                    left: "A".into(),
                    right: "O".into(),
                    value: -20.5,
                }],
            }),
            Command::GlyphRename(GlyphRename {
                id: GlyphId(5),
                name: "blank".into(),
            }),
            Command::GlyphDelete(GlyphDelete {
                ids: vec![GlyphId(2)],
            }),
        ],
    );
    let before = files(&path);
    let review = proposal::show(&dir.engine(), &dir.store(), &id).unwrap();
    assert!(before == files(&path));
    assert_eq!((review.client.as_str(), review.created_ms), ("a client", 7));
    assert_eq!(review.summary, "Did it");

    let first = &review.changes[0];
    assert!(first.what.starts_with("glyph Aacute"), "{first:?}");
    assert_eq!(first.change, Change::Removed);
    let rows: Vec<(&str, Option<&str>, Option<&str>)> = review.changes[1..]
        .iter()
        .map(|c| (c.what.as_str(), c.before.as_deref(), c.after.as_deref()))
        .collect();
    for row in [
        ("glyph f_i", None, None),
        ("glyph space", Some("space"), Some("blank")),
        (
            "font info familyName in Light",
            Some("Typefaced Test"),
            Some("New"),
        ),
        ("kerning A O in Bold", None, Some("-20.5")),
        ("feature code in Light", None, None),
    ] {
        assert!(rows.contains(&row), "{row:?} in {rows:?}");
    }
    let code = review.changes.iter().find(|c| !c.lines.is_empty()).unwrap();
    assert_eq!(
        code.lines,
        [DiffLine::Added {
            line: 1,
            text: "# one".into()
        }]
    );
}

#[test]
fn a_project_with_one_other_byte_is_refused() {
    let dir = TempDir::new();
    let path = dir.designspace("a");
    let root = Path::new(&path).parent().unwrap();
    let id = propose(&dir, &path, vec![create("f_i")]);
    for file in [
        "min.designspace",
        "masters/Light.ufo/fontinfo.plist",
        "masters/Bold.ufo/glyphs/A_.glif",
    ] {
        let file = root.join(file);
        let original = std::fs::read(&file).unwrap();
        let mut other = original.clone();
        // A space after the last tag.
        other.push(b' ');
        std::fs::write(&file, &other).unwrap();
        assert_eq!(code(accept(&dir, &id)), ErrorCode::StaleBase, "{file:?}");

        std::fs::write(&file, &original).unwrap();
        let late = proposal::accept(&dir.engine(), &dir.store(), &id, |_| {
            std::fs::write(&file, &other).unwrap();
            true
        });
        assert_eq!(code(late), ErrorCode::StaleBase, "{file:?}");
        std::fs::write(&file, &original).unwrap();
    }
    assert!(matches!(accept(&dir, &id), Ok(Accepted::Saved(_))));
}

#[test]
fn a_no_changes_nothing_and_keeps_the_proposal() {
    let dir = TempDir::new();
    let path = dir.ufo("a");
    let id = propose(&dir, &path, vec![create("f_i")]);
    let before = files(&path);
    let said = proposal::accept(&dir.engine(), &dir.store(), &id, |_| false);
    assert_eq!(said, Ok(Accepted::Declined));
    assert!(before == files(&path));
    assert_eq!(dir.store().list().unwrap(), [id]);
}

#[test]
fn a_review_says_what_changes_in_each_layer_of_a_glyph() {
    let dir = TempDir::new();
    let path = dir.designspace("a");
    let (created, _) = proposal::open(&dir.engine(), &path).unwrap();
    let font = &created.handle.snapshot().font;
    let id_of = |name: &str| GlyphId(font.glyphs().id_of(name).unwrap().0);
    let bold = font.source(tf_model::SourceId(1)).unwrap().layers[0].id;
    let layer = LayerId(bold.0);
    let id = propose(
        &dir,
        &path,
        vec![
            create("new glyph"),
            Command::GlyphSetWidth(GlyphSetWidth {
                id: id_of("O"),
                layer,
                width: 1.0,
            }),
            Command::GlyphSetOutline(GlyphSetOutline {
                id: id_of("A"),
                layer,
                outline: PackedOutline::default(),
            }),
            Command::GlyphSetCodepoints(GlyphSetCodepoints {
                id: id_of("A"),
                codepoints: vec![],
            }),
        ],
    );
    drop(created);
    let review = proposal::show(&dir.engine(), &dir.store(), &id).unwrap();
    // What loses something comes before the rest.
    let first = &review.changes[0];
    assert_eq!((first.what.as_str(), first.loses()), ("glyph A", true));
    let detail = |what: &str| first.details.iter().find(|d| d.what == what);
    let outline = detail("outline in Bold").unwrap();
    assert!(outline.before.as_ref().unwrap().contains(" contours, "));
    assert_eq!(outline.after, None);
    assert_eq!(detail("outline in Light"), None);
    let code = detail("code points in Light").unwrap();
    assert_eq!(code.before.as_deref(), Some("U+0041"));

    let find = |what: &str| review.changes.iter().find(|c| c.what == what).unwrap();
    let [width] = &find("glyph O").details[..] else {
        panic!("{review:?}");
    };
    assert_eq!(width.what, "width in Bold");
    assert_eq!(width.after.as_deref(), Some("1"));
    let new = find("glyph \"new glyph\"");
    assert!(
        new.details
            .iter()
            .any(|d| d.after.as_deref() == Some("500"))
    );
    assert!(!new.loses());
}

#[test]
fn a_long_list_is_shown_by_what_differs() {
    let dir = TempDir::new();
    let path = dir.ufo("a");
    let names: String = (0..60)
        .map(|n| format!("<string>glyph{n}</string>"))
        .collect();
    let lib = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>public.glyphOrder</key><array><string>space</string>{names}</array></dict></plist>"
    );
    std::fs::write(Path::new(&path).join("lib.plist"), lib).unwrap();
    let rename = Command::GlyphRename(GlyphRename {
        id: GlyphId(5),
        name: "blank".into(),
    });
    let id = propose(&dir, &path, vec![rename]);
    let review = proposal::show(&dir.engine(), &dir.store(), &id).unwrap();
    let order = review
        .changes
        .iter()
        .find(|c| c.what == "lib entry public.glyphOrder")
        .unwrap();
    assert!(
        order
            .before
            .as_ref()
            .unwrap()
            .ends_with(" items, with space")
    );
    assert!(
        order
            .after
            .as_ref()
            .unwrap()
            .ends_with(" items, with blank")
    );
}

/// A repository whose projects are of a newer version.
struct Newer(Repository);

impl FontRepository for Newer {
    fn load(&self, path: &str) -> Result<Loaded, PortError> {
        self.0.load(path).map(|loaded| Loaded {
            read_only: true,
            ..loaded
        })
    }

    fn fingerprint(&self, path: &str) -> Result<String, PortError> {
        self.0.fingerprint(path)
    }

    fn save(&self, _: SessionId, _: &Font, _: bool) -> Result<Vec<String>, PortError> {
        unreachable!("a read-only project is not saved")
    }

    fn save_as(
        &self,
        _: Option<SessionId>,
        _: &Font,
        _: Format,
        _: &str,
        _: bool,
    ) -> Result<Saved, PortError> {
        unreachable!("a proposal is not saved elsewhere")
    }

    fn resume(&self, path: &str, saved: &Font) -> Result<SessionId, PortError> {
        self.0.resume(path, saved)
    }

    fn close(&self, session: SessionId) {
        self.0.close(session);
    }
}

#[test]
fn a_project_of_a_newer_version_is_refused_without_a_question() {
    let dir = TempDir::new();
    let id = propose(&dir, &dir.ufo("a"), vec![create("f_i")]);
    let engine = Engine::new().with_repository(Arc::new(Newer(dir.repository())));
    let refused = proposal::accept(&engine, &dir.store(), &id, |_| unreachable!("asked"));
    assert_eq!(code(refused), ErrorCode::ReadOnly);
    assert_eq!(dir.store().list().unwrap(), [id]);
}

/// A repository that cannot save.
struct FullDisk(Repository);

impl FontRepository for FullDisk {
    fn load(&self, path: &str) -> Result<Loaded, PortError> {
        self.0.load(path)
    }

    fn fingerprint(&self, path: &str) -> Result<String, PortError> {
        self.0.fingerprint(path)
    }

    fn save(&self, _: SessionId, _: &Font, _: bool) -> Result<Vec<String>, PortError> {
        Err(PortError::new("E_SAVE_FAILED", "the disk is full"))
    }

    fn save_as(
        &self,
        session: Option<SessionId>,
        font: &Font,
        format: Format,
        path: &str,
        overwrite: bool,
    ) -> Result<Saved, PortError> {
        self.0.save_as(session, font, format, path, overwrite)
    }

    fn resume(&self, path: &str, saved: &Font) -> Result<SessionId, PortError> {
        self.0.resume(path, saved)
    }

    fn close(&self, session: SessionId) {
        self.0.close(session);
    }
}

#[test]
fn a_failed_save_keeps_the_proposal_and_says_what_may_be_written() {
    let dir = TempDir::new();
    let id = propose(&dir, &dir.ufo("a"), vec![create("f_i")]);
    let engine = Engine::new().with_repository(Arc::new(FullDisk(dir.repository())));
    let error = proposal::accept(&engine, &dir.store(), &id, |_| true).unwrap_err();
    assert_eq!(error.code, ErrorCode::SaveFailed);
    assert!(
        error
            .message
            .starts_with("the disk is full. The proposal is kept.")
    );
    assert!(error.message.contains("saved before the error"));
    assert_eq!(dir.store().list().unwrap(), [id]);
}

#[test]
fn a_forged_file_is_refused_before_it_does_anything() {
    let dir = TempDir::new();
    let path = dir.ufo("a");
    let store = dir.store();
    let id = propose(&dir, &path, vec![create("f_i")]);
    let good: Value = serde_json::from_slice(&store.read(&id).unwrap()).unwrap();
    let before = files(&path);
    let target = text(&dir.0.join("out"));
    let forge = |change: &dyn Fn(&mut Value)| {
        let mut file = good.clone();
        change(&mut file);
        let id = store.add(file.to_string().as_bytes()).unwrap();
        let error = accept(&dir, &id).unwrap_err();
        proposal::discard(&store, &id).unwrap();
        error
    };

    let commands = [
        json!({ "id": "doc.save", "args": {} }),
        json!({ "id": "doc.saveAs", "args": {
            "format": "ufo", "path": target, "overwrite": true } }),
        json!({ "id": "export.build", "args": {
            "profile": "desktop", "destination": target, "overwrite": true,
            "options": { "hint": false, "sharedFeatures": null } } }),
    ];
    // They are real commands, so it is the check that refuses them.
    for command in commands {
        serde_json::from_value::<Command>(command.clone()).unwrap();
        let error = forge(&|file| file["commands"] = json!([command]));
        assert!(error.message.contains("may not hold"), "{error:?}");
    }
    let refused = [
        forge(&|file| file["format"] = json!(2)),
        forge(&|file| file["project"] = json!("a/min.ufo")),
        forge(&|file| file["extra"] = json!("field")),
        forge(&|file| file["commands"] = json!([])),
        forge(&|file| file["commands"] = vec![good["commands"][0].clone(); 1_001].into()),
    ];
    for error in refused {
        assert_eq!(error.code, ErrorCode::InvalidField, "{error:?}");
    }
    if cfg!(windows) {
        for path in [r"\\host\share\min.ufo", r"\\?\UNC\host\share\min.ufo"] {
            let error = forge(&|file| file["project"] = json!(path));
            assert!(error.message.contains("network path"), "{error:?}");
        }
    }
    let error = forge(&|file| file["project"] = json!(text(&dir.0)));
    assert!(error.message.contains("unknown format"), "{error:?}");
    let twice = json!([good["commands"][0], good["commands"][0]]);
    let error = forge(&|file| file["commands"] = twice.clone());
    assert_eq!(error.code, ErrorCode::NameInUse);
    assert!(error.message.contains("command 2 (glyph.create)"));
    let error = forge(&|file| file["base"]["ids"] = json!(1));
    assert_eq!(error.code, ErrorCode::StaleBase);

    assert!(before == files(&path));
    assert!(!Path::new(&target).exists());
}

#[test]
fn proposals_are_listed_by_age_and_broken_ones_last() {
    let dir = TempDir::new();
    let path = dir.ufo("a");
    let store = dir.store();
    assert_eq!(proposal::list(&store), Ok(vec![]));
    let broken = store.add(b"{").unwrap();
    let (_, base) = proposal::open(&dir.engine(), &path).unwrap();
    let mut ids = Vec::new();
    for at in [3, 1, 2] {
        let file = ProposalFile::new(
            at,
            String::new(),
            path.clone(),
            String::new(),
            base.clone(),
            vec![create("f_i")],
        );
        ids.push(proposal::write(&store, &file).unwrap());
    }
    let listed = proposal::list(&store).unwrap();
    let order: Vec<&str> = listed.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(order, [&ids[1], &ids[2], &ids[0], &broken]);
    assert!(listed[3].1.is_err());

    proposal::discard(&store, &broken).unwrap();
    assert_eq!(code(proposal::discard(&store, &broken)), ErrorCode::Io);
    assert!(
        proposal::show(&dir.engine(), &store, "nothing")
            .unwrap_err()
            .message
            .contains("no proposal nothing")
    );
}

#[test]
fn a_command_that_agents_do_not_get_cannot_be_proposed() {
    let dir = TempDir::new();
    let path = dir.ufo("a");
    let (_, base) = proposal::open(&dir.engine(), &path).unwrap();
    let file = ProposalFile::new(
        0,
        String::new(),
        path,
        String::new(),
        base,
        vec![Command::DocSave(DocSave {})],
    );
    assert_eq!(
        code(proposal::write(&dir.store(), &file)),
        ErrorCode::InvalidField
    );
}
