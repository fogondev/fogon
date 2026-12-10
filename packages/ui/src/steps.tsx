import type { ReactNode } from "react";
import { cn } from "./lib/cn.ts";

/** Props of {@link Steps}. */
export interface StepsProps {
  /** The steps' accessible name, when the heading above does not say it. */
  label?: string;
  children: ReactNode;
  className?: string;
}

/**
 * A short sequence the human follows in order (set up the kitchen, then restart fogond): an ordered list whose
 * numbers sit in quiet discs. For two to four steps; a longer procedure belongs in the docs.
 */
export function Steps({ label, children, className }: StepsProps) {
  return (
    <ol
      aria-label={label}
      className={cn("flex flex-col gap-4 text-left [counter-reset:fogon-step]", className)}
    >
      {children}
    </ol>
  );
}

/** Props of {@link Step}. */
export interface StepProps {
  /** What to do, in one line ("In a terminal, set up the kitchen:"). */
  title: ReactNode;
  /** What goes with it: a command to copy, a button. */
  children?: ReactNode;
}

/** One step of {@link Steps}: its number, what to do, and what goes with it. */
export function Step({ title, children }: StepProps) {
  return (
    <li className="flex gap-3 [counter-increment:fogon-step]">
      <span
        aria-hidden
        className="grid size-5 shrink-0 place-items-center rounded-full bg-surface-raised text-caption font-medium text-ink-muted tabular-nums before:content-[counter(fogon-step)]"
      />
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <p className="text-body-sm text-ink-muted">{title}</p>
        {children}
      </div>
    </li>
  );
}
