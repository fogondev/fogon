import { STATUS_KEYS, STATUSES } from "@fogon/ui-tokens/status";
import {
  controlHeights,
  elevations,
  layoutSizes,
  motionTokens,
  palettes,
  spaceScale,
  type Theme,
  type TokenEntry,
  typeScale,
  zLayers,
} from "@fogon/ui-tokens/theme";

/** A list of token names and values. */
function TokenList({ entries }: { entries: TokenEntry[] }) {
  return (
    <dl className="mt-3 grid max-w-xl grid-cols-[minmax(0,1fr)_auto] gap-x-6 gap-y-1">
      {entries.map((entry) => (
        <div key={entry.name} className="contents">
          <dt className="font-mono text-caption text-ink-muted">{entry.name}</dt>
          <dd className="m-0 text-right font-mono text-caption text-ink-foreground tabular-nums">
            {entry.value}
          </dd>
        </div>
      ))}
    </dl>
  );
}

/** Every color swatch with its name and hex, the type scale and the control heights. */
export function TokensPage({ theme }: { theme: Theme }) {
  return (
    <div className="mt-6 flex flex-col gap-8" data-theme-shown={theme}>
      <section aria-labelledby="gallery-colors">
        <h2 id="gallery-colors">Colors ({theme})</h2>
        <ul className="mt-3 grid grid-cols-[repeat(auto-fill,minmax(180px,1fr))] gap-3">
          {palettes[theme].map((color) => (
            <li
              key={color.name}
              className="flex items-center gap-3 rounded-control border border-surface-border bg-surface-card p-2"
            >
              <span
                aria-hidden
                className="size-8 shrink-0 rounded-control border border-surface-border"
                style={{ backgroundColor: `var(--fogon-color-${color.name})` }}
              />
              <span className="min-w-0">
                <span className="block truncate text-label">{color.name}</span>
                <span className="block font-mono text-caption text-ink-muted">{color.value}</span>
              </span>
            </li>
          ))}
        </ul>
      </section>
      <section aria-labelledby="gallery-type">
        <h2 id="gallery-type">Type scale</h2>
        <ul className="mt-3 flex flex-col gap-2">
          {typeScale.map((step) => (
            <li key={step.name} className="flex items-baseline gap-4">
              <span className="w-28 font-mono text-caption text-ink-muted">
                {step.name} · {step.px}px
              </span>
              <span style={{ fontSize: `var(--fogon-font-size-${step.name})` }}>
                The kitchen is open
              </span>
            </li>
          ))}
        </ul>
      </section>
      <section aria-labelledby="gallery-heights">
        <h2 id="gallery-heights">Control heights</h2>
        <ul className="mt-3 flex flex-wrap items-end gap-4">
          {controlHeights.map((height) => (
            <li key={height.name} className="flex flex-col items-start gap-1">
              <span
                aria-hidden
                className="block w-20 rounded-control border border-surface-border bg-surface-raised"
                style={{ height: `var(--fogon-control-height-${height.name})` }}
              />
              <span className="font-mono text-caption text-ink-muted">
                {height.name} · {height.px}px
              </span>
            </li>
          ))}
        </ul>
      </section>
      <section aria-labelledby="gallery-space">
        <h2 id="gallery-space">Spacing</h2>
        <ul className="mt-3 flex flex-col gap-1.5">
          {spaceScale.map((step) => (
            <li key={step.name} className="flex items-center gap-4">
              <span className="w-28 font-mono text-caption text-ink-muted">
                {step.name} · {step.px}px
              </span>
              <span
                aria-hidden
                className="block h-2 rounded-chip bg-primary"
                style={{ width: `${step.px}px` }}
              />
            </li>
          ))}
        </ul>
      </section>
      <section aria-labelledby="gallery-layout">
        <h2 id="gallery-layout">Layout</h2>
        <TokenList entries={layoutSizes} />
      </section>
      <section aria-labelledby="gallery-elevation">
        <h2 id="gallery-elevation">Elevation</h2>
        <ul className="mt-3 flex flex-wrap gap-6">
          {elevations.map((name) => (
            <li
              key={name}
              className="flex h-20 w-40 items-end rounded-card border border-surface-border bg-surface-raised p-3"
              style={{ boxShadow: `var(--fogon-elevation-${name})` }}
            >
              <span className="font-mono text-caption text-ink-muted">shadow-{name}</span>
            </li>
          ))}
        </ul>
      </section>
      <section aria-labelledby="gallery-motion">
        <h2 id="gallery-motion">Motion and layers</h2>
        <div className="flex flex-wrap gap-x-12">
          <TokenList entries={motionTokens} />
          <TokenList entries={zLayers.map((layer) => ({ ...layer, name: `z-${layer.name}` }))} />
        </div>
      </section>
      <section aria-labelledby="gallery-status">
        <h2 id="gallery-status">Status vocabulary</h2>
        <ul className="mt-3 flex flex-col gap-2">
          {STATUS_KEYS.map((key) => (
            <li key={key} className="flex items-center gap-3 text-body-sm">
              <span
                aria-hidden
                className="size-2 shrink-0 rounded-chip"
                style={{ backgroundColor: `var(--fogon-color-${STATUSES[key].tone})` }}
              />
              <span className="w-32 font-medium">{STATUSES[key].label}</span>
              <span className="w-24 font-mono text-caption text-ink-faint">{key}</span>
              <span className="text-ink-muted">{STATUSES[key].description}</span>
            </li>
          ))}
        </ul>
      </section>
    </div>
  );
}
