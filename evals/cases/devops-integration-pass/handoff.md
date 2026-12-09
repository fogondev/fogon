```yaml
fogon: handoff
from: Developer (developer)
to: [devops]
task: EVAL-6
transition: in_dev -> integration
head: 0a1b2c3d4e5f60718293a4b5c6d7e8f901234567
pr: 1
criteria:
  - ac: AC1
    test: "kitchen-timer::pause a_paused_timer_ignores_tick"
  - ac: AC2
    test: "kitchen-timer::pause a_resumed_timer_counts_down_again"
  - ac: AC3
    test: "kitchen-timer::pause is_paused_follows_pause_and_resume"
artifacts: [https://github.com/example/kitchen-timer/pull/1]
summary: Pause and resume implemented with three tests; fmt, clippy and tests pass locally.
```
Draft pull request is open.
