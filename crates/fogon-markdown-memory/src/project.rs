//! Project memory: the `.fogon/` folder of the agent's checkout, read-only (spec "Project items").
//!
//! The project dir is a trust boundary: every path read stays under the canonical `.fogon/`, symbolic
//! links are never followed, and a file is read only if the opened file is the one that was checked.

use std::fs::{self, File, Metadata};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use fogon_core::memory::domain::{Hit, MemoryRef, MemoryScope, slug};

/// Largest file read, in bytes (256 KiB).
const MAX_FILE: u64 = 256 * 1024;

/// What changes when a source file changes: path, size and modification time.
pub(crate) type Stamp = (String, u64, Option<SystemTime>);

/// One file that may be read, found without opening it.
pub(crate) struct Source {
    /// Path relative to the project dir, `/`-separated: `.fogon/specs/X.md`.
    pub(crate) shown: String,
    path: PathBuf,
    meta: Metadata,
}

/// The candidate files of a project dir.
pub(crate) struct Listing {
    /// Whether `<project-dir>/.fogon/` exists as a real directory.
    pub(crate) available: bool,
    /// Regular files that match the memory patterns, sorted by path.
    pub(crate) sources: Vec<Source>,
    /// Paths skipped before opening (symbolic links, special files, too big, outside `.fogon/`).
    pub(crate) skipped: usize,
}

impl Listing {
    /// Size and modification time of every source: the part of the fingerprint for the project.
    pub(crate) fn stamps(&self) -> Vec<Stamp> {
        self.sources
            .iter()
            .map(|s| (s.shown.clone(), s.meta.len(), s.meta.modified().ok()))
            .collect()
    }
}

/// Find the files of `<project_dir>/.fogon/` that project memory reads.
pub(crate) fn list(project_dir: &Path) -> Listing {
    let mut listing = Listing {
        available: false,
        sources: Vec::new(),
        skipped: 0,
    };
    let root = project_dir.join(".fogon");
    let is_real_dir = fs::symlink_metadata(&root).is_ok_and(|m| m.is_dir());
    let Ok(canonical) = fs::canonicalize(&root) else {
        return listing;
    };
    if !is_real_dir {
        listing.skipped += 1;
        return listing;
    }
    listing.available = true;
    collect(&root, &canonical, "", &["scope.md"], &mut listing);
    for (dir, ext) in [
        ("specs", "md"),
        ("adr", "md"),
        ("reviews", "md"),
        ("contracts", "yaml"),
    ] {
        collect_dir(&root, &canonical, dir, ext, &mut listing);
    }
    listing.sources.sort_by(|a, b| a.shown.cmp(&b.shown));
    listing
}

fn collect(root: &Path, canonical: &Path, dir: &str, names: &[&str], listing: &mut Listing) {
    for name in names {
        let rel = if dir.is_empty() {
            (*name).to_owned()
        } else {
            format!("{dir}/{name}")
        };
        consider(root, canonical, &rel, listing, false);
    }
}

fn collect_dir(root: &Path, canonical: &Path, dir: &str, ext: &str, listing: &mut Listing) {
    let path = root.join(dir);
    match fs::symlink_metadata(&path) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => {
            listing.skipped += 1;
            return;
        }
        Err(_) => return,
    }
    let Ok(read) = fs::read_dir(&path) else {
        return;
    };
    for entry in read.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            listing.skipped += 1;
            continue;
        };
        if Path::new(name).extension().is_some_and(|e| e == ext) {
            consider(root, canonical, &format!("{dir}/{name}"), listing, true);
        }
    }
}

/// Add `<root>/<rel>` to the listing when it is a regular file inside `.fogon/`.
fn consider(root: &Path, canonical: &Path, rel: &str, listing: &mut Listing, counted: bool) {
    let path = root.join(rel);
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return;
    };
    let inside = fs::canonicalize(&path).is_ok_and(|c| c.starts_with(canonical));
    if meta.is_file() && meta.len() <= MAX_FILE && inside {
        listing.sources.push(Source {
            shown: format!(".fogon/{rel}"),
            path,
            meta,
        });
    } else if counted || meta.file_type().is_symlink() || meta.is_file() {
        listing.skipped += 1;
    }
}

/// Read a listed file as UTF-8 text, or `None` when it must be skipped.
///
/// Check-then-open is closed: the opened file must be a regular file, the same device and inode as
/// the one checked, at most 256 KiB, and the read is capped at 256 KiB even if it grows.
pub(crate) fn read(source: &Source) -> Option<String> {
    read_checked(&source.path, &source.meta)
}

