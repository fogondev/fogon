#!/usr/bin/env python3
"""PreToolUse guard for Fogón role agents (Phase 1, D17).

Claude Code runs this hook before every tool call. It reads the role policy
(generated from the ROLE.md `permissions` header) and blocks anything outside
it by exiting with code 2. The Multica daemon forces bypassPermissions, so this
hook, not `permissions.allow`, is what limits the agent.

Defense in depth only: the real boundary is the dedicated `fogon` macOS user and
the Multica account scoped to one workspace (D32).

Stdlib only (runs with the system Python 3.9). Phase 2 replaces it with the
fogon-providers crate.
"""
import fnmatch
import json
import os
import re
import shlex
import sys

# Read-only helpers every role may run on top of its own `commands`.
SAFE_COMMANDS = {
    "cat", "cd", "cut", "diff", "echo", "false", "file", "find", "grep", "head",
    "jq", "ls", "mkdir", "printf", "pwd", "realpath", "rg", "sort", "stat", "tail",
    "test", "tr", "true", "uniq", "wc", "which", "[",
}

# `git` plus its global options (`-C <dir>`, `--no-pager`, ...) before the subcommand.
GIT = r"\bgit(?:\s+-[^\s;&|]+(?:\s+[^-\s;&|][^\s;&|]*)?)*\s+"

# Never allowed, whatever the role says.
FORBIDDEN_PATTERNS = [
    (r"\$\(|`", "command substitution"),
    (r"CLAUDE_CODE_OAUTH_TOKEN|MULTICA_TOKEN|_API_TOKEN|GH_TOKEN|GITHUB_TOKEN", "reading credentials"),
    (r"claude-oauth-token|github-token|\.netrc|(~|\$HOME|/Users/[^/]+)/(\.multica|\.ssh|\.config/gh|\.claude)(/|$)", "reading credentials"),
    (GIT + r"push\b.*(--force|-f\b|--mirror|--delete|\s:)", "destructive git push"),
    (GIT + r"push\b.*\b(main|master|develop)\b", "pushing to a protected branch"),
    # `-c alias.x='!cmd'`, aliases, hooks or pagers would run any command and skip the allowlist.
    (r"\bgit(?:\s+-[^\s;&|]+(?:\s+[^-\s;&|][^\s;&|]*)?)*?\s+(?:-c\b|--config-env\b)", "changing git configuration"),
    (GIT + r"config\b(?!\s+(?:--get|--get-all|--get-regexp|--list|-l)\b)", "changing git configuration"),
    (r"\bgh\s+pr\s+merge\b", "merging is the human's decision"),
    (r"\bgh\s+(repo\s+delete|secret|auth|api)\b", "GitHub admin or raw API"),
    (r"\bfind\b.*\s-(exec|execdir|delete|ok)\b", "find with side effects"),
    (r"\bsed\b.*\s-i\b", "in-place edit through the shell"),
    (r"\b(bash|sh|zsh|python3?|node|ruby|perl)\s+-c\b", "inline interpreter"),
]

# Never allowed as the command of a segment.
FORBIDDEN_COMMANDS = {
    "sudo": "privilege escalation", "su": "privilege escalation",
    "eval": "dynamic execution", "exec": "dynamic execution", "source": "dynamic execution", ".": "dynamic execution",
    "env": "reading the environment", "printenv": "reading the environment", "export": "reading the environment",
    "declare": "reading the environment", "set": "reading the environment", "typeset": "reading the environment",
}

# Claude Code tools that never touch the filesystem or the network.
FREE_TOOLS = {"TodoWrite", "Task", "Agent", "ExitPlanMode", "ToolSearch", "Skill", "BashOutput", "KillShell", "KillBash"}
WRITE_TOOLS = {"Write", "Edit", "MultiEdit", "NotebookEdit"}
READ_TOOLS = {"Read", "Grep", "Glob", "LS"}
NETWORK_TOOLS = {"WebFetch", "WebSearch"}

# Variables that change which program runs or what it loads: setting them redirects an allowed command.
HIJACK_VARIABLE = re.compile(
    r"^(?!GIT_(?:AUTHOR|COMMITTER)_(?:NAME|EMAIL|DATE)=)"  # commit identity is harmless
    r"(?:PATH|MULTICA_CLI_PATH|HOME|XDG_[A-Z_]*|BASH_ENV|ENV|ZDOTDIR|IFS|PAGER|EDITOR|VISUAL|SHELL|"
    r"GIT_[A-Z_]*|GH_[A-Z_]*|DYLD_[A-Z_]*|LD_[A-Z_]*|NODE_OPTIONS|PYTHONPATH|PYTHONSTARTUP|RUSTC_WRAPPER|"
    r"CARGO_[A-Z_]*_RUNNER|[A-Z_]*_PAGER)=",
    re.IGNORECASE,  # zsh ties `path` to `PATH`
)

def split_segments(command):
    """Splits a command line into simple commands at `||`, `&&`, `;`, `|`, newlines and a lone `&`
    (run in background), but never inside quotes: `-m "A & B"` is one word. `2>&1` and `&>` are
    redirections, not separators."""
    segments, current, quote, i = [], [], None, 0
    while i < len(command):
        char = command[i]
        if quote:
            current.append(char)
            if char == "\\" and quote == '"' and i + 1 < len(command):
                current.append(command[i + 1])
                i += 1
            elif char == quote:
                quote = None
        elif char == "\\" and i + 1 < len(command):
            current.extend(command[i:i + 2])
            i += 1
        elif char in "'\"":
            quote = char
            current.append(char)
        elif command.startswith(("||", "&&"), i):
            segments.append("".join(current))
            current = []
            i += 1
        elif char in ";|\n" or (char == "&" and command[i - 1:i] not in ("<", ">", "&")
                                 and command[i + 1:i + 2] not in (">", "&")):
            segments.append("".join(current))
            current = []
        else:
            current.append(char)
        i += 1
    segments.append("".join(current))
    return segments
