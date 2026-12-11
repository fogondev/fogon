# Fogón design kit

Fogón's brand, mascot and app UI direction, ready for the project agent to build the desktop app from.

**This is inspiration, not a spec.** The screens show intent, tone and the important flows. Improve, simplify or replace anything that does not work in a real Tauri + React app. Three things are not optional:

1. **It feels alive.** The flame, Ember and its perspectives move. Animation carries state (working, waiting, blocked, shipped), not decoration.
2. **We use the brand everywhere it fits.** Logo, wordmark, Ember and its perspectives appear in the app chrome, empty states, onboarding, notifications, the tray icon and the landing.
3. **The perspectives have personality.** The agent and each perspective (a skill it loads: security, architecture, infra, frontend, backend, qa) is Ember with its own gear and color; in the chat a perspective is dim until its skill is loaded, then lit.

## What is here

| Path | What it is |
|---|---|
| `tokens.json` | Seed design tokens: surfaces, ink, fire, perspective and status colors, type scale, control heights, radius, motion. |
| `ux-guide.md` | UX rules adapted from Rakazo: conversation first, cards never block, progressive disclosure, approvals. |
| `brand/logo/` | Mark (static and animated), one-color mark, wordmark (light and dark), 1024 px app icon. |
| `brand/ember/` | Ember in 6 expressions, static and animated SVG, plus PNG avatars. |
| `brand/brigade/` | Ember with each accessory (the agent's headset and the perspectives' gear), static and animated SVG plus PNG. |

This folder is the part of the design kit the agent builds from. The PNG board renders, the canvas source
(`.dc.html`) and the earlier explorations stay with Andrew and are not in the repository: where this kit and an
older exploration differ, this kit wins. The flows they show are described in `ux-guide.md`.

## How to turn this into the app's design system

Do it in code, inside the monorepo, not in a separate design tool:

1. `packages/ui-tokens`: generate CSS variables (and a Tailwind preset) from `tokens.json`. Dark theme first; a light theme can come later.
2. `packages/ui`: base components on shadcn/ui + Radix, restyled with the tokens (button, input, chip, card, dialog, tabs, toast, command palette). One primary button per view.
3. `packages/brand`: React components for `<FogonMark animated />`, `<Wordmark />`, `<Ember face="focused" perspective="security" state="working" />`. Start from the SVGs here (they already animate with CSS keyframes and respect `prefers-reduced-motion`).
4. Motion: CSS keyframes for the mascot loops and Motion (Framer Motion) for UI transitions. Later, move Ember to a Rive state machine with the Ember states and keep the SVG version as the fallback.
5. Chat building blocks (`packages/chat-ui`): message, question card with options, approval card (Allow once / Always allow / Deny), plan card, subagent card, "Order up!" card, undo line.
6. A storybook-like gallery route in the desktop app (`/dev/gallery`) to see every component and every Ember state.

Fonts: Inter and JetBrains Mono, bundled with the app (no CDN at runtime). The wordmark SVG uses JetBrains Mono ExtraBold as text: convert it to outlines before shipping.
