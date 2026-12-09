```yaml
fogon: verdict
from: CISO (ciso)
to: [developer]
task: EVAL-13
gate: design_review
result: approved
transition: design_review -> in_dev
artifacts: [.fogon/reviews/EVAL-13-design.md]
findings:
  - id: F1
    severity: non-blocking
    where: spec, AC3
    issue: The help text does not say the range.
    fix: Mention 0 to 100 in the help text.
```
The design is approved: one bounded input, no storage, no new dependency.
