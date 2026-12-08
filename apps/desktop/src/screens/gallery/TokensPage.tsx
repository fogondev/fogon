import { controlHeights, palettes, type Theme, typeScale } from "@fogon/ui-tokens/theme";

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
    </div>
  );
}
