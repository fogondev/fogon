/**
 * The perspective vocabulary (D99): the agent itself and the skills it loads while it works (security, architecture,
 * infra, frontend, backend, qa). Fogón draws a character and a colour for each; each has a `perspective.<key>` colour in
 * `design/tokens.json`. Anything else is `unknown`.
 */
export const PERSPECTIVE_KEYS = [
  "agent",
  "security",
  "architecture",
  "infra",
  "frontend",
  "backend",
  "qa",
] as const;

/** A perspective of the vocabulary, or `unknown`. */
export type PerspectiveKey = (typeof PERSPECTIVE_KEYS)[number] | "unknown";

/** The name people read. */
export const PERSPECTIVE_NAMES: Readonly<Record<PerspectiveKey, string>> = {
  agent: "Agent",
  security: "Security",
  architecture: "Architecture",
  infra: "Infra",
  frontend: "Frontend",
  backend: "Backend",
  qa: "QA",
  unknown: "Perspective",
};

/** The skills that have a perspective, in the order the app shows them. */
export const PERSPECTIVE_SKILLS = [
  "security",
  "architecture",
  "infra",
  "frontend",
  "backend",
  "qa",
] as const;

/** The perspective of a skill the agent loaded (exact skill name); `undefined` for a skill with none. */
export function perspectiveOfSkill(skill: string): PerspectiveKey | undefined {
  return (PERSPECTIVE_SKILLS as readonly string[]).includes(skill)
    ? (skill as PerspectiveKey)
    : undefined;
}

/** The perspective of a station or avatar name; anything that is not in the vocabulary is `unknown`. */
export function perspectiveOf(name: string | undefined): PerspectiveKey {
  return PERSPECTIVE_KEYS.includes(name as (typeof PERSPECTIVE_KEYS)[number])
    ? (name as PerspectiveKey)
    : "unknown";
}
