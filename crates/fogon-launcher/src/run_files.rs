//! The files of a run that must exist inside the sandbox or the container (D122): the tool
//! configuration, which holds the run's secret, and the policy of the guard.
//!
//! They never travel on a command line. Each file goes to the in-sandbox shell as a variable of
//! the run's private env file (base64, so any text fits one line); a small prologue writes it
//! with mode 0600 in a directory of mode 0700, unsets the variable, and only then starts the
//! program, so the program's own environment never holds the content.

use std::fmt::Write as _;
use std::path::{Component, Path};

use fogon_core::work::runtime::RunFile;

/// The variable that carries file `index`.
fn variable(index: usize) -> String {
    format!("FOGON_FILE_{index}")
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding, no line breaks (what `base64 -d` reads).
fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        let sextet = |shift: u32| char::from(ALPHABET[((n >> shift) & 63) as usize]);
        out.push(sextet(18));
        out.push(sextet(12));
        out.push(if chunk.len() > 1 { sextet(6) } else { '=' });
        out.push(if chunk.len() > 2 { sextet(0) } else { '=' });
    }
    out
}

/// A path the prologue can quote and the launcher can trust: absolute, normalized, plain
/// characters, and a directory of its own (at least two components above the file).
fn check_path(path: &Path) -> Result<String, String> {
    let text = path.display().to_string();
    let plain = text
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b));
    let normal = path
        .components()
        .all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
    let depth = path.components().count();
    if !path.is_absolute() || !plain || !normal || depth < 4 {
        return Err(format!(
            "the run file {text} must be an absolute path of plain characters in a directory of its own"
        ));
    }
    Ok(text)
}

/// What the launcher adds to the run for its files.
#[derive(Debug, Default)]
pub(crate) struct Prologue {
    /// Shell text to run before the program (empty without files).
    pub(crate) script: String,
    /// The variables that carry the contents (for the env file).
    pub(crate) env: Vec<(String, String)>,
    /// The paths written, which the launcher removes when the run ends.
    pub(crate) paths: Vec<String>,
}

/// The prologue of `files`.
///
/// # Errors
/// A message when a path cannot be written safely.
pub(crate) fn prologue(files: &[RunFile]) -> Result<Prologue, String> {
    let mut out = Prologue::default();
    for (index, file) in files.iter().enumerate() {
        let path = check_path(&file.path)?;
        let dir = file
            .path
            .parent()
            .map_or_else(String::new, |dir| dir.display().to_string());
        let name = variable(index);
        let _ = write!(
            out.script,
            "umask 077; mkdir -p '{dir}' && chmod 700 '{dir}' && rm -f '{path}' && printf %s \"${name}\" | base64 -d > '{path}' && chmod 400 '{path}' && unset {name} || exit 126; "
        );
        out.env.push((name, base64(file.content.as_bytes())));
        out.paths.push(path);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn file(path: &str, content: &str) -> RunFile {
        RunFile {
            path: PathBuf::from(path),
            content: content.to_owned(),
        }
    }

    #[test]
    fn base64_matches_the_reference_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"foo"[..2].as_ref()), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn a_file_is_written_private_and_its_variable_unset_before_the_program_starts() {
        let p = prologue(&[file("/tmp/fogon-run-files/mcp.json", "{\"a\":1}\n")]).unwrap();
        assert!(p.script.contains("umask 077"));
        assert!(p.script.contains("chmod 700 '/tmp/fogon-run-files'"));
        assert!(
            p.script
                .contains("chmod 400 '/tmp/fogon-run-files/mcp.json'"),
            "the run's files are read-only"
        );
        assert!(
            p.script
                .contains("base64 -d > '/tmp/fogon-run-files/mcp.json'")
        );
        assert!(p.script.contains("unset FOGON_FILE_0"));
        assert_eq!(p.env, [("FOGON_FILE_0".to_owned(), base64(b"{\"a\":1}\n"))]);
        assert!(
            !p.script.contains("a\":1"),
            "the content is not in the script"
        );
    }

    #[test]
    fn a_path_that_is_not_plain_or_has_no_directory_of_its_own_is_refused() {
        for path in [
            "relative/x.json",
            "/tmp/x.json",
            "/tmp/../etc/x.json",
            "/tmp/a b/x.json",
            "/tmp/a'b/x.json",
        ] {
            assert!(prologue(&[file(path, "x")]).is_err(), "{path}");
        }
    }
}
