# Quality gates. CI runs the same targets, so `make check` locally is what CI checks.
.PHONY: check fmt lint test coverage deny machete typos arch docs scripts mutants

COVERAGE_MIN ?= 80

check: fmt lint test coverage deny machete typos arch docs scripts

fmt:
	cargo fmt --all --check

lint:
	cargo clippy --workspace --all-targets --all-features --locked -- -D warnings

test:
	cargo nextest run --workspace --all-features --locked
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

# Python tooling: the role guard (Phase 1) and the architecture check.
scripts:
	python3 -m unittest discover -s tools/roles
	python3 -m unittest discover -s scripts

mutants:
	cargo mutants --workspace
