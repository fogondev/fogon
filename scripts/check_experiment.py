"""A pull request that changes a brigade input names its experiment card, or states that it is a fix (D85).

The brigade's inputs are the globs in docs/experiments/brigade-inputs.txt. The pull request body declares one line:

    Experiment: E-NNN          the card docs/experiments/E-NNN-<name>.md, a regular file in the pull request's tree
    Experiment: fix: <reason>  a bug or security fix, proven by tests
    Experiment: frozen: <reason>  a change made while experiments are frozen until v1 (D92)

Usage (CI): PR_BODY="<body>" python3 scripts/check_experiment.py --base <base sha>
Exit 0 when the rule holds, 1 when it does not, 2 on a usage or git error.
"""

import argparse
import os
import re
import subprocess
import sys
from pathlib import Path

INPUTS = Path("docs/experiments/brigade-inputs.txt")
CARDS = Path("docs/experiments")
LINE = re.compile(r"^\s*experiment:[ \t]*(.*?)[ \t]*\r?$", re.IGNORECASE | re.MULTILINE)
CARD_ID = re.compile(r"E-[0-9]{3}")
HELP = (
    "Add one line to the pull request body:\n"
    "  Experiment: E-NNN          (the card docs/experiments/E-NNN-<name>.md, see docs/experiments/README.md)\n"
    "  Experiment: fix: <reason>  (a bug or security fix, proven by its tests)\n"
    "  Experiment: frozen: <reason>  (experiments are frozen until v1, D92)"
)


def glob_to_regex(glob: str) -> re.Pattern:
    out = []
    i = 0
    while i < len(glob):
        if glob.startswith("**", i):
            out.append(".*")
            i += 2
        elif glob[i] == "*":
            out.append("[^/]*")
            i += 1
        elif glob[i] == "?":
            out.append("[^/]")
            i += 1
        else:
            out.append(re.escape(glob[i]))
            i += 1
    return re.compile("".join(out) + r"\Z")


def parse_patterns(text: str) -> list:
    lines = (line.split("#", 1)[0].strip() for line in text.splitlines())
    return [glob_to_regex(line) for line in lines if line]


def matches(path: str, patterns: list) -> bool:
    return any(p.match(path) for p in patterns)


def declared(body: str):
    found = LINE.search(body or "")
    return found.group(1) if found else None


def check(changed: list, body: str, patterns: list, root: Path):
    touched = sorted(p for p in changed if matches(p, patterns))
    if not touched:
        return True, "no brigade input changed: no experiment card needed"
    listing = "\n".join(f"  {p}" for p in touched)
    value = declared(body)
    if value is None:
        return False, f"this pull request changes brigade inputs (D85):\n{listing}\n{HELP}"
    head, _, rest = value.partition(":")
    if head.strip().lower() == "fix":
        reason = rest.strip()
        if reason:
            return True, f"declared as a fix: {reason}"
        return False, f"`Experiment: fix` needs a reason: `Experiment: fix: <reason>`\n{listing}"
    if head.strip().lower() == "frozen":
        reason = rest.strip()
        if reason:
            return True, f"experiments are frozen until v1 (D92): {reason}"
        return False, f"`Experiment: frozen` needs a reason: `Experiment: frozen: <reason>`\n{listing}"
    if CARD_ID.fullmatch(value):
        cards = sorted(
            p for p in (root / CARDS).glob(f"{value}-*.md") if p.is_file() and not p.is_symlink()
        )
        if cards:
            return True, f"experiment card: {cards[0].relative_to(root)}"
        return False, f"no card {value} in {CARDS}/ ({value}-<name>.md)\n{listing}\n{HELP}"
    return False, f"unknown experiment declaration `{value}`\n{listing}\n{HELP}"


def changed_files(base: str) -> list:
    out = subprocess.run(
        ["git", "diff", "--name-only", "--no-renames", f"{base}...HEAD"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return [line for line in out.splitlines() if line]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", required=True, help="the base commit of the pull request")
    args = parser.parse_args()
    root = Path.cwd()
    try:
        patterns = parse_patterns((root / INPUTS).read_text())
        changed = changed_files(args.base)
    except (OSError, subprocess.CalledProcessError) as err:
        print(f"error: {err}", file=sys.stderr)
        return 2
    ok, message = check(changed, os.environ.get("PR_BODY", ""), patterns, root)
    print(message)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
