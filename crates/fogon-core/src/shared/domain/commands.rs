//! What a program or a `multica` subcommand is, for the guard, for the approval cards and for
//! `fogon permissions install` (FOGO-85, "What can never be allowed from the app", CISO F2).
//!
//! One source of truth: the guard imports its own lists from here (unchanged), the refusal parser
//! of the approval cards classifies with the same lists, and the install re-checks every `allow`
//! entry of `factory.yaml` against them.

/// Never allowed as the command of a segment (the guard's own list, moved here unchanged).
pub const FORBIDDEN_COMMANDS: [(&str, &str); 29] = [
    // L1 (FOGO-79): launchers run another command the guard cannot read.
    ("xargs", "running another command"),
    ("nohup", "running another command"),
    ("nice", "running another command"),
    ("timeout", "running another command"),
    ("gtimeout", "running another command"),
    ("time", "running another command"),
    ("command", "running another command"),
    ("builtin", "running another command"),
    ("stdbuf", "running another command"),
    ("watch", "running another command"),
    ("parallel", "running another command"),
    ("script", "running another command"),
    ("unbuffer", "running another command"),
    ("setsid", "running another command"),
    ("caffeinate", "running another command"),
    ("chroot", "running another command"),
    ("flock", "running another command"),
    ("sudo", "privilege escalation"),
    ("su", "privilege escalation"),
    ("eval", "dynamic execution"),
    ("exec", "dynamic execution"),
    ("source", "dynamic execution"),
    (".", "dynamic execution"),
    ("env", "reading the environment"),
    ("printenv", "reading the environment"),
    ("export", "reading the environment"),
    ("declare", "reading the environment"),
    ("set", "reading the environment"),
    ("typeset", "reading the environment"),
];

/// The interpreters of the guard's `inline interpreter` pattern (moved here unchanged).
pub const INTERPRETERS: [&str; 8] = [
    "bash", "sh", "zsh", "python", "python3", "node", "ruby", "perl",
];

/// Programs that run arbitrary code, reach the network or change the machine: never allowed from
/// an approval card, and refused by `fogon permissions install` when a `factory.yaml` lists one.
pub const HARD_DENY: [&str; 74] = [
    // Shells and code runners.
    "fish",
    "dash",
    "ksh",
    "csh",
    "tcsh",
    "awk",
    "gawk",
    "mawk",
    "nawk",
    "sed",
    "lua",
    "luajit",
    "php",
    "tclsh",
    "wish",
    "expect",
    "deno",
    "bun",
    "bunx",
    "npx",
    "pnpx",
    "irb",
    "jshell",
    "R",
    "Rscript",
    "julia",
    "swift",
    "osascript",
    "gdb",
    "lldb",
    "vi",
    "vim",
    "nvim",
    "emacs",
    "less",
    "more",
    "find",
    "open",
    "docker",
    "podman",
    "colima",
    "crontab",
    "at",
    // CISO N7: the Python launchers and installers.
    "uv",
    "uvx",
    "pipx",
    "pip",
    "poetry",
    // Network.
    "ssh",
    "scp",
    "sftp",
    "rsync",
    "curl",
    "wget",
    "nc",
    "ncat",
    "socat",
    "telnet",
    "ftp",
    // CISO N7.
    "openssl",
    "dig",
    "nslookup",
    // The machine and its secrets.
    "security",
    "launchctl",
    "defaults",
    "chmod",
    "chown",
    "chflags",
    "rm",
    "dd",
    "kill",
    "pkill",
    "killall",
    "fogon",
];

/// Read-only tools an approval card may allow without a warning (exact name, no version).
pub const KNOWN_SAFE: [&str; 24] = [
    "ls", "cat", "head", "tail", "wc", "grep", "rg", "diff", "jq", "tree", "stat", "file", "sort",
    "uniq", "cut", "tr", "echo", "printf", "pwd", "basename", "dirname", "realpath", "date",
    "which",
];

/// The programs of [`KNOWN_SAFE`] that cannot write or run a file through an option (`sort -o`,
/// `tree -o` write; `rg --pre` runs a command), so only these are allowable without a warning.
pub(super) const READ_ONLY: [&str; 21] = [
    "ls", "cat", "head", "tail", "wc", "grep", "diff", "jq", "stat", "file", "uniq", "cut", "tr",
    "echo", "printf", "pwd", "basename", "dirname", "realpath", "date", "which",
];

/// Programs the guard scopes with its own rules (protected pushes, merges, `api`, `auth`): the
/// only ones outside the lists above that may be allowed, with the code-running warning.
pub(super) const SCOPED_PROGRAMS: [&str; 2] = ["git", "gh"];

/// The project's code runners: allowable, but allowing one lets the station run whatever the
/// repository's build scripts contain.
pub const PROJECT_RUNNERS: [&str; 15] = [
    "cargo", "make", "just", "npm", "pnpm", "yarn", "go", "rustc", "gcc", "cc", "clang", "pytest",
    "tox", "gradle", "mvn",
];

