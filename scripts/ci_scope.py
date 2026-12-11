"""Decide whether a pull request needs the Rust CI jobs (coverage, deny).

They are skipped only when every changed file matches .github/no-rust-paths.txt. Any doubt runs them: a file
outside the list, an empty diff, or an error (the job fails, and it is a required check).

Usage: git diff --name-only BASE...HEAD | python3 scripts/ci_scope.py   -> prints code=true or code=false
"""

import re
import sys
from pathlib import Path

LIST = Path(__file__).resolve().parent.parent / ".github" / "no-rust-paths.txt"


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


def load_patterns(path: Path) -> list:
    return parse_patterns(path.read_text())


def needs_code_checks(files, patterns) -> bool:
    changed = [f.strip() for f in files if f.strip()]
    if not changed:
        return True
    return not all(matches(f, patterns) for f in changed)


def main() -> int:
    code = needs_code_checks(sys.stdin.read().splitlines(), load_patterns(LIST))
    print(f"code={'true' if code else 'false'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
