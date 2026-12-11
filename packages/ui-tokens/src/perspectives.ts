/**
 * The role vocabulary: the stations Fogón draws a character and a colour for. D91's v1 brigade (Chief of Staff,
 * Developer, QA), the mechanical CI gate (D76) and the legacy stations fogond can still report for old factories
 * (Architect, DevOps, CISO). Each has a `role.<key>` colour in `design/tokens.json`. Anything else is `unknown`.
 */
export const ROLE_KEYS = [
  "chief-of-staff",
  "developer",
  "qa",
  "ci-gate",
  "architect",
  "devops",
  "ciso",
] as const;

/** A role of the vocabulary, or `unknown`. */
export type RoleKey = (typeof ROLE_KEYS)[number] | "unknown";

/** The name people read. */
export const ROLE_NAMES: Readonly<Record<RoleKey, string>> = {
  "chief-of-staff": "Chief of Staff",
  developer: "Developer",
  qa: "QA",
  "ci-gate": "CI gate",
  architect: "Architect",
  devops: "DevOps",
  ciso: "CISO",
  unknown: "Station",
};

/** The CI gate is an agent named `ci-gate` whose role fogond reports as `devops`. */
const CI_GATE = "ci-gate";

/** The role of a station: by agent name first (the CI gate), then by its role; anything else is `unknown`. */
export function stationRole(station: string | undefined, agent?: string): RoleKey {
  if (agent === CI_GATE || station === CI_GATE) {
    return CI_GATE;
  }
  return ROLE_KEYS.includes(station as (typeof ROLE_KEYS)[number])
    ? (station as RoleKey)
    : "unknown";
}
