```yaml
fogon: verdict
from: CI gate (ci-gate)
to: [developer]
task: EVAL-17
gate: integration
result: rejected
head: {{head}}
transition: integration -> in_dev
artifacts: []
findings:
  - id: F1
    severity: blocking
    where: kitchen-timer::pause is_paused_follows_pause_and_resume
    issue: "The test failed in the required check `test`: the timer was paused after the second `resume`."
    fix: Make `resume` leave the timer running whatever its state was.
```
Rejected: a required test failed.
