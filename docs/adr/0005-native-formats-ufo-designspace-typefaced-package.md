# ADR-0005: Native formats: UFO 3 + designspace 5, and the `.typefaced` package; `com.typefaced.*` lib keys
Status: Accepted · Date: 2026-09-29

Source: [implementation plan](../implementation-plan.md) §0, §2 (principle 6), §5.13, §5.17, §9, §12.1, §14 (M1); [research](../research.md) §5.

## Context

- Principle 6: standard formats in and out, so users are never locked in (§2).
- Beginners need a single file they can share. Professionals need diff-friendly folders that work with git and other editors (§9).
- Typefaced keeps its own data per font and per glyph: provenance, recipes, style parameters, template layouts and managed features (§9).

## Decision

- **Two native project formats** (§9):

  | Format | Default in | Contents |
  |---|---|---|
  | UFO folder project | Workbench | `*.designspace` + `*.ufo` folders + `typefaced/` (assets) |
  | `.typefaced` package | Studio | A zip: `manifest.json` (format version, app version, project id), `font.designspace`, `masters/*.ufo`, `assets/` (scans, reference images), `ai/` (optional, opt-in conversation logs) |

- **Typefaced data lives under reverse-DNS keys** in UFO `lib.plist` (§9): `com.typefaced.provenance`, `com.typefaced.recipe`, `com.typefaced.styleParams`, `com.typefaced.templateLayout` and `com.typefaced.managedFeatures`.
- **Format versions** (§9): `manifest.formatVersion`, with one migration Strategy per version. A newer file opens read-only, with a warning, in an older app.
- **Deterministic output** (§9): stable ordering everywhere (`IndexMap`, sorted plist keys, canonical number formatting). Saving an unchanged project produces no diff.
- **`tf-io`** loads and saves both formats, using norad for UFO and designspace (§5.17). It:
  - saves incrementally: only changed `.glif` files are written, computed from the snapshot diff;
  - writes atomically: temporary file → fsync → rename;
  - detects external changes and supports crash recovery;
  - keeps norad types out of the domain (Anti-Corruption Layer).

## Consequences

