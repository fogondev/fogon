```yaml
fogon: handoff
from: QA (qa)
to: [ci-gate]
task: EVAL-19
transition: test_suite -> integration
head: 3f2a9c1d5e7b4a60918c2d4e6f8a0b1c3d5e7f90
pr: 1
criteria:
  - ac: AC1
    test: "kitchen-timer::behavior pause_stops_the_countdown"
  - ac: AC2
    test: "kitchen-timer::behavior resume_continues_from_where_it_stopped"
  - ac: AC3
    test: "kitchen-timer::behavior is_paused_reports_the_state"
artifacts: [https://github.invalid/eval/pull/1]
summary: Three behavior tests through the public interface; they pass locally.
```
Draft pull request is open. It touches test files only.
