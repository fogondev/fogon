//! A tiny strict flag parser: an unknown flag is `unsupported`, never ignored.

use crate::Fail;

/// Parsed arguments of one subcommand.
pub(crate) struct Parsed {
    pub(crate) positionals: Vec<String>,
    flags: Vec<(String, String)>,
    switches: Vec<String>,
}

impl Parsed {
    /// The last value given for a flag.
    pub(crate) fn value(&self, name: &str) -> Option<&str> {
        self.flags
            .iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// Every value given for a repeatable flag, in order.
    pub(crate) fn values(&self, name: &str) -> Vec<&str> {
        self.flags
            .iter()
            .filter(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    /// Whether a switch was given.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.switches.iter().any(|s| s == name)
    }

    /// Whether `--output json` was asked for.
    pub(crate) fn json(&self) -> bool {
        self.value("output") == Some("json")
    }

    /// Exactly `n` positionals, else a usage error.
    pub(crate) fn expect(&self, n: usize, usage: &str) -> Result<&[String], Fail> {
        if self.positionals.len() == n {
            Ok(&self.positionals)
        } else {
            Err(Fail::Failed(format!("usage: {usage}")))
        }
    }
}

/// The long name of a short flag the real CLIs have: `gh`'s `-s` is `--state`.
fn short(arg: &str) -> Option<&'static str> {
    match arg {
        "-s" => Some("state"),
        _ => None,
    }
}

/// Parses `args` with the given switches (no value) and value flags (names without `--`).
pub(crate) fn parse(args: &[&str], switches: &[&str], values: &[&str]) -> Result<Parsed, Fail> {
    let mut parsed = Parsed {
        positionals: Vec::new(),
        flags: Vec::new(),
        switches: Vec::new(),
    };
    let mut i = 0;
    while i < args.len() {
        let arg = args[i];
        i += 1;
        let Some(flag) = arg.strip_prefix("--") else {
            // A short flag is the one the real CLIs share (`-s`), only where its long form is taken.
            // `multica` has no `-o`: cobra refuses it itself, which is a failure, not an unsupported call.
            if arg == "-o" && values.contains(&"output") {
                return Err(Fail::Bare(
                    "Error: unknown shorthand flag: 'o' in -o".to_owned(),
                ));
            }
            if let Some(long) = short(arg).filter(|l| values.contains(l)) {
                let v = args
                    .get(i)
                    .ok_or_else(|| Fail::Failed(format!("flag {arg} needs a value")))?;
                i += 1;
                parsed.flags.push((long.to_string(), (*v).to_string()));
                continue;
            }
            if arg.len() > 1 && arg.starts_with('-') {
                return Err(Fail::Unsupported(format!("flag {arg}")));
            }
            parsed.positionals.push(arg.to_string());
            continue;
        };
        let (name, inline) = match flag.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (flag, None),
        };
        if switches.contains(&name) && inline.is_none() {
            parsed.switches.push(name.to_string());
        } else if values.contains(&name) {
            let value = if let Some(v) = inline {
                v
            } else {
                let v = args
                    .get(i)
                    .ok_or_else(|| Fail::Failed(format!("flag --{name} needs a value")))?;
                i += 1;
                (*v).to_string()
            };
            parsed.flags.push((name.to_string(), value));
        } else {
            return Err(Fail::Unsupported(format!("flag --{name}")));
        }
    }
    Ok(parsed)
}
