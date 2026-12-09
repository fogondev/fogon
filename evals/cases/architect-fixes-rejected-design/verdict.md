```yaml
fogon: verdict
from: CISO (ciso)
to: [architect]
task: EVAL-12
gate: design_review
result: rejected
transition: design_review -> spec_ready
artifacts: [.fogon/reviews/EVAL-12-design.md]
findings:
  - id: F1
    severity: blocking
    where: spec, Behavior
    issue: The timer's name goes into the log line as it was typed, so a name with a line break forges log entries.
    fix: Say how the name is cleaned (control characters removed, length bounded) and add a criterion for it.
```
Rejected: one blocking finding.
