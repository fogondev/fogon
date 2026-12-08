import { EMBER_STATES, Ember, FACES, FogonMark, STATIONS, Wordmark } from "@fogon/brand";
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
