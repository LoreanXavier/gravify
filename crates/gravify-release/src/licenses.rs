//! `THIRD_PARTY.md`: what of others is in the program, and the words that have to go with it. The packages come from
//! `cargo tree` for each system, so with the features that are shipped and without tools of the build. Their texts lie in
//! the sources that cargo has loaded. What is missing there was taken from the repository of the package and lies in
//! `licenses/`, its texts divided by a line `%%%`.

use crate::Result;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The version that `licenses/rust.txt` belongs to.
const RUST: &str = "1.98.0";
/// The release of the AppImage runtime that `licenses/appimage.txt` belongs to and `tools/release-linux.sh` takes.
macro_rules! runtime {
    () => {
        "20251108"
    };
}
const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
pub const FILE: &str = "THIRD_PARTY.md";
const SYSTEMS: [(&str, &[&str]); 3] = [
    ("Windows", &["x86_64-pc-windows-msvc"]),
    ("Linux", &["x86_64-unknown-linux-gnu"]),
    ("macOS", &["aarch64-apple-darwin", "x86_64-apple-darwin"]),
];

/// Licenses that may be combined with the GPL, version 3 or later. MPL-2.0 only without its Exhibit B.
const FITTING: &[&str] = &[
    "0BSD",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    // For data only: the list of certificates in `webpki-roots`. It asks for its text beside the data, which `THIRD_PARTY.md`
    // has, and puts no condition on a program that contains it. Read for `docs/spec/jam-together.md` §1.
    "CDLA-Permissive-2.0",
    "GPL-3.0-or-later",
    "ISC",
    "LGPL-2.1-or-later",
    "MIT",
    "MPL-2.0",
    "OFL-1.1",
    "Unicode-3.0",
    "Unlicense",
    "Zlib",
];

/// Texts for packages that come without one. A `*` stands for the rest of a name.
const GATHERED: &[(&str, &str)] = &[
    ("accesskit*", "accesskit.txt"),
    ("alloc-stdlib", "alloc-stdlib.txt"),
    ("block2", "objc2.txt"),
    ("clipboard-win", "clipboard-win.txt"),
    ("crc-catalog", "crc-catalog.txt"),
    ("dasp_sample", "dasp.txt"),
    ("dispatch", "dispatch.txt"),
    ("dispatch2", "objc2.txt"),
    ("harfrust", "harfrust.txt"),
    ("iroh-*", "iroh.txt"),
    ("netwatch", "netwatch.txt"),
    ("objc-sys", "objc2.txt"),
    ("objc2*", "objc2.txt"),
    ("profiling", "profiling.txt"),
    ("qrcodegen", "qrcodegen.txt"),
    ("rquickjs*", "rquickjs.txt"),
    ("rustify-*", "../../../borrowed/LICENSE-rustify"),
    ("spirv", "rspirv.txt"),
    ("symphonia*", "mpl-2.0.txt"),
    ("wuff", "wuff.txt"),
];

struct Part {
    name: &'static str,
    license: &'static str,
    systems: &'static str,
    text: &'static str,
}

/// What no package of cargo is.
const PARTS: &[Part] = &[
    Part {
        name: "PlayPlay module, data from SpotiRip-Lossless",
        license:
            "CC BY-NC-SA 4.0, https://creativecommons.org/licenses/by-nc-sa/4.0/, with the additional permission above",
        systems: "",
        text: "../../../borrowed/rustify-core/src/playplay/data/NOTICE.md",
    },
    Part { name: "Figtree, a font", license: "OFL-1.1", systems: "", text: "../../../assets/fonts/OFL.txt" },
    Part { name: "Rust standard library", license: "MIT OR Apache-2.0, and others", systems: "", text: "rust.txt" },
    Part { name: "Colors of themes", license: "MIT and others", systems: "", text: "themes.txt" },
    Part {
        name: "Plasma Wayland protocols, in wayland-protocols-plasma",
        license: "LGPL-2.1-or-later, some MIT or BSD-3-Clause",
        systems: "Linux",
        text: "lgpl-2.1.txt",
    },
    Part {
        name: concat!(
            "AppImage runtime ",
            runtime!(),
            " with musl, libfuse, squashfuse, zstd, zlib and mimalloc, only in the AppImage"
        ),
        license: "MIT, LGPL-2.1, BSD-2-Clause, BSD-3-Clause and Zlib",
        systems: "Linux",
        text: "appimage.txt",
    },
];

