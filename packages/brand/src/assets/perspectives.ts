import { ROLE_KEYS, ROLE_NAMES, type RoleKey, stationRole } from "@fogon/ui-tokens/roles";
import { STATUSES, type StatusKey } from "@fogon/ui-tokens/status";

/** The roles with a character: `@fogon/ui-tokens/roles`, the one role vocabulary. */
export const CHARACTER_ROLES = ROLE_KEYS;
export type CharacterRole = RoleKey;

/** What a station holds or wears; it says the role when the face is too small to. */
export type Accessory =
  | "headset"
  | "laptop"
  | "magnifier"
  | "thermometer"
  | "glasses-pencil"
  | "wrench"
  | "shield";

/** The faces the characters wear (EmberV2's six, plus the × eyes of a failed run). */
export type CharacterFace =
  | "neutral"
  | "focused"
  | "curious"
  | "proud"
  | "sleepy"
  | "worried"
  | "dazed";

/** One role's look. */
export interface RoleLook {
  /** The role colour in the dark theme (`design/tokens.json`), the fallback when no token is loaded. */
  color: string;
  /** The role colour in the light theme (`packages/ui-tokens/src/light.json`). */
  light: string;
  /** The CSS variable that carries the colour in the current theme. */
  token: string;
  accessory: Accessory | null;
  /** The face it wears when no state is known (`design/brigade.md`). */
  resting: CharacterFace;
}

/** Every role's look (`design/brigade.md`, `design/critique/reference-study.md` §2.3). */
export const ROLE_LOOKS: Readonly<Record<CharacterRole, RoleLook>> = {
  "chief-of-staff": {
    color: "#5CE1E6",
    light: "#0B6E78",
    token: "--fogon-color-role-chief-of-staff",
    accessory: "headset",
    resting: "neutral",
  },
  developer: {
    color: "#FF9A3D",
    light: "#A64B00",
    token: "--fogon-color-role-developer",
    accessory: "laptop",
    resting: "focused",
  },
  qa: {
    color: "#6EE7B7",
    light: "#0B6F4D",
    token: "--fogon-color-role-qa",
    accessory: "magnifier",
    resting: "curious",
  },
  "ci-gate": {
    color: "#A9B4CC",
    light: "#44526F",
    token: "--fogon-color-role-ci-gate",
    accessory: "thermometer",
    resting: "neutral",
  },
  architect: {
    color: "#7FA6FF",
    light: "#3050BD",
    token: "--fogon-color-role-architect",
    accessory: "glasses-pencil",
    resting: "curious",
  },
  devops: {
    color: "#A9B4CC",
    light: "#44526F",
    token: "--fogon-color-role-devops",
    accessory: "wrench",
    resting: "neutral",
  },
  ciso: {
    color: "#6EE7B7",
    light: "#0B6F4D",
    token: "--fogon-color-role-ciso",
    accessory: "shield",
    resting: "focused",
  },
  unknown: {
    color: "#BFB2A8",
    light: "#54483F",
    token: "--fogon-color-ink-muted",
    accessory: null,
    resting: "neutral",
  },
};

/** The character of a station: by agent name first (the CI gate), then by role; anything else is `unknown`. */
export function characterRole(role: string | undefined, agent?: string): CharacterRole {
  return stationRole(role, agent);
}

/** "Developer, cooking", "Chief of Staff, waiting on you"; the role alone when no state is known. */
export function characterLabel(role: CharacterRole, state: StatusKey | undefined): string {
  const name = ROLE_NAMES[role];
  return state === undefined ? name : `${name}, ${STATUSES[state].label.toLowerCase()}`;
}
