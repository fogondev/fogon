import { PERSPECTIVE_NAMES, PERSPECTIVE_SKILLS } from "@fogon/ui-tokens/perspectives";
import { PerspectiveAvatar } from "./avatar.tsx";
import { cn } from "./lib/cn.ts";

/** Props of {@link PerspectivesRow}. */
export interface PerspectivesRowProps {
  /** The skills the agent has loaded (`security`, `qa`…): their perspectives are lit. */
  lit?: readonly string[];
  className?: string;
}

/**
 * The perspectives of the chat: one small character per skill the agent can load, dim until the agent loads its
 * skill and lit while it is loaded. A lit one says "loaded" to a screen reader; colour never carries it alone.
 */
export function PerspectivesRow({ lit = [], className }: PerspectivesRowProps) {
  return (
    <ul aria-label="Perspectives" className={cn("flex items-center gap-2", className)}>
      {PERSPECTIVE_SKILLS.map((perspective) => {
        const on = lit.includes(perspective);
        const name = PERSPECTIVE_NAMES[perspective];
        return (
          <li
            key={perspective}
            data-perspective={perspective}
            data-lit={on ? "true" : "false"}
            aria-label={on ? `${name}, loaded` : name}
            title={name}
            className={cn("inline-flex transition-opacity", on ? "opacity-100" : "opacity-40")}
          >
            <PerspectiveAvatar
              perspective={perspective}
              size="sm"
              state={on ? "cooking" : undefined}
            />
            {on && <span className="sr-only">loaded</span>}
          </li>
        );
      })}
    </ul>
  );
}
