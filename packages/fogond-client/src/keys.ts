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
  /** The project's agent and its chats (`listChats`). */
  chat: (project: string) => ["fogond", "chat", project] as const,
  /** One chat of the project (`getChat`); under `chat(project)`, so one invalidation reaches both. */
  chatOne: (project: string, chat: string) => ["fogond", "chat", project, chat] as const,
  /** The thread of one chat; `chatMessages(project)` alone is the prefix of every chat of the project. */
  chatMessages: (project: string, chat?: string) =>
    chat === undefined
      ? (["fogond", "chat-messages", project] as const)
      : (["fogond", "chat-messages", project, chat] as const),
  /** The conversations of one project (or of the workspace); `conversations()` alone is the prefix of every list. */
  conversations: (workspace?: string, project?: string) =>
    workspace === undefined
      ? (["fogond", "conversations"] as const)
      : (["fogond", "conversations", workspace, project ?? null] as const),
  /** One conversation (`getConversation`): its budget and whether it is open. */
  conversation: (id: string) => ["fogond", "conversation", id] as const,
  /** The thread of one conversation. */
  conversationMessages: (id: string) => ["fogond", "conversation-messages", id] as const,
  /** The ticket proposals of one conversation. */
  conversationProposals: (id: string) => ["fogond", "conversation-proposals", id] as const,
  approvals: (status?: string) => ["fogond", "approvals", status] as const,
  problems: (project?: string) => ["fogond", "problems", project] as const,
  setup: (...parts: string[]) => ["fogond", "setup", ...parts] as const,
  doctor: () => ["fogond", "doctor"] as const,
  /** The projects, of one workspace when it is named; `projects()` alone is the prefix of every workspace's list. */
  projects: (workspace?: string) =>
    workspace === undefined
      ? (["fogond", "projects"] as const)
      : (["fogond", "projects", workspace] as const),
  /** The workspaces of the orchestrator (`listWorkspaces`). */
  workspaces: () => ["fogond", "workspaces"] as const,
  /** The agents, of one workspace when it is named; `agents()` alone is the prefix of every workspace's list. */
  agents: (workspace?: string) =>
    workspace === undefined
      ? (["fogond", "agents"] as const)
      : (["fogond", "agents", workspace] as const),
  /** The templates an agent can be created from, in one workspace. */
  agentTemplates: (workspace?: string) => ["fogond", "agent-templates", workspace] as const,
  /** What an agent proposed for its memory and a person has not decided (`listAgentMemoryProposals`). */
  agentMemory: (workspace: string, agent: string) =>
    ["fogond", "agent-memory", workspace, agent] as const,
  /** The secrets of one workspace and its runtimes (`listSecrets`); `secrets()` alone is the prefix of every workspace. */
  secrets: (workspace?: string) =>
    workspace === undefined
      ? (["fogond", "secrets"] as const)
      : (["fogond", "secrets", workspace] as const),
  syncPlan: () => ["fogond", "sync-plan"] as const,
};
