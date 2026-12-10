/**
 * The brigade's own machine values in words. Candidates for `packages/ui/src/labels.ts` (frozen while the screens
 * move to the design system): a value not listed reads as its words, never as its key.
 */

/** `stack_commands` as "Stack commands". */
function words(key: string): string {
  const spaced = key.replace(/[-_]+/g, " ").trim();
  return spaced.charAt(0).toUpperCase() + spaced.slice(1);
}

/** A personality knob (`low`, `medium`, `high`); a knob the factory leaves unset is "Default". */
export function levelLabel(level: string | null): string {
  return level === null ? "Default" : words(level);
}

/** A memory entry's tier: "Semantic" (what it knows) or "Episodic" (what happened). */
export function tierLabel(tier: string): string {
  return words(tier);
}

const PERMISSION_SOURCES: Readonly<Record<string, string>> = {
  role: "Role",
  stack_commands: "Stack commands",
  factory: "factory.yaml",
};

/** Where a permission rule comes from: the role's pack, the stack's commands, or factory.yaml. */
export function permissionSourceLabel(source: string): string {
  return PERMISSION_SOURCES[source] ?? words(source);
}
