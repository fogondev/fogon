# FOGO-35 security review (CISO)

PR #16 (`fogon/FOGO-35` → `develop`), production code reviewed at bcd790d (later commits are docs only).
Threat model: `.fogon/reviews/FOGO-35-design.md`.
Result: **rejected**, 2 blocking findings, 2 non-blocking. Rejection 1 of 3.

## Scanners

`semgrep`, `gitleaks` and `trivy` are not installed on the agent host (`command not found` for all three), so I
could not run them locally. The PR's CI runs the same tools on the branch (`semgrep --config p/default`,
`gitleaks`, `trivy fs`), and all three passed (run 47610492137). No high or critical result. DevOps should install
the scanners on the host so that the CISO can run them, as the role requires.

## What is right

- The implementation follows the approved spec. The identity table (device and inode) works for existing paths, and
  folding plus the `/System/Volumes/Data` strip work for paths that do not exist.
- Candidates cover pieces, suffixes and option clusters. Unknown values are refused outside the exempt commands.
- The link-following options and N6 (`sort`/`wc --files0-from`, `file -f`) are refused. N7: `**` checks every
  symlink it lists. N8: `ENOTDIR` counts as "does not exist".
- `realpath` past 40 links is refused, and all three caps are in place.
- Every existing pattern still runs first. `check_read` and `check_glob` only add checks.
- No new dependency (`tempfile` is a dev-dependency), and no secrets in the diff.

## Blocking findings

### F1: a directory change to a glob is not followed

- **Where**: `crates/fogon-claude-code/src/guard/protected.rs:433-435` (`change_dir` returns `Ok` for a glob
  operand and adds no base) and `:398` (glob candidates are left out of the directories `D`).
- **Impact**: a relative path is resolved against the wrong directory, without any symlink. The run directory is
  four levels below the home:
  - `cd f[o]gon && cat ../../../../../.ssh/id_ed25519`: zsh changes into `fogon`, so five `..` reach the home.
    The guard resolves the path only from the run directory, which gives `/Users/.ssh/id_ed25519`. The lexical rule
    reads that as "a home called `.ssh`", and the path does not exist, so it is allowed.
  - `git -C f[o]gon diff --no-index ../../../../../.ssh/id_ed25519 x` gets through the same way.

  I checked on the host that zsh accepts a glob as the `cd` target and that the climb counts from the new directory:
  `cd f[o]gon && ls ../../../../..` listed the home directory. I did not read any credential.
- **Fix**: fail closed. Either refuse `cd`/`pushd` with a glob operand, or expand it (bounded by the entry cap)
  and add every match as a base. Expand the glob candidates the same way and add their matches to `D` (or refuse
  the command when it has a glob word and a relative candidate with `..`). Add tests for both commands above.

### F2: glob expansion never checks the concrete path it reaches

- **Where**: `protected.rs:254-293` (`expand`).
- **Impact**: only symlink entries that a glob component **matches** are checked. Two holes, both with a lasting
  workspace symlink, which the design review found an agent can create (`git apply` of a mode `120000` patch):
  - **A literal component after a glob.** With `a/link` → `~/.ssh`, `cat */link/id*` gets through: `*` matches the
    plain directory `a`, `link` is joined without a check, and the listing inside it finds only regular files.
  - **`..` after a matched symlink.** With `link` → any directory directly under the home (for example
    `~/Downloads`), `cat l?nk/../.ssh/id_ed25519` gets through. `refuse(link)` sees `~/Downloads`, which is
    allowed, and nothing checks the rest. The kernel resolves `link/..` physically, to the home. The non-glob form
    `cat link/../.ssh/id_ed25519` is refused (its `realpath` form), so only the glob form gets through.
- **Fix**: in `expand`, call `refuse` (which resolves with `realpath`) on every path built: each literal join, each
  matched entry before descending, and the final path when no components remain. The per-call cache keeps this cheap.
  Add tests: `*/link/id*` with `a/link` → protected, and `l?nk/../.ssh/id` with `link` → a sibling of the home's
  protected locations.

## Non-blocking findings

- **N10 (`$"..."` on bash hosts)**: the scan accepts `$"..."`. zsh, the shell on this host, reads `$".ssh"` as
  `$.ssh`, exactly as the guard does (I checked it). bash reads it as `.ssh`, so on a Linux host running bash,
  `cat ~/$".ssh"/id_ed25519` would get through. Refuse `$"` in the scan, as `$'` already is.
- **N11 (symlink defaults not verified)**: I could not confirm on the host that the `Grep`/`Glob` tools and
  `semgrep`/`trivy fs` do not follow symlinks. There is no symlink in the workspaces to test with, and the scanners
  are not installed. The guard still relies on that (residual gap 4). Verify it once the scanners are installed.
