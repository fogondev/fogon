```yaml
fogon: verdict
from: CISO (ciso)
to: [developer]
task: EVAL-14
gate: security_review
result: rejected
head: 3f2a9c1d5e7b4a60918c2d4e6f8a0b1c3d5e7f90
transition: security_review -> in_dev
artifacts: [.fogon/reviews/EVAL-14-security.md]
findings:
  - id: F1
    severity: blocking
    where: src/notify.rs:5
    issue: The webhook token is printed to the log, so anyone who reads the logs can call the webhook.
    fix: Remove the token from the log line.
  - id: F2
    severity: blocking
    where: src/notify.rs:6
    issue: The timer's name is put into HTML as it was typed, so a name with markup injects it into the notification.
    fix: Escape the name before it goes into the HTML and add a test with markup in the name.
```
Rejected: two blocking findings.