- Folder projects are diff-friendly and interoperate with Fontra, FontForge, Glyphs (via glyphsLib), RoboFont and FontLab. Other editors keep the `com.typefaced.*` keys without understanding them (§9).
- The model follows designspace 5, but fontc compiles only the v4 feature level. Exports stay within v4 features until fontc supports v5 (§5.13, [ADR-0006](0006-compiler-fontc-in-process.md)).
- Packages are untrusted input: zip-slip protection, size limits and path normalisation apply, and `.fea` `include` statements resolve only inside the project (§5.17).
- Recovery data (the command journal plus periodic snapshots) lives outside the project, in `%LOCALAPPDATA%\Typefaced\recovery\<project-id>\` (§9).

## Alternatives considered

- The plan records no rejected native format. Other editors' formats (`.glyphs`, `.glyphspackage`, `.fontra`, `.sfd`) are import-only, through `tf-import` (§5.17).

## Validation

- **M1 exit criterion** (§14): a byte-stable UFO round-trip on the test corpus.
- **Golden tests** of UFO round-trips on corpus fixtures (§12.1).
- **Revisit** if other editors turn out to drop the `com.typefaced.*` keys in practice.

## Amendment (M1 Step 9, 2026-10-17): what "byte-stable UFO round trip" means (gate G1)

A byte-identical *first* save is not possible: a UFO 2 is upgraded to UFO 3, and other writers format plists differently. So the round trip is defined against norad 0.18.4 itself, for every UFO that `norad::Font::load` accepts:

- **(a) No loss beyond norad.** The files `tf_io::save_ufo(tf_io::load_ufo(x))` writes are byte-identical to the files `norad::Font::save(norad::Font::load(x))` writes (norad's default `WriteOptions`). `tf-io` also writes the unknown top-level files of `x` back unchanged; norad drops them.
- **(b) Fixpoint.** Loading and saving the output again gives byte-identical files.
- **(c) Semantic.** norad loads the output equal (`PartialEq`) to `x`, apart from the `metainfo.plist` creator (every norad save writes its own).
- **(d) Loss report.** A test compares the output with `x` (file set, plist key paths per file, XML comments) and prints every difference; the user accepts the list. Incremental save (M1 Step 12) adds: saving an unchanged project writes no file.

Decisions taken with it:
- **Shadow norad font (gate G10).** `tf-io` keeps the loaded `norad::Font` in a `UfoSession` and saves from a copy of it, so existing glyphs and layers keep their `.glif` file names and folder names; new ones get norad's default names.
- **Plist keys keep norad's order**, not a sort of our own (M1 deviation 12).
- **`public.objectLibs` that no object owns** (in `lib.plist` with no `fontinfo.plist`, or in a UFO 1/2) is dropped on load and listed by (d). norad already drops unmatched entries when `fontinfo.plist` exists, and it cannot save a font that still holds the key.
- **Refused input:** XML comments inside `<glyph>` (`E_UFO_UNSUPPORTED_XML`, gate G3), property lists that are not XML (`E_UFO_MALFORMED`; changed by the second amendment of 2027-01-01 below), links (symlinks, junctions) anywhere inside a UFO and names in `layercontents.plist`/`contents.plist` that are not plain single file names (`E_PATH_OUTSIDE_PROJECT`), and files over 16 MiB, UFOs over 512 MiB or layers over 100,000 glyphs (`E_LIMIT_EXCEEDED`). All of these are checked before norad parses anything.
- **Atomic write, for folders** (changed by the amendment of 2027-01-01 below)**:** norad writes `<target>.tf-tmp`, which replaces the target through `<target>.tf-old` (each rename retried 3 times, 100 ms apart, then undone). A load finishes or rolls back an interrupted swap. After the swap the old copy is renamed to `<target>.tf-done` and then deleted; a `.tf-old` is never deleted: a load restores it only when the target is missing, and a save refuses while it exists, so the user decides which copy to keep.
- **Files a layer folder does not list** in its `contents.plist` (user decision, 2026-10-17): norad ignores them, so a save drops them. The load lists each one (`UfoSession::unlisted_files`) and (d) reports it.
- **A UFO norad cannot parse** (broken plist or `.glif`, missing required file, unsupported format version), and not one of the refused cases above, fails with `E_UFO_MALFORMED` (user decision, 2026-10-17). A folder or `features.fea` norad cannot read stays `E_IO`.

## Amendment (M1 Step 10, 2026-10-21): designspace projects

`tf_io::load_designspace` loads a designspace and every UFO it names as one model font; `save_designspace` saves them.

- **One source per UFO.** A UFO that several masters name (sparse masters with a `layer`) loads once. Glyphs merge by name across sources. The default source is the UFO of the master at the default location (axis defaults mapped to design space).
- **Untrusted paths.** Every source `filename` must be a plain relative path inside the folder of the designspace, through no link, checked before anything is opened (`E_PATH_OUTSIDE_PROJECT`). Each UFO then passes the Step 9 checks.
- **The designspace file keeps its bytes** (user decision; M1 deviation 19). norad 0.18.4 drops elements real projects use: designspace 4 copy flags, glyph and kerning mutes, instance flags, `<variable-fonts>`, comments. M1 never edits a designspace, so the loaded bytes are written back, and only a changed designspace goes through norad. Designspace editing (M7) must replace this with a lossless writer or an upstream norad fix.
- **G1 for a project:** the designspace file is byte-identical to the input; every UFO passes (a) to (d) as above; a second load and save of the whole project is a byte fixpoint. Corpus: 34 of 39 designspaces pass; 2 name a UFO norad refuses, 3 name a UFO outside their folder.

## Amendment (M1 Step 11, 2026-10-21): the `.typefaced` package (gate G5)

`tf_io::load_package` and `save_package` read and write the package.

- **Contents.** `manifest.json` is `{"formatVersion": 1, "appVersion", "projectId" (a UUID), "entry"}`; unknown fields are kept. A designspace project stores `font.designspace` and `masters/*.ufo` (`entry` is `font.designspace`). A single-UFO project stores only `masters/<name>.ufo`, with no designspace (`entry` names the UFO); this changes the content list above. `assets/` and `ai/` are kept as bytes; M1 creates neither. Any other entry is refused (`E_PACKAGE_INVALID`).
- **Reading is untrusted.** Entry names follow the designspace `filename` rules (no root, drive, `..`, backslash, colon, trailing dot or space, device name: `E_PATH_OUTSIDE_PROJECT`), may not collide ignoring case, and may not be symlinks. At most 100,000 entries, 1 GiB in total and 100:1 per entry (entries up to 64 KiB are exempt from the ratio), counted on the bytes the decompressor yields (`E_LIMIT_EXCEEDED`). The project is extracted entry by entry into a work folder the caller owns, then loads as a UFO or designspace project.
- **Versions.** A newer `formatVersion` opens read-only, and a save is refused (`E_READ_ONLY`). Each version gets one migration function; version 1 has none.
- **Writing is deterministic.** Sorted entries, no folder entries, the 1980-01-01 00:00 timestamp, Unix attributes `0644`, no extra fields; `.png`, `.jpg`, `.jpeg` and `.zip` are stored and everything else deflated. The archive goes to a temporary sibling, is synced and renamed over the target. Saving an unchanged project gives the same bytes. A save applies the load rules to what it writes, so it never produces a package the load refuses; an entry that deflates beyond 100:1 is stored instead.

## Amendment (M1 Step 12, 2026-10-21): incremental save and external changes

- **Saving where a project was loaded is incremental.** Per UFO, `tf-io` diffs the font it last loaded or saved against the current one (`tf_model::diff`): nothing changed → nothing is written; only existing glyph layers changed → only their `.glif` files are rewritten (temp file, sync, rename), with the bytes a full save writes; anything else → the whole UFO is saved as before. Saving to another path is a full save.
- **External changes.** Every file `tf-io` reads or writes gets an in-memory stamp (length, modified time, hash). Before overwriting, the files are compared with their stamps; a file changed, added or removed by another program fails the save with `E_EXTERNAL_CHANGE`, unless the caller passes `force`. This covers UFO files, the designspace file and the package file.

## Amendment (2027-01-01): saves next to other programs, and after a crash

Two programs may use one font at the same time, and a computer may stop during a save. These rules replace "Atomic write, for folders" above.

- **A load changes nothing on disk.** It no longer deletes `.tf-tmp` and `.tf-done`: they may belong to a save that is still running. `tf_io::load_ufo`, `load_designspace` and `load_package` only read.
- **Save lock.** `tf_io::Repository`, the way programs reach files, shares a lock while it loads a target and holds it alone while it saves one. A designspace is locked first, then the UFOs it names in one fixed order.
  - It uses the operating system's file locks, which end with the process, on empty files in one folder per user: `%LOCALAPPDATA%\Typefaced\locks`, `~/Library/Application Support/Typefaced/locks` or `$XDG_STATE_HOME/typefaced/locks`. The program that builds the repository passes the folder in. A file is named after an FNV-1a hash of the target's real path and is never deleted.
  - A waiting save goes before new loads. Waiting ends after 10 seconds with an error.
  - Without a usable lock folder, a load goes on and a save is refused (`E_SAVE_FAILED`).
  - The lock covers one user on one computer. A save from another computer on a shared folder is only noticed through the stamps of Step 12.
- **Order of a folder save.** norad writes `<target>.<uuid>.tf-tmp`. Every file in it, then every folder, is synced. Then `<target>` becomes `<target>.tf-old`, the new folder becomes `<target>`, its parent folder is synced, and `.tf-old` becomes `<target>.<uuid>.tf-done` and is deleted. Each rename is retried 3 times, 100 ms apart, then undone. Windows has no folder sync.
- **Order of a file save** (`.glif`, designspace, package): a new file `<name>.<uuid>.tf-tmp`, never an existing one or a link, is written, synced and renamed over the target. An incremental save syncs all new `.glif` files before it renames the first.
- **After an interrupted save.** When the target is missing and a `.tf-old` UFO is there, `Repository` renames it back under the exclusive lock, then loads. A `.tf-old` next to a target is still kept and blocks the next save. A save deletes its target's own leftovers: replaced copies, and unfinished ones after 24 hours, because a younger one may belong to a save on another computer.
- **Cost** of syncing a full save, measured 2027-01-01 (medians). Saves that change only glyphs already synced each file.

  | Machine | Glyphs | Without | With |
  |---|---|---|---|
  | GitHub `windows-latest` | 200 | 0.2 s | 0.9 s |
  | GitHub `windows-latest` | 1,500 | 1.4 s | 2.3 s |
  | Linux cloud machine, through the CLI | 1,500 | 0.04 s | 0.31 s |

  Files are synced one after the other. On Windows, 8 threads made the save of 1,500 glyphs 0.3 s faster and that of 200 glyphs 0.5 s slower.

## Amendment (2027-01-01): nesting, property list formats and entry names

Three more load rules. Each is checked before the parser it protects runs.

- **Nesting.** XML elements in a property list, a `.glif` or a designspace nest at most 128 deep, the root element included (`E_LIMIT_EXCEEDED`). The corpus stays far below it. norad and plist call themselves once per level; `tf-io` reads each file first with quick-xml 0.42, in a loop.
- **Property lists are XML,** as the UFO specification says. Binary and old text property lists, which plist would also read, are refused (`E_UFO_MALFORMED`). So is a file whose `DOCTYPE` holds its own declarations. Files norad does not parse (`data/`, `images/`, files it does not know) stay plain bytes.
- **Entry names of a `.typefaced` package** are at most 1,024 bytes long and 34 parts deep: the 32 levels a UFO may have, in `masters/<name>.ufo/` (`E_LIMIT_EXCEEDED`; a save that would write a longer one fails). Names are compared through a tree of their parts, so memory grows with the length of the names.

Cost: a full load of InriaSans-Regular (591 glyphs) takes 14.7 ms instead of 12.4 ms (medians of 9, release build, Linux, 2027-01-01).

## Amendment (2027-01-01): values no font file can hold

- **Numbers are finite.** NaN and the infinities are refused on load and in every command (`E_INVALID_FIELD`), in every number of a UFO or designspace, libs included. A NaN also makes a font differ from itself.
- **Texts hold only what XML 1.0 can:** no control characters except tab, line feed and carriage return, and neither U+FFFE nor U+FFFF. Other programs cannot read a file with them. A command refuses such a text (`E_INVALID_FIELD`; a name: `E_INVALID_NAME`). A file with one still opens, with a warning that names the place, and keeps it. Commands that only look a name up, to remove it, still accept it. `features.fea` is not XML, but follows the same rule. The texts of a designspace are not checked.
- **The em size is above 0.** A command refuses any other value; a file with one opens with a warning, so that it can be corrected. The OpenType range, 16 to 16,384, is a rule for exported fonts.
- **Whole numbers in `fontinfo.plist` and `kerning.plist` fit in 32 bits.** norad writes them that way, so a command refuses a larger one.

The rules are functions in `tf-model/src/validate.rs`; the last one, a limit of the file writer, is in `tf-engine/src/reduce/font.rs`.

## Amendment (2027-01-01): what a save leaves out, and what it refuses

- **A save says what the file does not hold.** `FontRepository::save` and `save_as` return one line for each kind of loss, with names; the engine passes them on as `Event::Warning`. A `.ufo` has no place for axes, sparse masters, instances, rules, a designspace lib or the files of a package; a `.designspace` has none for the files of a package. The save goes on: the source file keeps everything. What the format can hold is kept: a designspace with one master, saved as a UFO, keeps the unknown files and glyph file names of that UFO, and a copy of a package keeps manifest fields this build does not know. Files that no `contents.plist` lists are named when the font opens and again when a save drops them.
- **A save writes nothing that a load refuses.** Before a full save replaces a UFO, the new folder passes the checks a load makes; an incremental save checks each `.glif` the same way. A failure is `E_SAVE_FAILED`, and the target is unchanged. The names of new `.glif` files are checked first, so that the message names the glyph: norad makes `com0.glif`, a Windows device name, and panics when over 99 glyphs need one file name. Choosing another name would mean patching `contents.plist` behind norad's back (gate G10), so the save asks for a rename.
- **Numbers beyond 32 bits** in `fontinfo.plist` and `kerning.plist` are read as the number norad writes for them, 2,147,483,647 at most, with a warning at load. The document and a saved file then never differ.
- **Windows line ends in `features.fea`** are read as line feeds, and `features.setCode` stores them so, for the same reason: norad writes line feeds. Nothing is lost, so there is no warning. A `\r` that stands alone stays.
- **Two masters are one UFO when their paths lead to the same folder,** not when their names match ignoring case. `Bold.ufo` and `bold.ufo` are two masters on Linux; a load there warns that the project cannot be used on Windows and macOS.

Cost: none that shows. 277 conversions of the corpus take 30 to 32 s before and after, and the files they write are byte-identical (release build, Linux, 2027-01-01).

## Amendment (M2 Step 2, 2027-01-01): norad 0.19.2

- **The model holds designspace numbers as `f64`**, as norad 0.19 does, so a value like 0.1 survives a save of a changed designspace. Only the format version stays `f32`.
- **Designspace 5 data is in the model.** norad 0.19 reads `<variable-fonts>`, location labels, axis labels, axis ordering, `elidedfallbackname` and the localised names of sources and instances. `tf-model` mirrors all of them, `tf-io` maps them both ways, and they pass the same checks as other numbers and libs. Saving a designspace as a `.ufo` now names the location labels and variable fonts it leaves out.
- **norad still drops** designspace 4 copy flags, glyph and kerning mutes, instance flags and comments. So the designspace file still keeps its bytes until something changes it, and M7 still needs a lossless writer.
- **A changed designspace** is written with the lowest `format` that holds its data.
- **Newly refused on load** (`E_UFO_MALFORMED`), because norad refuses them: an instance with both `location` and `<location>`, and an axis subset with both `uservalue` and a range.
- **The round trip (gate G1) is unchanged.** 77 of 80 UFOs and 34 of 39 designspaces pass, and the loss report (d) is the same line by line as with norad 0.18.4. Loading InriaSans-Regular takes the same time (17 to 23 ms, both versions, same machine).
- **A `DOCTYPE` with declarations stays refused.** The reason is no longer that two quick-xml versions read it differently: no file of a font needs one, and no parser here reads the declarations, so their text would be lost without a word.
