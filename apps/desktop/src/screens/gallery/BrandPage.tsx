import {
  CHARACTER_PERSPECTIVES,
  type CharacterMotion,
  EMBER_STATES,
  Ember,
  FACES,
  FogonMark,
  GEAR_PERSPECTIVES,
  PerspectiveCharacter,
  Wordmark,
} from "@fogon/brand";
import { STATUS_KEYS, type StatusKey } from "@fogon/ui-tokens/status";
import type { ReactNode } from "react";

/** The perspectives with gear and the one (`qa`) that has none in the kit yet. */
const ALL_PERSPECTIVES = [...GEAR_PERSPECTIVES, "qa"] as const;

function Labeled({ label, children }: { label: string; children: ReactNode }) {
  return (
    <figure className="m-0 flex flex-col items-center gap-2" data-testid={`ember-${label}`}>
      {children}
      <figcaption className="font-mono text-caption text-ink-muted">{label}</figcaption>
    </figure>
  );
}

/** The characters of every perspective, and one the kit does not know. */
const CHARACTERS = [...CHARACTER_PERSPECTIVES, "release-manager"] as const;

/** One row per perspective, one column per state (and the resting look, with no state), at one size. */
function CharacterGrid({ size, motion }: { size: number; motion?: CharacterMotion }) {
  const states: (StatusKey | undefined)[] = [...STATUS_KEYS, undefined];
  return (
    <div
      className="grid w-fit items-end gap-x-6 gap-y-4"
      style={{ gridTemplateColumns: `repeat(${states.length}, minmax(0, auto))` }}
    >
      {CHARACTERS.flatMap((role) =>
        states.map((state) => (
          <Labeled key={`${role}-${state ?? "resting"}`} label={`${role}-${state ?? "resting"}`}>
            <PerspectiveCharacter perspective={role} state={state} size={size} motion={motion} />
          </Labeled>
        )),
      )}
    </div>
  );
}

/** The sizes the app draws a character at, 20 to 128 px: the level of detail changes at 32 and 56. */
const RAMP = [20, 24, 28, 32, 40, 56, 80, 104, 128] as const;

/**
 * The brand fixtures: the marks, one row of the six faces per perspective (so 6 faces x 6 perspectives with gear + one without), and one Ember per state. Each is addressable by `?fixture=` for the E2E screenshots.
 */
const FIXTURES: Record<string, () => ReactNode> = {
  marks: () => (
    <div className="flex flex-wrap items-end gap-8">
      <Labeled label="mark">
        <FogonMark size={96} />
      </Labeled>
      <Labeled label="mark-animated">
        <FogonMark size={96} animated />
      </Labeled>
      <Labeled label="wordmark">
        <div className="text-ink-foreground">
          <Wordmark size={232} />
        </div>
      </Labeled>
    </div>
  ),
  ...Object.fromEntries(
    ALL_PERSPECTIVES.map((perspective) => [
      `perspective-${perspective}`,
      () => (
        <div className="flex flex-wrap items-end gap-6">
          {FACES.map((face) => (
            <Labeled key={face} label={`${perspective}-${face}`}>
              <Ember face={face} perspective={perspective} size={96} />
            </Labeled>
          ))}
        </div>
      ),
    ]),
  ),
  "characters-32": () => <CharacterGrid size={32} />,
  "characters-104": () => <CharacterGrid size={104} />,
  "characters-reduced": () => <CharacterGrid size={56} motion="still" />,
  "character-sizes": () => (
    <div className="flex flex-col gap-4">
      {(["frontend", "agent", "qa", "security"] as const).map((role, index) => (
        <div key={role} className="flex flex-wrap items-end gap-5">
          {RAMP.map((size) => (
            <Labeled key={size} label={`${role}-${size}`}>
              <PerspectiveCharacter
                perspective={role}
                state={(["cooking", "waiting", "blocked", "done"] as const)[index]}
                size={size}
              />
            </Labeled>
          ))}
        </div>
      ))}
    </div>
  ),
  "character-celebrate": () => (
    <div className="flex flex-wrap items-end gap-6">
      {(["frontend", "qa", "agent"] as const).map((role) => (
        <Labeled key={role} label={`${role}-done`}>
          <PerspectiveCharacter perspective={role} state="done" size={128} celebrate />
        </Labeled>
      ))}
    </div>
  ),
  ...Object.fromEntries(
    EMBER_STATES.map((state) => [
      `state-${state}`,
      () => (
        <Labeled label={state}>
          <Ember state={state} perspective="frontend" size={128} />
        </Labeled>
      ),
    ]),
  ),
};

/** The names of the brand fixtures. */
export const BRAND_FIXTURE_NAMES: readonly string[] = Object.keys(FIXTURES);

/** The marks and Ember: every fixture, or the one named by `?fixture=`. */
export function BrandPage({ fixture }: { fixture: string | null }) {
  const names = fixture !== null && fixture in FIXTURES ? [fixture] : BRAND_FIXTURE_NAMES;
  return (
    <div className="mt-6 flex flex-col gap-8">
      {names.map((name) => (
        <section key={name} aria-label={name} data-fixture-name={name}>
          <p className="mb-3 font-mono text-caption text-ink-muted">{name}</p>
          {FIXTURES[name]?.()}
        </section>
      ))}
    </div>
  );
}
