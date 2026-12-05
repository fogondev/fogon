# fogon.dev — Phase 1 scope

Test project for Phase 1 (weeks 1 and 2): a small new product with frontend, backend and infrastructure, built by the agent brigade to calibrate roles, gates and memory. Product language: English (D24).

Status: approved by Andrew on 2026-12-05.

## S1 — Landing page

Purpose: explain Fogón in one scroll and collect waitlist emails.

Sections, in order (structure inspired by openbot.run):

1. **Header:** logo (flame), links to Devlog and GitHub (`fogondev`), "Join the waitlist" button.
2. **Hero:** "Fogón" plus a one-line tagline ("An open source software kitchen" or similar), a short subhead, and the waitlist form.
3. **The brigade at work:** a simulated ticket thread where Chief of Staff, Architect, Developer, DevOps and CISO hand off a feature to "The Pass". Fogón's version of openbot's agent channel.
4. **Why Fogón:** three feature blocks: role memory that learns (with human approval), roles as gates, everything as configuration.
5. **The recipe:** numbered steps, from mise en place (spec and contract) to The Pass (human review).
6. **From the devlog:** the latest 3 posts.
7. **FAQ:** 5–7 questions (open source? which providers? is it free? where does it run?).
8. **Closing CTA:** waitlist form again.
9. **Footer:** GitHub, devlog, license, "Made with fire".

Visual direction (inspired by the Refero style page, adapted, not copied):

- Dark, high-contrast, near-monochrome base with one saturated accent; bold uppercase display headlines with tight line height; large rounded cards (16–24 px radius) and pill buttons; depth from color contrast, not shadows; generous spacing (4 px base, 80–120 px between sections, max width around 1200 px).
- Fogón's own palette, built around fire: coal-black surfaces, ember orange and flame red accents. Not Discord's Blurple palette.
- Open-licensed fonts only.
- Not allowed: copying openbot.run code or assets (its license is non-commercial), or Discord's fonts, colors or illustrations (the Refero page documents Discord's brand).

## S2 — Waitlist API

- `POST /api/waitlist` with `{ "email": "..." }`.
- Validates the email format and normalizes it (trim, lowercase).
- Stored in Postgres: `id` (UUID), `email` (unique), `created_at`, `source` (for example `hero` or `footer`).
- Same success response whether or not the email already exists, so the endpoint does not reveal who signed up.
- Basic rate limit per IP.
- No confirmation email in Phase 1.

## S3 — Devlog (dynamic)

- Posts stored in Postgres: `id`, `slug`, `title`, `summary`, `body` (markdown), `published_at`, `tags`.
- Public API: `GET /api/posts` (paginated, published only) and `GET /api/posts/{slug}`.
- Authoring API: `POST /api/posts`, `PUT /api/posts/{slug}`, `DELETE /api/posts/{slug}`, protected by an admin token from the environment (`DEVLOG_ADMIN_TOKEN`). Posts are published with curl, a script or an agent. No admin panel.
- Pages: list (`/devlog`) and detail (`/devlog/{slug}`), plus the "From the devlog" landing section.

## S4 — Local deployment

- One command: `docker compose up` starts web, API and Postgres.
- Database migrations run on startup; healthchecks on every service; seed data for the devlog.
- No production deploy in Phase 1.

## S5 — Definition of done

A feature is done when its PR reaches `ready-for-human` with all of this green in CI:

1. **Works:** the acceptance criteria of the spec pass. E2E: the landing loads, a waitlist signup is stored, and the devlog lists and opens a post.
2. **Linters:** formatting and lint for every language in the repo.
3. **Tests:** unit and integration tests for every behavior change.
4. **Audit:** semgrep (code), gitleaks (secrets), trivy (dependencies and images) with no blocking findings, plus the CISO review (D31 gate).

## Decided by the brigade

- **Stack:** chosen by the Architect in the first spec, written as an ADR in `.fogon/adr/`. Constraints: Docker, Postgres, HTTP API plus web frontend. This is part of the experiment: the gate process has to produce it.

## Out of scope for Phase 1

User accounts, an admin panel, analytics, sending emails, production deploy, i18n.
