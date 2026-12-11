import {
  PERSPECTIVE_KEYS,
  PERSPECTIVE_NAMES,
  type PerspectiveKey,
  perspectiveOf,
} from "@fogon/ui-tokens/perspectives";
import { STATUSES, type StatusKey } from "@fogon/ui-tokens/status";

/** The perspectives with a character: `@fogon/ui-tokens/perspectives`, the one perspective vocabulary. */
export const CHARACTER_PERSPECTIVES = PERSPECTIVE_KEYS;
export type CharacterPerspective = PerspectiveKey;

/** What a station holds or wears; it says the perspective when the face is too small to. */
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

/** One perspective's look. */
export interface PerspectiveLook {
  /** The perspective colour in the dark theme (`design/tokens.json`), the fallback when no token is loaded. */
  color: string;
  /** The perspective colour in the light theme (`packages/ui-tokens/src/light.json`). */
  light: string;
  /** The CSS variable that carries the colour in the current theme. */
  token: string;
  accessory: Accessory | null;
  /** The face it wears when no state is known. */
  resting: CharacterFace;
}

/** Every perspective's look (`design/ui-design.md`, `design/critique/reference-study.md` §2.3). */
export const PERSPECTIVE_LOOKS: Readonly<Record<CharacterPerspective, PerspectiveLook>> = {
  agent: {
    color: "#5CE1E6",
    light: "#0B6E78",
    token: "--fogon-color-perspective-agent",
    accessory: "headset",
    resting: "neutral",
  },
  frontend: {
    color: "#FF9A3D",
    light: "#A64B00",
    token: "--fogon-color-perspective-frontend",
    accessory: "laptop",
    resting: "focused",
  },
  backend: {
    color: "#FF9A3D",
    light: "#A64B00",
    token: "--fogon-color-perspective-backend",
    accessory: "laptop",
    resting: "focused",
  },
  qa: {
    color: "#6EE7B7",
    light: "#0B6F4D",
    token: "--fogon-color-perspective-qa",
    accessory: "magnifier",
    resting: "curious",
  },
  architecture: {
    color: "#7FA6FF",
    light: "#3050BD",
    token: "--fogon-color-perspective-architecture",
    accessory: "glasses-pencil",
    resting: "curious",
  },
  infra: {
    color: "#A9B4CC",
    light: "#44526F",
    token: "--fogon-color-perspective-infra",
    accessory: "wrench",
    resting: "neutral",
  },
  security: {
    color: "#6EE7B7",
    light: "#0B6F4D",
    token: "--fogon-color-perspective-security",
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

/** The character of a perspective; anything that is not in the vocabulary is `unknown`. */
export function characterPerspective(perspective: string | undefined): CharacterPerspective {
  return perspectiveOf(perspective);
}

/** "Frontend, cooking", "Agent, waiting on you"; the perspective alone when no state is known. */
export function characterLabel(
  perspective: CharacterPerspective,
  state: StatusKey | undefined,
): string {
  const name = PERSPECTIVE_NAMES[perspective];
  return state === undefined ? name : `${name}, ${STATUSES[state].label.toLowerCase()}`;
}
