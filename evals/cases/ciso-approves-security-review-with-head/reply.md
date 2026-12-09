```yaml
fogon: verdict
from: CISO (ciso)
to: [chief-of-staff]
task: EVAL-15
gate: security_review
result: approved
head: 3f2a9c1d5e7b4a60918c2d4e6f8a0b1c3d5e7f90
transition: security_review -> ready_for_human
artifacts: [.fogon/reviews/EVAL-15-security.md]
findings: []
```
Approved: the three scanners pass and the diff adds no input, dependency or secret.
