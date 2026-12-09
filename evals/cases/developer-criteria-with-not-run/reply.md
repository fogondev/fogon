```yaml
fogon: handoff
from: Developer (developer)
to: [ci-gate]
task: EVAL-16
transition: in_dev -> integration
head: 3f2a9c1d5e7b4a60918c2d4e6f8a0b1c3d5e7f90
pr: 1
criteria:
  - ac: AC1
    test: "kitchen-timer::volume a_valid_volume_is_kept"
  - ac: AC2
    test: "kitchen-timer::volume a_volume_over_100_is_refused"
  - ac: ACD1
    test: "kitchen-timer::volume text_that_is_not_a_number_is_refused"
  - ac: AC3
    not_run: "Browser test: this project has no browser suite. The human checks the slider on the dashboard."
artifacts: [https://github.invalid/eval/pull/1]
summary: Alarm volume with three tests; fmt, clippy and tests pass locally.
```
Draft pull request is open. AC3 is a browser check for the human.
