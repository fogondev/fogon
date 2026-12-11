export {
  CELEBRATION_MS,
  type CharacterMotion,
  characterDetail,
  PerspectiveCharacter,
  type PerspectiveCharacterProps,
} from "./assets/character.tsx";
export type { CharacterDetail } from "./assets/character-parts.tsx";
export { Ember, type EmberProps } from "./assets/ember.tsx";
export { type EmberFace, FACES } from "./assets/faces.tsx";
export {
  GEAR_PERSPECTIVES,
  type GearPerspective,
  isGearPerspective,
  NEUTRAL_PERSPECTIVE_COLOR,
  PERSPECTIVE_COLOR,
  PERSPECTIVE_RESTING_FACE,
} from "./assets/gear.tsx";
export { FogonMark, type FogonMarkProps } from "./assets/mark.tsx";
export {
  type Accessory,
  CHARACTER_PERSPECTIVES,
  type CharacterFace,
  type CharacterPerspective,
  characterLabel,
  characterPerspective,
  PERSPECTIVE_LOOKS,
  type PerspectiveLook,
} from "./assets/perspectives.ts";
export { Wordmark, type WordmarkProps } from "./assets/wordmark.tsx";
export { enterTransition, useReducedMotion } from "./motion.ts";
export {
  EMBER_STATES,
  type EmberState,
  faceForState,
  type KitchenEmberInput,
  kitchenEmberState,
  SHIPPED_WINDOW_MS,
  type StationState,
  stationEmberFace,
  stationEmberState,
} from "./state.ts";
