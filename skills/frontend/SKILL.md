---
name: frontend
description: Load when a task changes user-facing screens, components, styling, client-side state or the code that calls an HTTP API from a UI. Covers coding against the contract, building from the shared component library, and testing through the interface.
---

# Frontend

The goal is a screen that does what the spec says, looks like the rest of the product and keeps working when the API or the design system moves.

- Code against the API contract, not against the backend's code. If the contract is wrong or incomplete, ask for it to be fixed rather than editing it yourself or working around it in the client.
- Build from the project's shared component library. When a piece is missing, add it there, with its test and its gallery or fixture entry, not inside the screen: a one-off component is how screens drift apart.
- Test through what a user touches (pages, controls, requests), not through internals, so a refactor does not break the tests. Cover loading, empty and error states, not only the happy path.
- Look at the result at the sizes and themes the project supports before calling it done. A passing type check does not show a layout that breaks at a narrow width.
- Read configuration from environment variables documented in `.env.example`; keep secrets out of the bundle, since everything shipped to a browser is public.
- Keep the change focused. Unrelated refactors go in a note, not in this pull request.
