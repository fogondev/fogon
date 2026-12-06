#!/usr/bin/env bash
# Fails when build, coverage or scratch artifacts are tracked by git.
# Checks the index, so it also catches files staged but not yet committed.
set -euo pipefail

pattern='(^|/)(.*\.profraw|.*\.profdata|lcov\.info|mutants\.out[^/]*/.*|target/.*|\.fogon/tmp/.*|\.env|\.env\.[^/]*|.*\.rs\.bk|\.DS_Store)$'

found=$(git ls-files | grep -E "$pattern" | grep -vE '(^|/)\.env\.example$' || true)

if [ -n "$found" ]; then
  echo "error: build artifacts or scratch files are tracked by git:" >&2
  echo "$found" >&2
  echo "Remove them (git rm --cached) and fix the tool that wrote them." >&2
  exit 1
fi
echo "no stray artifacts tracked"
