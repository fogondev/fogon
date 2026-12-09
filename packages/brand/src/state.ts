import type { EmberFace } from "./assets/faces.tsx";
import { isBrigadeStation, STATION_RESTING_FACE } from "./assets/gear.tsx";

/** The six states of Ember's state machine (`design/brigade.md`). */
export const EMBER_STATES = [
  "idle",
  "working",
  "waiting",
  "shipped",
  "blocked",
  "listening",
] as const;
export type EmberState = (typeof EMBER_STATES)[number];

/** How long Ember shows `shipped` after a `pr.shipped` event. */
export const SHIPPED_WINDOW_MS = 3000;

/** The part of `kitchen/state` that drives the kitchen's Ember. */
export interface KitchenEmberInput {
  task_blocked: boolean;
  waiting_at_pass: boolean;
  agents_active: number;
}

/**
 * The kitchen's Ember (sidebar footer, tray, welcome). `shipped` for 3 s after `shippedAt` (a ms timestamp, or
 * null) wins over everything; then a focused chat composer means `listening`; otherwise the first match of:
 * `blocked`, `waiting`, `working` (any agent active), `idle`.
 */
export function kitchenEmberState(
  state: KitchenEmberInput,
  shippedAt: number | null,
  now: number,
  composerFocused: boolean,
): EmberState {
  if (shippedAt !== null && now >= shippedAt && now - shippedAt < SHIPPED_WINDOW_MS) {
    return "shipped";
  }
  if (composerFocused) {
    return "listening";
  }
  if (state.task_blocked) {
    return "blocked";
  }
  if (state.waiting_at_pass) {
    return "waiting";
  }
  return state.agents_active > 0 ? "working" : "idle";
}

/** A station's state as `fogond` reports it. */
export type StationState = "cooking" | "listening" | "waiting_on_you" | "handed_off" | "idle";

/** A station's Ember (burners, the line, the brigade): `handed_off` rests, like `idle`. */
export function stationEmberState(state: StationState): EmberState {
  switch (state) {
    case "cooking":
      return "working";
    case "listening":
      return "listening";
    case "waiting_on_you":
      return "waiting";
    default:
      return "idle";
  }
}

/** The face that goes with a state (the six states map 1:1 to the six faces). */
export function faceForState(state: EmberState): EmberFace {
  return {
    idle: "sleepy",
    working: "focused",
    waiting: "curious",
    shipped: "happy",
    blocked: "worried",
    listening: "neutral",
  }[state] as EmberFace;
}

/**
 * The face of a station's Ember: a station that handed off wears its resting face (`design/brigade.md`), the
 * others the face of their state. A custom station such as `qa` rests with the neutral face.
 */
export function stationEmberFace(state: StationState, station: string): EmberFace {
  if (state === "handed_off") {
    return isBrigadeStation(station) ? STATION_RESTING_FACE[station] : "neutral";
  }
  return faceForState(stationEmberState(state));
}
