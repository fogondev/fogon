/** The query keys of every v1 read model (FOGO-157). The first element is always `"fogond"`, the second is unique. */

/** A TanStack Query key. */
export type QueryKey = readonly unknown[];

/** Filters of a list read (activity, stats): plain values only. */
export type Filters = Record<string, string | number | undefined>;

/** Key factories; later parts add theirs here. Keys hold route parameters already validated, never the token. */
export const keys = {
  all: ["fogond"] as const,
  kitchen: () => ["fogond", "kitchen"] as const,
  kitchenState: () => ["fogond", "kitchen-state"] as const,
  service: (project: string | null = null) => ["fogond", "service", project] as const,
  activity: (filters: Filters = {}) => ["fogond", "activity", filters] as const,
  stats: (filters: Filters = {}) => ["fogond", "stats", filters] as const,
  pass: (key: string) => ["fogond", "pass", key] as const,
  check: (key: string) => ["fogond", "check", key] as const,
  chat: (project: string) => ["fogond", "chat", project] as const,
  chatMessages: (project: string) => ["fogond", "chat-messages", project] as const,
  approvals: (status?: string) => ["fogond", "approvals", status] as const,
  problems: (project?: string) => ["fogond", "problems", project] as const,
  setup: (...parts: string[]) => ["fogond", "setup", ...parts] as const,
  doctor: () => ["fogond", "doctor"] as const,
  projects: () => ["fogond", "projects"] as const,
  syncPlan: () => ["fogond", "sync-plan"] as const,
};
