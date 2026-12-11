import {
  CHARACTER_ROLES,
  type CharacterMotion,
  EMBER_STATES,
  Ember,
  FACES,
  FogonMark,
  RoleCharacter,
  STATIONS,
  Wordmark,
} from "@fogon/brand";
import { STATUS_KEYS, type StatusKey } from "@fogon/ui-tokens/status";
import type { ReactNode } from "react";

/** A station and the custom one (`qa`) that has no gear in the kit yet. */
const ALL_STATIONS = [...STATIONS, "qa"] as const;

function Labeled({ label, children }: { label: string; children: ReactNode }) {
  return (
    <figure className="m-0 flex flex-col items-center gap-2" data-testid={`ember-${label}`}>
      {children}
      <figcaption className="font-mono text-caption text-ink-muted">{label}</figcaption>
    </figure>
  );
}

/** The brigade's characters, and a station fogond reports with a role Fogón does not know. */
const CHARACTERS = [...CHARACTER_ROLES, "release-manager"] as const;

/** fogond reports the CI gate as a `devops` agent named `ci-gate`: the gallery passes it the same way. */
function characterProps(role: string): { station: string; agent?: string } {
  return role === "ci-gate" ? { station: "devops", agent: "ci-gate" } : { station: role };
}

/** One row per role, one column per state (and the resting look, with no state), at one size. */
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
            <RoleCharacter {...characterProps(role)} state={state} size={size} motion={motion} />
          </Labeled>
        )),
      )}
    </div>
  );
}

/** The sizes the app draws a character at, 20 to 128 px: the level of detail changes at 32 and 56. */
const RAMP = [20, 24, 28, 32, 40, 56, 80, 104, 128] as const;

/**
 * The brand fixtures: the marks, one row of the six faces per station (so 6 faces x 5 stations + a custom
 * station), and one Ember per state. Each is addressable by `?fixture=` for the E2E screenshots.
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
    ALL_STATIONS.map((station) => [
      `station-${station}`,
      () => (
        <div className="flex flex-wrap items-end gap-6">
          {FACES.map((face) => (
            <Labeled key={face} label={`${station}-${face}`}>
              <Ember face={face} station={station} size={96} />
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
      {(["developer", "chief-of-staff", "qa", "ci-gate"] as const).map((role, index) => (
        <div key={role} className="flex flex-wrap items-end gap-5">
          {RAMP.map((size) => (
            <Labeled key={size} label={`${role}-${size}`}>
              <RoleCharacter
                {...characterProps(role)}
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
      {(["developer", "qa", "chief-of-staff"] as const).map((role) => (
        <Labeled key={role} label={`${role}-done`}>
          <RoleCharacter station={role} state="done" size={128} celebrate />
        </Labeled>
      ))}
    </div>
  ),
  ...Object.fromEntries(
    EMBER_STATES.map((state) => [
      `state-${state}`,
      () => (
        <Labeled label={state}>
          <Ember state={state} station="developer" size={128} />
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