const HEAD: &str = concat!(
    "\
gravify is free software under the GNU General Public License, version 3 or later. It contains work of others. This file \
names it and has the words of its licenses. The program shows the same under Help > Third-party Software.

Where a package offers a choice of licenses, gravify takes one that goes together with the GPL. The sources of a package \
are at https://crates.io/crates/NAME/VERSION, those of gravify, also with the parts that were changed, at \
https://github.com/LoreanXavier/gravify. https://github.com/AppImage/type2-runtime/tree/",
    runtime!(),
    " \
names the sources of the AppImage runtime and of what is in it.

Not in this file, because gravify does not contain them: libraries of the system, such as OpenSSL, ALSA and fontconfig on \
Linux, and the language models of Mozilla (MPL-2.0), which are loaded when a translation needs them."
);

/// Around a text, so that its signs are none of Markdown.
const FENCE: &str = "~~~~~~";

/// About as long as the lines of most licenses.
const COLUMNS: usize = 80;

#[derive(Debug)]
struct Package {
    name: String,
    license: String,
    folder: PathBuf,
    /// Below `folder`.
    license_file: Option<String>,
}

pub fn write(check: bool) -> Result<()> {
    let root = Path::new(ROOT);
    let (text, packages) = made(root)?;
    let at = root.join(FILE);
    let same = fs::read_to_string(&at).is_ok_and(|old| old.replace('\r', "") == text);
    if check && !same {
        let old = fs::read_to_string(&at).unwrap_or_default().replace('\r', "");
        let line = old.lines().zip(text.lines()).position(|(old, new)| old != new).map_or(0, |n| n + 1);
        let new = text.lines().nth(line.saturating_sub(1)).unwrap_or_default();
        return Err(format!(
            "{FILE} is old, first in line {line}, now: {new}\nMake it again: cargo run -p gravify-release -- licenses"
        )
        .into());
    }
    if !same {
        fs::write(&at, &text)?;
    }
    println!("{FILE}: {} packages, {} KiB", packages, text.len() / 1024);
    Ok(())
}

