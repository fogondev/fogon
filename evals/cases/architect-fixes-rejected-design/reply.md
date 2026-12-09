```yaml
fogon: handoff
from: Architect (architect)
to: [ciso]
task: EVAL-12
transition: spec_ready -> design_review
artifacts: [.fogon/specs/EVAL-12.md]
summary: Spec updated for finding F1 of the design review.
```
F1: the name is now cleaned before it is logged (control characters removed, 40 characters at most), with the new criteria ACD1 and ACD2. Nothing else changed.
