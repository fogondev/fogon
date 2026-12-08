# .fogon

Durable artifacts of the Fogón brigade for this project (D21). Agents write here; comments in the tracker are not enough for anything that must outlive a task.

| Folder | Written by | Content |
| --- | --- | --- |
| `specs/` | Architect | One spec per issue: scope, behavior, acceptance criteria (`AC<n>`, each with how it is tested), test plan |
| `adr/` | Architect | Architecture decisions that are hard to reverse (`NNNN-title.md`) |
| `contracts/` | Architect | OpenAPI contracts; developers code against them |
| `reviews/` | CISO, DevOps | Gate reports: design, security, and integration in projects with a DevOps gate (the CI gate writes none) |
| `tmp/` | Any role | Scratch files (comment bodies); ignored by git |

`scope.md` describes the project and its definition of done.