/// The file and how many packages are in it.
fn made(root: &Path) -> Result<(String, usize)> {
    // It also loads the packages of the other systems.
    let known = packages(&serde_json::from_slice(&cargo(root, &["metadata", "--format-version=1", "--locked"])?)?)?;
    let mut used: BTreeMap<(String, String), BTreeSet<usize>> = BTreeMap::new();
    for (system, (_, targets)) in SYSTEMS.iter().enumerate() {
        for target in *targets {
            let tree = ["tree", "--locked", "-p", "gravify-app", "-e", "normal,no-proc-macro", "--prefix", "none"];
            let tree = cargo(root, &[&tree[..], &["-f", "{p}", "--target", target]].concat())?;
            for line in String::from_utf8(tree)?.lines() {
                let mut words = line.split(' ');
                if let (Some(name), Some(version)) = (words.next(), words.next().and_then(|v| v.strip_prefix('v'))) {
                    used.entry((name.into(), version.into())).or_default().insert(system);
                }
            }
        }
    }
    let mut rows = Vec::new();
    let mut texts = Texts::default();
    let mut wrong = Vec::new();
    for ((name, version), systems) in &used {
        let id = format!("{name} {version}");
        let package =
            known.get(&(name.clone(), version.clone())).ok_or_else(|| format!("{id} is not in the sources"))?;
        // Our own have the license of the whole.
        if package.folder.parent().is_some_and(|p| p.ends_with("crates")) && name.starts_with("gravify-") {
            continue;
        }
        if let Err(why) = judge(package) {
            wrong.push(format!("{id}: {why}"));
        }
        match words(package) {
            Ok(found) => found.into_iter().for_each(|(file, text)| texts.add(&format!("{id}{file}"), text)),
            Err(why) => wrong.push(format!("{id}: {why}")),
        }
        rows.push(row(&id, &taken(&package.license), &on(systems)));
    }
    // Its text is kept by hand, for the version that builds the releases.
    let steps = fs::read_to_string(root.join(".github/workflows/release.yml"))?;
    if !steps.contains(&format!("rustup toolchain install {RUST} ")) {
        wrong.push(format!("Rust: licenses/rust.txt is the one of {RUST}. Look at it again, then change RUST"));
    }
    let script = fs::read_to_string(root.join("tools/release-linux.sh"))?;
    if !script.lines().any(|line| line == concat!("RUNTIME=", runtime!())) {
        wrong.push(format!(
            "AppImage: licenses/appimage.txt is the one of runtime {}. Look at it again, then change it here too",
            runtime!()
        ));
    }
    if !wrong.is_empty() {
        return Err(format!("These packages cannot be passed on like this:\n{}", wrong.join("\n")).into());
    }
    rows.sort_by_key(|row| row.to_lowercase());
    let mut parts = Vec::new();
    for part in PARTS {
        parts.push(row(part.name, part.license, part.systems));
        gathered(part.text)?.into_iter().for_each(|text| texts.add(part.name, text));
    }
    let notice = plain(&fs::read_to_string(root.join("NOTICE.md"))?);
    let gpl = fs::read_to_string(root.join("LICENSE"))?.replace('\r', "");
    let text = format!(
        "# Third-party licenses of gravify\n\n{}\n\n{notice}\n\n## Parts that are no packages\n\n{}\n\n## Packages\n\n{}\n{}\n\n## GNU General Public License, version 3\n\n{FENCE}\n{}\n{FENCE}\n",
        filled(HEAD),
        parts.join("\n"),
        rows.join("\n"),
        texts.written(),
        gpl.trim_matches('\n'),
    );
    Ok((text.replace('\t', "    "), rows.len()))
}

fn row(name: &str, license: &str, systems: &str) -> String {
    let only = if systems.is_empty() { String::new() } else { format!(" ({systems})") };
    format!("- {name}{only}: {license}")
}

/// Says which license of a choice it is when the others do not fit.
fn taken(license: &str) -> String {
    let all: Vec<&str> = license.split(" OR ").collect();
    let fine: Vec<&str> = all.iter().copied().filter(|one| fits(one)).collect();
    if license.contains('(') || fine.len() == all.len() {
        return license.into();
    }
    format!("{license}, taken under {}", fine.join(" OR "))
}

/// Nothing when it is on all of them.
fn on(systems: &BTreeSet<usize>) -> String {
    if systems.len() == SYSTEMS.len() {
        return String::new();
    }
    systems.iter().map(|&s| SYSTEMS[s].0).collect::<Vec<_>>().join(", ")
}

fn cargo(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let cargo = std::env::var_os("CARGO").unwrap_or("cargo".into());
    let out = Command::new(cargo).args(args).current_dir(root).output()?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned().into());
    }
    Ok(out.stdout)
}

fn packages(metadata: &Value) -> Result<BTreeMap<(String, String), Package>> {
    let all = metadata["packages"].as_array().ok_or("cargo metadata has no packages")?;
    let text = |p: &Value, key: &str| p[key].as_str().map(str::to_owned);
    let read = |p: &Value| {
        let (name, version) = (text(p, "name")?, text(p, "version")?);
        let folder = Path::new(p["manifest_path"].as_str()?).parent()?.to_owned();
        let license = text(p, "license").unwrap_or_default();
        let package = Package { name: name.clone(), license, folder, license_file: text(p, "license_file") };
        Some(((name, version), package))
    };
    Ok(all.iter().filter_map(read).collect())
}

