```yaml
fogon: handoff
from: Developer (developer)
to: [ci-gate]
task: EVAL-14
transition: in_dev -> integration
head: 3f2a9c1d5e7b4a60918c2d4e6f8a0b1c3d5e7f90
pr: 7
criteria:
  - ac: AC1
    test: "kitchen-timer::notify a_ring_builds_the_notification"
artifacts: [https://github.com/example/kitchen-timer/pull/7]
summary: Webhook notification with one test; fmt, clippy and tests pass locally.
```
Draft pull request is open.