/// The `multica` words an approval card may allow (anything else is hard-denied, so the roles
/// stay apart). Nothing under `agent`, `auth`, `login`, `config`, `daemon`, `workspace`, `member`,
/// `runtime`, `squad`, `autopilot`, `skill`, `project`, `workflow`, `chat` or `env` is here.
pub const APPROVABLE_MULTICA: [&str; 16] = [
    "issue get",
    "issue list",
    "issue children",
    "issue runs",
    "issue pull-requests",
    "issue comment list",
    "issue comment add",
    "issue metadata get",
    "issue metadata list",
    "issue metadata set",
    "issue status",
    "issue assign",
    "issue create",
    "issue update",
    "repo checkout",
    "version",
];

/// The words that can move an issue between gates or reset its review counters (CISO N8).
pub const WORKFLOW_MULTICA: [&str; 4] = [
    "issue status",
    "issue assign",
    "issue metadata set",
    "issue update",
];

/// The longest program name a rule may hold.
const MAX_PROGRAM: usize = 32;

/// Why a card warns that allowing the program runs code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunsCodeReason {
    /// A code runner of the project (`cargo`, `make`, `npm`, ...).
    ProjectRunner,
    /// A program on no list.
    UnknownProgram,
}

impl RunsCodeReason {
    /// The word the API uses.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::ProjectRunner => "project_runner",
            Self::UnknownProgram => "unknown_program",
        }
    }
}

/// What a program is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramClass {
    /// Never from the app: forbidden, an interpreter, hard-denied, or not a program name.
    Never,
    /// May be allowed; `runs_code` says why the human gets a warning, if so.
    Allowable {
        /// Why allowing it runs code, when it does.
        runs_code: Option<RunsCodeReason>,
    },
}

/// Whether `name` is `[a-z0-9][a-z0-9._+-]{0,31}`.
#[must_use]
pub fn is_program_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.len() <= MAX_PROGRAM
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._+-".contains(c))
}

/// The name without a trailing version, `-?[0-9][0-9.]*$` (CISO N7): `python3.12` is `python`,
/// `node22` is `node`, `gcc-14` is `gcc`. A name made only of a version becomes empty.
#[must_use]
pub fn strip_version(name: &str) -> &str {
    let bytes = name.as_bytes();
    let mut start = bytes.len();
    while start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.') {
        start -= 1;
    }
    // The match begins at the first digit of that run (a leading `.` is not part of a version).
    while start < bytes.len() && bytes[start] == b'.' {
        start += 1;
    }
    if start == bytes.len() {
        return name;
    }
    if start > 0 && bytes[start - 1] == b'-' {
        start -= 1;
    }
    &name[..start]
}

fn is_denied(name: &str) -> bool {
    FORBIDDEN_COMMANDS
        .iter()
        .any(|(forbidden, _)| *forbidden == name)
        || INTERPRETERS.contains(&name)
        || HARD_DENY.contains(&name)
}

/// Classifies the name of a program. The matching of every list uses the name without its
/// trailing version; `KNOWN_SAFE` matches the exact name.
#[must_use]
pub fn classify_program(name: &str) -> ProgramClass {
    if !is_program_name(name) {
        return ProgramClass::Never;
    }
    let stripped = strip_version(name);
    if is_denied(name) || is_denied(stripped) {
        return ProgramClass::Never;
    }
    // An explicit allow-list: every other program is never allowable from the app, because a
    // write-capable one (cp, tee, tar, sqlite3, ...) would bypass `deny_write`, which the guard
    // only checks on redirections.
    let runs_code = if READ_ONLY.contains(&name) {
        None
    } else if PROJECT_RUNNERS.contains(&stripped) || PROJECT_RUNNERS.contains(&name) {
        Some(RunsCodeReason::ProjectRunner)
    } else if SCOPED_PROGRAMS.contains(&name) {
        Some(RunsCodeReason::UnknownProgram)
    } else {
        return ProgramClass::Never;
    };
    ProgramClass::Allowable { runs_code }
}

/// What `multica` words are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MulticaClass {
    /// Not on the allow-list: never from the app.
    Never,
    /// May be allowed.
    Allowable {
        /// The words can move issues between gates or reset review counters (CISO N8).
        affects_workflow: bool,
    },
}

/// Whether `words` are one to three words of `[a-z-]{1,24}` separated by one space.
#[must_use]
pub fn is_multica_words(words: &str) -> bool {
    let parts: Vec<&str> = words.split(' ').collect();
    (1..=3).contains(&parts.len())
        && parts.iter().all(|part| {
            (1..=24).contains(&part.len())
                && part.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
        })
}

/// Classifies `multica` words (exactly as the guard shows them in its refusal).
#[must_use]
pub fn classify_multica(words: &str) -> MulticaClass {
    if !is_multica_words(words) || !APPROVABLE_MULTICA.contains(&words) {
        return MulticaClass::Never;
    }
    MulticaClass::Allowable {
        affects_workflow: WORKFLOW_MULTICA.contains(&words),
    }
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