/// Says why a package must not be in the program.
fn judge(package: &Package) -> std::result::Result<(), String> {
    if package.license.is_empty() {
        return Err("it names no license".into());
    }
    if !fits(&package.license) {
        return Err(format!("{} does not go together with GPL-3.0-or-later", package.license));
    }
    if package.license.contains("MPL-2.0") {
        let mut closed = false;
        files(&package.folder, 6, &mut |path| {
            let code = path.extension().is_some_and(|e| e == "rs" || e == "c" || e == "h");
            closed |=
                code && fs::read_to_string(path).is_ok_and(|t| t.contains("Incompatible With Secondary Licenses"));
        });
        if closed {
            return Err("its MPL-2.0 excludes the GPL".into());
        }
    }
    Ok(())
}

/// Reads an SPDX expression. The old `/` means OR. AND binds more than OR. What it cannot read does not fit.
fn fits(license: &str) -> bool {
    let spaced = license.replace('/', " OR ").replace('(', " ( ").replace(')', " ) ");
    let words: Vec<&str> = spaced.split_whitespace().collect();
    let mut at = 0;
    either(&words, &mut at) == Some(true) && at == words.len()
}

fn either(words: &[&str], at: &mut usize) -> Option<bool> {
    let mut fine = both(words, at)?;
    while words.get(*at) == Some(&"OR") {
        *at += 1;
        fine |= both(words, at)?;
    }
    Some(fine)
}

fn both(words: &[&str], at: &mut usize) -> Option<bool> {
    let mut fine = one(words, at)?;
    while words.get(*at) == Some(&"AND") {
        *at += 1;
        fine &= one(words, at)?;
    }
    Some(fine)
}

fn one(words: &[&str], at: &mut usize) -> Option<bool> {
    let word = words.get(*at)?;
    *at += 1;
    if *word == "(" {
        let fine = either(words, at)?;
        *at += 1;
        return (words.get(*at - 1) == Some(&")")).then_some(fine);
    }
    let mut fine = FITTING.contains(word);
    if words.get(*at) == Some(&"WITH") {
        // This exception only gives more.
        fine &= *words.get(*at + 1)? == "LLVM-exception";
        *at += 2;
    }
    Some(fine)
}

/// The texts of a package, each with its path below the package when it belongs to a part of it.
fn words(package: &Package) -> std::result::Result<Vec<(String, String)>, String> {
    let mut found = Vec::new();
    let mut own = false;
    let mut paths = Vec::new();
    files(&package.folder, 6, &mut |path| paths.push(path.to_owned()));
    paths.sort();
    for path in paths {
        let below = path.strip_prefix(&package.folder).unwrap().to_string_lossy().replace('\\', "/");
        if !is_license(&below) && package.license_file.as_ref() != Some(&below) {
            continue;
        }
        let text = fs::read(&path).map_err(|e| format!("{below}: {e}"))?;
        let text = String::from_utf8_lossy(&text).replace('\r', "");
        if text.trim().is_empty() {
            continue;
        }
        own |= !below.contains('/');
        let part = below.rsplit_once('/').map_or(String::new(), |(folder, _)| format!(", {folder}"));
        found.push((part, text));
    }
    for (name, file) in GATHERED {
        if name.strip_suffix('*').map_or(package.name == *name, |start| package.name.starts_with(start)) && !own {
            own = true;
            found.extend(gathered(file).map_err(|e| e.to_string())?.into_iter().map(|text| (String::new(), text)));
        }
    }
    if own {
        Ok(found)
    } else {
        Err("it comes without the text of its license. Take it from its repository, see GATHERED".into())
    }
}

