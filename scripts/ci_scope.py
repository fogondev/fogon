"""Decide whether a pull request needs the heavy CI jobs (test, coverage, deny).

They are skipped only when every changed file matches .github/docs-only-paths.txt. Any doubt runs them: a file
outside the list, an empty diff, or an error (the job fails, and it is a required check).

Usage: git diff --name-only BASE...HEAD | python3 scripts/ci_scope.py   -> prints code=true or code=false
"""

import sys
from pathlib import Path

from check_experiment import matches, parse_patterns

LIST = Path(__file__).resolve().parent.parent / ".github" / "docs-only-paths.txt"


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
