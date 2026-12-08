import type { ReactNode } from "react";

/** A screen that later parts fill in: a title and a line saying what comes here. */
export function Placeholder({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <main className="p-8">
      <h1>{title}</h1>
      <p className="mt-2 text-ink-muted">{children ?? "This screen is not built yet."}</p>
    </main>
  );
}
