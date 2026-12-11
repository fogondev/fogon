# Quality gates. CI runs the same targets, so `make check` locally is what CI checks.
.PHONY: check fmt lint test doctest coverage deny machete typos arch docs scripts artifacts mutants experiment

COVERAGE_MIN ?= 80

check: fmt lint test coverage deny machete typos arch docs scripts artifacts

fmt:
	cargo fmt --all --check

lint:
	cargo clippy --workspace --all-targets --all-features --locked -- -D warnings

test: doctest
	cargo nextest run --workspace --all-features --locked

# The doctests: llvm-cov does not run them, so CI's `coverage` job runs this target after `make coverage` (D97).
doctest:
	cargo test --workspace --doc --locked

coverage:
	cargo llvm-cov nextest --workspace --all-features --locked --fail-under-lines $(COVERAGE_MIN) --lcov --output-path lcov.info
	cargo llvm-cov report --summary-only

deny:
	cargo deny check

machete:
	cargo machete

typos:
	typos

arch:
	python3 scripts/check_architecture.py

docs:
	RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked

# Python tooling: tests of the scripts (architecture check).
scripts:
	python3 -m unittest discover -s scripts
	python3 -m unittest discover -s scripts/desktop
	python3 scripts/desktop/gate_checks.py

# No build, coverage or scratch artifacts tracked by git (.profraw, lcov.info, target/, ...).
artifacts:
	bash scripts/check_stray_artifacts.sh

mutants:
	cargo mutants --workspace

# D85: measure an experiment in one command (spends tokens; type it yourself): make experiment E=E-001 [REPEAT=3] [JOBS=4]
REPEAT ?= 3
JOBS ?= 4
experiment:
	@test -n "$(E)" || { echo "error: name the experiment: make experiment E=E-001" >&2; exit 2; }
	sh scripts/experiment_run.sh "$(E)" "$(REPEAT)" "$(JOBS)"
