import type { Page } from "@playwright/test";

type Json = Record<string, unknown>;

/** What a mocked conversation shows: the thread, the proposals and the budget it has spent. */
export interface MockedConversation {
  messages: Json[];
  proposals: Json[];
  spent: number;
  budget: number;
  status?: "open" | "closed";
  agentDeleted?: boolean;
}

/** A message of the thread, as fogond serves it. */
export function message(seq: number, author: "human" | "agent", text: string, at: Date): Json {
  return { seq, author, text, created_at: at.toISOString() };
}

/** A pending (or decided) ticket proposal, as fogond serves it. */
export function proposal(over: Json = {}): Json {
  return {
    id: "p1",
    conversation: "c1",
    status: "pending",
    ticket: {
      title: "Retry the sync on a transient error",
      description:
        "The sync gives up on the first network error. It should retry before it reports a problem.",
      acceptance_criteria: [
        "It retries up to three times with a pause between tries",
        "Each retry leaves a line in the log",
      ],
    },
    children: [],
    tickets: [],
    created_at: new Date().toISOString(),
    ...over,
  };
}

/**
 * Answers the conversation routes of fogond from a fixture: what is drawn, not how it is fetched. The project and the
 * rest of the kitchen still come from the real daemon.
 */
export async function mockConversation(page: Page, state: MockedConversation): Promise<void> {
  const now = new Date().toISOString();
  const conversation = () => ({
    id: "c1",
    workspace: "default",
    agent: "fogon",
    project: "fogon",
    title: "Retry the sync",
    status: state.status ?? "open",
    agent_deleted: state.agentDeleted ?? false,
    spent_tokens: state.spent,
    budget_tokens: state.budget,
    created_at: now,
    updated_at: now,
  });
  await page.route(/\/v1\/conversations(\/|\?|$)/, async (route) => {
    const url = new URL(route.request().url());
    const method = route.request().method();
    const path = url.pathname;
    if (path === "/v1/conversations" && method === "GET") {
      return route.fulfill({ json: { conversations: [conversation()] } });
    }
    if (/\/messages$/.test(path) && method === "GET") {
      return route.fulfill({ json: { messages: state.messages } });
    }
    if (/\/proposals$/.test(path)) {
      return route.fulfill({ json: { proposals: state.proposals } });
    }
    if (/\/proposals\/[^/]+\/(confirm|reject)$/.test(path) && method === "POST") {
      const confirmed = path.endsWith("/confirm");
      const decided = proposal({
        status: confirmed ? "confirmed" : "rejected",
        tickets: confirmed ? [{ project: "fogon", key: "FOGO-9" }] : [],
      });
      state.proposals = [decided];
      return route.fulfill({ json: decided });
    }
    if (/^\/v1\/conversations\/[^/]+$/.test(path)) {
      return route.fulfill({ json: conversation() });
    }
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "x" } } });
  });
}