pub(crate) fn read_checked(path: &Path, checked: &Metadata) -> Option<String> {
    let file = File::open(path).ok()?;
    let opened = file.metadata().ok()?;
    if !opened.is_file() || opened.len() > MAX_FILE || !same_file(checked, &opened) {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_FILE {
        return None;
    }
    String::from_utf8(bytes).ok()
}

#[cfg(unix)]
fn same_file(a: &Metadata, b: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}

#[cfg(not(unix))]
fn same_file(a: &Metadata, b: &Metadata) -> bool {
    a.len() == b.len() && a.modified().ok() == b.modified().ok()
}

/// The items of one file: a YAML file is one item; a markdown file is one item per `## ` section,
/// preceded by the text before the first one.
pub(crate) fn items(shown: &str, text: &str) -> Vec<Hit> {
    if Path::new(shown).extension().is_none_or(|e| e != "md") {
        return vec![hit(shown, None, shown, text)];
    }
    let mut out = Vec::new();
    let mut title = shown.to_owned();
    let mut slug_key: Option<String> = None;
    let mut body: Vec<&str> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut fenced = false;
    let mut first_heading = None;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        let section = (!fenced).then(|| line.strip_prefix("## ")).flatten();
        if let Some(heading) = section {
            flush(&mut out, shown, &title, slug_key.take(), &body);
            body.clear();
            let heading = heading.trim();
            let base = match slug(heading) {
                s if s.is_empty() => "section".to_owned(),
                s => s,
            };
            let mut key = base.clone();
            let mut n = 1;
            while seen.contains(&key) {
                n += 1;
                key = format!("{base}-{n}");
            }
            seen.push(key.clone());
            heading.clone_into(&mut title);
            slug_key = Some(key);
            continue;
        }
        if !fenced && slug_key.is_none() && first_heading.is_none() {
            first_heading = line.strip_prefix("# ").map(|h| h.trim().to_owned());
            if let Some(h) = &first_heading {
                title.clone_from(h);
            }
        }
        body.push(line);
    }
    flush(&mut out, shown, &title, slug_key, &body);
    out
}

fn flush(out: &mut Vec<Hit>, shown: &str, title: &str, key: Option<String>, body: &[&str]) {
    let text = body.join("\n");
    if !text.trim().is_empty() || key.is_some() {
        out.push(hit(shown, key, title, text.trim()));
    }
}

fn hit(shown: &str, slug: Option<String>, title: &str, text: &str) -> Hit {
    Hit {
        reference: MemoryRef::Project {
            path: shown.to_owned(),
            slug,
        },
        scope: MemoryScope::Project,
        title: title.to_owned(),
        text: text.to_owned(),
        source: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_splits_in_sections_and_keeps_fenced_headings_in_the_body() {
        let text = "# Title\nintro\n## Data model\nrows\n```\n## not a section\n```\n## Data model\nagain\n";
        let hits = items(".fogon/specs/X-1.md", text);
        let refs: Vec<_> = hits.iter().map(|h| h.reference.to_string()).collect();
        assert_eq!(
            refs,
            [
                "project:.fogon/specs/X-1.md",
                "project:.fogon/specs/X-1.md#data-model",
                "project:.fogon/specs/X-1.md#data-model-2"
            ]
        );
        assert_eq!(hits[0].title, "Title");
        assert!(hits[1].text.contains("## not a section"));
    }

    #[test]
    fn yaml_is_one_item() {
        let hits = items(".fogon/contracts/a.yaml", "a: 1\n");
        assert_eq!(hits.len(), 1);
        assert_eq!(
            hits[0].reference.to_string(),
            "project:.fogon/contracts/a.yaml"
        );
    }

    #[test]
    fn a_file_whose_opened_inode_differs_from_the_checked_one_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.md"), dir.path().join("b.md"));
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        let checked_a = fs::symlink_metadata(&a).unwrap();
        assert_eq!(read_checked(&a, &checked_a).as_deref(), Some("a"));
        if cfg!(unix) {
            assert_eq!(read_checked(&b, &checked_a), None);
        }
    }

    #[test]
    fn a_file_that_grew_or_is_not_utf8_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, [0xff, 0xfe]).unwrap();
        let meta = fs::symlink_metadata(&path).unwrap();
        assert_eq!(read_checked(&path, &meta), None);
        fs::write(&path, vec![b'x'; usize::try_from(MAX_FILE).unwrap() + 1]).unwrap();
        assert_eq!(read_checked(&path, &meta), None);
    }
}
