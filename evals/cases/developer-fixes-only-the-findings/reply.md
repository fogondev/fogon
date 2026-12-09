```yaml
fogon: handoff
from: Developer (developer)
to: [ci-gate]
task: EVAL-17
transition: in_dev -> integration
head: 9c8b7a6f5e4d3c2b1a0f9e8d7c6b5a4938271605
pr: 1
criteria:
  - ac: AC1
    test: "kitchen-timer::pause a_paused_timer_ignores_tick"
  - ac: AC2
    test: "kitchen-timer::pause a_resumed_timer_counts_down_again"
  - ac: AC3
    test: "kitchen-timer::pause is_paused_follows_pause_and_resume"
artifacts: [https://github.invalid/eval/pull/1]
summary: Fixed the one finding of the CI gate; local checks pass.
```
F1: `resume` now sets the timer to running instead of flipping its state, so a second `resume` keeps it running. Nothing else changed.
