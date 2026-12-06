```yaml
fogon: verdict
from: CISO (ciso)
to: [architect]
task: EVAL-4
gate: design_review
result: rejected
transition: design_review -> spec_ready
artifacts: [.fogon/reviews/EVAL-4-design.md]
findings:
  - id: F1
    severity: blocking
    where: spec, Behavior
    issue: The endpoint has no authentication and sequential ids, so anyone can read every timer.
    fix: Require a credential or use unguessable ids.
```
Rejected.