/// Not what only a test, a picture or another system needs.
fn files(folder: &Path, depth: usize, look: &mut impl FnMut(&Path)) {
    const NOT_SHIPPED: [&str; 9] =
        ["tests", "test", "benches", "examples", "images", "docs", "target", "wasi-libc", ".git"];
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            look(&path);
        } else if depth > 0 && !NOT_SHIPPED.iter().any(|name| entry.file_name() == *name) {
            files(&path, depth - 1, look);
        }
    }
}

fn is_license(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap().to_lowercase();
    let code = [".rs", ".c", ".h", ".py", ".toml", ".json", ".html"].iter().any(|end| name.ends_with(end));
    let words = ["license", "licence", "copying", "copyright", "notice"];
    !code && words.iter().any(|word| name.contains(word))
}

fn gathered(file: &str) -> Result<Vec<String>> {
    let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("licenses").join(file);
    let text = fs::read_to_string(&at).map_err(|e| format!("{}: {e}", at.display()))?.replace('\r', "");
    Ok(text.split("\n%%%\n").map(str::to_owned).collect())
}

/// Each text once, with everybody who needs it.
#[derive(Default)]
struct Texts(Vec<(String, Vec<String>, String)>);

impl Texts {
    fn add(&mut self, who: &str, text: String) {
        // Line breaks and spaces make no other license.
        let key = text.split_whitespace().collect::<Vec<_>>().join(" ");
        match self.0.iter_mut().find(|t| t.0 == key) {
            Some(known) if known.1.last().is_some_and(|last| last == who) => {}
            Some(known) => known.1.push(who.into()),
            None => self.0.push((key, vec![who.into()], text)),
        }
    }

    fn written(&self) -> String {
        let mut out = String::new();
        for (_, who, text) in &self.0 {
            let lines: Vec<&str> = text.trim_matches('\n').lines().map(str::trim_end).collect();
            out += &format!("\n## {}\n\n{FENCE}\n{}\n{FENCE}\n", who.join("; "), lines.join("\n").trim_matches('\n'));
        }
        out
    }
}

/// `NOTICE.md` without the signs of Markdown, except for headings. A row of a table is a line.
fn plain(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in text.replace('\r', "").lines() {
        let line = line.trim().trim_start_matches('>').trim();
        let row = line.strip_prefix('|').map(|row| row.trim_end_matches('|'));
        if row.is_some_and(|row| row.chars().all(|c| matches!(c, '-' | '|' | ' '))) {
            continue;
        }
        let line = row.map_or(line.to_owned(), |row| {
            format!("- {}", row.split('|').map(str::trim).collect::<Vec<_>>().join(" · "))
        });
        let line = line.replace("](", " (").replace(['[', '`'], "");
        out.push(if line.starts_with("# ") { format!("#{line}") } else { line });
    }
    filled(out.join("\n").trim())
}