REDIRECT = re.compile(r"(?:\d?>>?|&>)\s*([^\s;&|]+)")


class Blocked(Exception):
    pass


def matches(path, patterns):
    for pattern in patterns:
        if fnmatch.fnmatch(path, pattern):
            return True
        # "**/x" also matches "x" at the root.
        if pattern.startswith("**/") and fnmatch.fnmatch(path, pattern[3:]):
            return True
    return False


def relative_to_root(path, root):
    full = os.path.realpath(os.path.join(root, os.path.expanduser(path)))
    rel = os.path.relpath(full, os.path.realpath(root))
    if rel == ".." or rel.startswith("../"):
        raise Blocked(f"path outside the workspace: {path}")
    return rel


def repo_relative(rel, root):
    """Path relative to the git checkout that contains it, if any.

    Multica checks repositories out into subdirectories of the run workdir
    (`multica repo checkout`), so `.fogon/specs/x.md` of the project lives at
    `<repo>/.fogon/specs/x.md` relative to the workdir.
    """
    parts = rel.split(os.sep)
    for i in range(len(parts) - 1, 0, -1):
        if os.path.exists(os.path.join(root, *parts[:i], ".git")):
            return os.path.join(*parts[i:])
    return None


def check_write(path, policy, root):
    rel = relative_to_root(path, root)
    candidates = [rel]
    in_repo = repo_relative(rel, root)
    if in_repo:
        candidates.append(in_repo)
    if not any(matches(c, policy.get("write", [])) for c in candidates):
        raise Blocked(f"write not allowed: {rel}")
    if any(matches(c, policy.get("deny_write", [])) for c in candidates):
        raise Blocked(f"write denied for this role: {rel}")


def check_read(path, root):
    full = os.path.realpath(os.path.expanduser(path)) if path else ""
    for pattern, reason in FORBIDDEN_PATTERNS:
        if reason == "reading credentials" and re.search(pattern, full):
            raise Blocked(reason)


def check_bash(command, policy, root):
    normalized = command.replace('"$MULTICA_CLI_PATH"', "multica").replace("$MULTICA_CLI_PATH", "multica")
    # Quotes and backslashes do not change the words the shell runs (`gh "auth"` is `gh auth`), so the
    # patterns are also checked with them removed.
    unquoted = re.sub(r"[\"'\\]", "", normalized)
    for pattern, reason in FORBIDDEN_PATTERNS:
        if re.search(pattern, normalized) or re.search(pattern, unquoted):
            raise Blocked(reason)
    for target in REDIRECT.findall(normalized):
        if target != "/dev/null" and not target.startswith("&"):
            check_write(target, policy, root)
    allowed = SAFE_COMMANDS | set(policy.get("commands", []))
    for segment in split_segments(normalized):
        segment = REDIRECT.sub(" ", segment).strip()
        if not segment:
            continue
        try:
            words = shlex.split(segment)
        except ValueError:
            raise Blocked("unparsable command")
        # Skip leading VAR=value assignments, except those that redirect which program runs.
        while words and re.match(r"^[A-Za-z_][A-Za-z0-9_]*=", words[0]):
            if HIJACK_VARIABLE.match(words[0]):
                raise Blocked("changing how commands are found")
            words = words[1:]
        if not words:
            continue
        name = os.path.basename(words[0])
        if name in FORBIDDEN_COMMANDS:
            raise Blocked(FORBIDDEN_COMMANDS[name])
        if name not in allowed:
            raise Blocked(f"command not allowed for this role: {name}")


def decide(event, policy):
    tool = event.get("tool_name", "")
    data = event.get("tool_input") or {}
    root = event.get("cwd") or os.getcwd()
    if tool in FREE_TOOLS or tool.startswith("mcp__"):
        return
    if tool == "Bash":
        check_bash(data.get("command", ""), policy, root)
    elif tool in WRITE_TOOLS:
        check_write(data.get("file_path") or data.get("notebook_path", ""), policy, root)
    elif tool in READ_TOOLS:
        check_read(data.get("file_path") or data.get("path", ""), root)
    elif tool in NETWORK_TOOLS:
        if not policy.get("network", False):
            raise Blocked("network not allowed for this role")
    else:
        raise Blocked(f"tool not allowed: {tool}")


def main(argv):
    # Claude Code blocks a tool call only on exit code 2; any other failure would let it through.
    # So every error (missing or malformed policy, malformed event, a bug here) blocks.
    try:
        policy_path = argv[argv.index("--policy") + 1] if "--policy" in argv else os.environ["FOGON_POLICY"]
        with open(policy_path) as f:
            policy = json.load(f)
        if not isinstance(policy, dict):
            raise ValueError("policy is not an object")
        event = json.load(sys.stdin)
        if not isinstance(event, dict) or not isinstance(event.get("tool_input", {}), dict):
            raise ValueError("event is not an object")
        decide(event, policy)
    except Blocked as exc:
        report(f"fogon policy ({policy.get('role', '?')}): {exc}")
        return 2
    except BaseException as exc:  # noqa: BLE001 - fail closed on anything unexpected, interrupts included
        report(f"fogon policy: blocked: the guard could not check this call ({type(exc).__name__})")
        return 2
    return 0


def report(message):
    # Writing the reason must never change the decision.
    try:
        print(message, file=sys.stderr)
    except BaseException:  # noqa: BLE001
        pass


if __name__ == "__main__":
    sys.exit(main(sys.argv))
