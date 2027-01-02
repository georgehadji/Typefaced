//! `FolderSink`: whole files, no silent overwrite, plain names only, and never through a link.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{TempDir, link_dir, link_file};
use tf_io::FolderSink;
use tf_ports::OutputSink;

fn code(result: Result<(), tf_ports::PortError>) -> String {
    result.unwrap_err().code.to_string()
}

#[test]
fn a_file_is_written_into_a_new_folder_and_nothing_else_stays() {
    let temp = TempDir::new("sink-new");
    let folder = temp.path().join("a/b");
    let sink = FolderSink::new(&folder);

    sink.check("Test-Regular.ttf", false).unwrap();
    assert!(!folder.exists(), "a check writes nothing");
    sink.write("Test-Regular.ttf", b"font", false).unwrap();

    assert_eq!(
        std::fs::read(folder.join("Test-Regular.ttf")).unwrap(),
        b"font"
    );
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
}

#[test]
fn an_existing_file_is_replaced_only_with_overwrite() {
    let temp = TempDir::new("sink-overwrite");
    let sink = FolderSink::new(temp.path());
    sink.write("a.ttf", b"old", false).unwrap();

    assert_eq!(code(sink.check("a.ttf", false)), "E_TARGET_EXISTS");
    assert_eq!(code(sink.write("a.ttf", b"new", false)), "E_TARGET_EXISTS");
    assert_eq!(std::fs::read(temp.path().join("a.ttf")).unwrap(), b"old");

    sink.write("a.ttf", b"new", true).unwrap();
    assert_eq!(std::fs::read(temp.path().join("a.ttf")).unwrap(), b"new");
}

#[test]
fn only_plain_file_names_are_written() {
    let temp = TempDir::new("sink-names");
    let sink = FolderSink::new(temp.path().join("out"));
    for name in [
        "", "..", "../a.ttf", "b/a.ttf", "b\\a.ttf", "C:a.ttf", "NUL.ttf", "a.ttf.",
    ] {
        assert_eq!(code(sink.check(name, true)), "E_INVALID_FIELD", "{name:?}");
        assert_eq!(code(sink.write(name, b"x", true)), "E_INVALID_FIELD");
    }
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
}

#[test]
fn nothing_is_written_through_a_link() {
    let temp = TempDir::new("sink-link");
    let (out, other) = (temp.path().join("out"), temp.path().join("other"));
    std::fs::create_dir_all(&out).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("mine.txt"), b"mine").unwrap();
    let sink = FolderSink::new(&out);

    if link_dir(&other, &out.join("dir.ttf")) {
        assert_eq!(code(sink.write("dir.ttf", b"x", false)), "E_TARGET_EXISTS");
        assert_eq!(code(sink.write("dir.ttf", b"x", true)), "E_SAVE_FAILED");
    }
    if link_file(&other.join("mine.txt"), &out.join("file.ttf")) {
        assert_eq!(code(sink.write("file.ttf", b"x", true)), "E_SAVE_FAILED");
    }

    assert_eq!(std::fs::read(other.join("mine.txt")).unwrap(), b"mine");
    assert_eq!(std::fs::read_dir(&other).unwrap().count(), 1);
}