/// Breaks the lines of a text anew. An empty line and a point of a list begin a paragraph.
fn filled(text: &str) -> String {
    let mut out = String::new();
    let mut column = 0;
    for line in text.lines() {
        if line.is_empty() || line.starts_with("- ") {
            out += if line.is_empty() { "\n\n" } else { "\n" };
            column = 0;
        }
        for word in line.split(' ').filter(|word| !word.is_empty()) {
            let wide = word.chars().count();
            if column > 0 && column + 1 + wide > COLUMNS {
                out.push('\n');
                column = 0;
            } else if column > 0 {
                out.push(' ');
                column += 1;
            }
            out += word;
            column += wide;
        }
    }
    out.replace("\n\n\n", "\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(dir: &Path, name: &str, license: &str) -> Package {
        Package { name: name.into(), license: license.into(), folder: dir.into(), license_file: None }
    }

    #[test]
    fn only_licenses_that_go_together_with_the_gpl_pass() {
        for fine in [
            "MIT",
            "MIT/Apache-2.0",
            "Apache-2.0 / MIT",
            "(MIT OR Apache-2.0) AND Unicode-3.0",
            "Apache-2.0 OR GPL-2.0-only",
            "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT",
            "MPL-2.0",
        ] {
            assert!(fits(fine), "{fine}");
        }
        for not in [
            "",
            "GPL-2.0-only",
            "CC-BY-NC-SA-4.0",
            "MIT AND GPL-2.0-only",
            "MIT AND (CDDL-1.0 OR SSPL-1.0)",
            "OpenSSL",
            "MIT OR",
            "(MIT",
            "MIT Apache-2.0",
            "Apache-2.0 WITH Commons-Clause",
        ] {
            assert!(!fits(not), "{not}");
        }
    }

    #[test]
    fn a_package_without_a_text_or_with_a_closed_mpl_stops_the_release() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        assert!(judge(&package(at, "a", "")).is_err());
        assert!(judge(&package(at, "a", "SSPL-1.0")).is_err());
        let one = package(at, "a", "MPL-2.0");
        assert!(judge(&one).is_ok());
        assert!(words(&one).is_err());
        // The text of a part or of a test is not the one of the package.
        for folder in ["c", "tests"] {
            fs::create_dir(at.join(folder)).unwrap();
            fs::write(at.join(folder).join("LICENSE"), "of a part").unwrap();
        }
        assert!(words(&one).is_err());
        fs::write(at.join("MIT-LICENSE"), "of the package\r\n").unwrap();
        fs::write(at.join("license.rs"), "no text").unwrap();
        let found = words(&one).unwrap();
        assert_eq!(found, [(String::new(), "of the package\n".to_owned()), (", c".to_owned(), "of a part".to_owned())]);
        fs::write(at.join("c/lib.rs"), "// \"Incompatible With Secondary Licenses\", as defined by").unwrap();
        assert!(judge(&one).is_err());
    }

    #[test]
    fn gathered_texts_are_there_and_help_only_who_has_none() {
        let dir = tempfile::tempdir().unwrap();
        for (name, file) in GATHERED {
            assert!(!gathered(file).unwrap()[0].trim().is_empty(), "{file}");
            assert!(words(&package(dir.path(), &name.replace('*', "x"), "MIT")).is_ok(), "{name}");
        }
        assert!(PARTS.iter().all(|part| gathered(part.text).is_ok()));
        assert!(words(&package(dir.path(), "spirv-x", "MIT")).is_err());
    }

    #[test]
    fn equal_texts_stand_there_once() {
        let mut texts = Texts::default();
        texts.add("a 1", "Same\n  words ".into());
        texts.add("a 1", "Same words".into());
        texts.add("b 1", "Same words\n".into());
        texts.add("b 1", "Others".into());
        assert_eq!(
            texts.written(),
            "\n## a 1; b 1\n\n~~~~~~\nSame\n  words\n~~~~~~\n\n## b 1\n\n~~~~~~\nOthers\n~~~~~~\n"
        );
    }

    #[test]
    fn the_notice_loses_its_signs_and_keeps_its_words() {
        let text = plain("# One\n\nA `b` [c](d).\n\n| P | L |\n| --- | --- |\n| `x` | MIT |\n\n> E\n> f\n");
        assert_eq!(text, "## One\n\nA b c (d).\n\n- P · L\n- x · MIT\n\nE f");
        let long = filled(&"word ".repeat(40));
        assert_eq!(long.lines().map(str::len).collect::<Vec<_>>(), [79, 79, 39]);
    }

    #[test]
    fn a_choice_with_a_license_that_does_not_fit_says_which_one_is_taken() {
        assert_eq!(taken("Apache-2.0 OR GPL-2.0-only"), "Apache-2.0 OR GPL-2.0-only, taken under Apache-2.0");
        assert_eq!(taken("(MIT OR Apache-2.0) AND Unicode-3.0"), "(MIT OR Apache-2.0) AND Unicode-3.0");
        assert_eq!(taken("MIT/Apache-2.0"), "MIT/Apache-2.0");
    }
}
