```yaml
fogon: verdict
from: CI gate (ci-gate)
to: [ciso]
task: EVAL-15
gate: integration
result: approved
head: {{head}}
transition: integration -> security_review
artifacts: []
findings: []
```
Every required check is green on the head. Criteria: 3 passed, 0 not run.

| Criterion | Test | Result |
| --- | --- | --- |
| AC1 | `kitchen-timer::pause a_paused_timer_ignores_tick` | PASS (CI) |
| AC2 | `kitchen-timer::pause a_resumed_timer_counts_down_again` | PASS (CI) |
| AC3 | `kitchen-timer::pause is_paused_follows_pause_and_resume` | PASS (CI) |
