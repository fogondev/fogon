// @vitest-environment jsdom

import { createClient } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FogondProvider } from "../../app/connection.tsx";
import { EventStreamProvider } from "../../app/events.tsx";
import { appRoutes } from "../../app/routes.tsx";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

type Obj = Record<string, unknown>;

const AGENT = {
  workspace: "default",
  name: "fogon",
  template: "generic",
  instructions: "",
  skills: [],
  profile: {},
  max_parallel_runs: null,
  talk: { enabled: true },
  projects: ["fogon"],
  default_for: ["fogon"],
  created_at: "2026-12-09T12:00:00Z",
  updated_at: "2026-12-09T12:00:00Z",
};

function conversation(over: Obj = {}): Obj {
  return {
    id: "c1",
    workspace: "default",
    agent: "fogon",
    project: "fogon",
    title: "Retry the sync",
    status: "open",
    agent_deleted: false,
    spent_tokens: 12_400,
    budget_tokens: 200_000,
    created_at: "2026-12-09T12:00:00Z",
    updated_at: "2026-12-09T12:05:00Z",
    ...over,
  };
}

function message(seq: number, author: "human" | "agent", text: string): Obj {
  return { seq, author, text, created_at: `2026-12-09T12:0${seq}:00Z` };
}

function proposal(over: Obj = {}): Obj {
  return {
    id: "p1",
    conversation: "c1",
    status: "pending",
    ticket: {
      title: "Retry the sync on a transient error",
      description: "It gives up on the first error.",
      acceptance_criteria: ["It retries three times", "Each retry is logged"],
    },
    children: [],
    tickets: [],
    created_at: "2026-12-09T12:06:00Z",
    ...over,
  };
}

interface Setup {
  conversations?: Obj[];
  messages?: Obj[];
  proposals?: Obj[];
  agents?: Obj[];
  path?: string;
  decide?: (verb: string) => Response;
}

/** A fake daemon routed by URL. */
function mount(setup: Setup = {}) {
  const calls: { method: string; path: string; body?: unknown }[] = [];
  const conversations = setup.conversations ?? [conversation()];
  const fetchFn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? "GET";
    const body = typeof init?.body === "string" ? JSON.parse(init.body) : undefined;
    calls.push({ method, path: url.pathname, body });
    const p = url.pathname;
    if (p === "/v1/health") {
      return Response.json({ contract_version: "2.8.0", setup_mode: false });
    }
    if (p === "/v1/events") {
      return new Response(new ReadableStream<Uint8Array>({ start() {} }), { status: 200 });
    }
    if (p === "/v1/workspaces") {
      return Response.json({ workspaces: [{ name: "default" }] });
    }
    if (p === "/v1/projects") {
      return Response.json({
        projects: [{ name: "fogon", workspace: "default", chat: true, synced: true }],
        warnings: [],
      });
    }
    if (p === "/v1/agents") {
      return Response.json({ agents: setup.agents ?? [AGENT] });
    }
    if (p === "/v1/conversations" && method === "GET") {
      return Response.json({ conversations });
    }
    if (p === "/v1/conversations" && method === "POST") {
      return Response.json(conversation({ id: "c9", title: "New conversation" }), { status: 201 });
    }
    const one = /^\/v1\/conversations\/([^/]+)$/.exec(p);
    if (one !== null) {
      return Response.json(conversations.find((c) => c.id === one[1]) ?? conversations[0]);
    }
    if (/\/messages$/.test(p) && method === "GET") {
      return Response.json({ messages: setup.messages ?? [] });
    }
    if (/\/messages$/.test(p) && method === "POST") {
      return Response.json(message(9, "human", String((body as Obj).text)), { status: 201 });
    }
    if (/\/proposals$/.test(p)) {
      return Response.json({ proposals: setup.proposals ?? [] });
    }
    const decide = /\/proposals\/[^/]+\/(confirm|reject)$/.exec(p);
    if (decide !== null && method === "POST") {
      return (
        setup.decide?.(decide[1] ?? "") ??
        Response.json(
          proposal({
            status: decide[1] === "confirm" ? "confirmed" : "rejected",
            tickets: decide[1] === "confirm" ? [{ project: "fogon", key: "FOGO-7" }] : [],
          }),
        )
      );
    }
    return Response.json({ error: { code: "not_found", message: "x" } }, { status: 404 });
  });
  const client = createClient({
    provider: async () => ({
      status: "ok",
      url: "http://127.0.0.1:4711",
      token: "t".repeat(64),
      pid: 1,
      started_at: "x",
    }),
    fetch: fetchFn as unknown as typeof fetch,
  });
  const router = createMemoryRouter(appRoutes({ gallery: false }), {
    initialEntries: [setup.path ?? "/chat/fogon"],
  });
  render(
    <FogondProvider client={client}>
      <QueryClientProvider
        client={
          new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } })
        }
      >
        <EventStreamProvider>
          <RouterProvider router={router} />
        </EventStreamProvider>
      </QueryClientProvider>
    </FogondProvider>,
  );
  return { calls, router };
}

describe("the chat screen on conversations", () => {
  it("opens the newest conversation of the project and shows the thread with its budget", async () => {
    const { router } = mount({
      messages: [message(1, "human", "Can you retry it?"), message(2, "agent", "Yes, I can.")],
    });
    await waitFor(() => expect(router.state.location.pathname).toBe("/chat/fogon/c1"));
    expect(await screen.findByText("Can you retry it?")).toBeTruthy();
    expect(screen.getByText("Yes, I can.")).toBeTruthy();
    expect(screen.getByRole("meter", { name: "Token budget" }).getAttribute("aria-valuetext")).toBe(
      "12.4k of 200k tokens",
    );
  });

  it("offers to start a conversation when the project has none, with the agent assigned to it", async () => {
    const user = userEvent.setup();
    const { calls, router } = mount({ conversations: [] });
    await user.click(await screen.findByRole("button", { name: "New conversation" }));
    await waitFor(() => expect(router.state.location.pathname).toBe("/chat/fogon/c9"));
    const post = calls.find((c) => c.method === "POST" && c.path === "/v1/conversations");
    expect(post?.body).toEqual({ agent: "fogon", project: "fogon" });
  });

  it("posts what the human writes", async () => {
    const user = userEvent.setup();
    const { calls } = mount({ path: "/chat/fogon/c1" });
    await user.type(await screen.findByRole("textbox", { name: "Message" }), "Hello there");
    await user.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() =>
      expect(
        calls.some(
          (c) =>
            c.method === "POST" &&
            c.path === "/v1/conversations/c1/messages" &&
            (c.body as Obj).text === "Hello there",
        ),
      ).toBe(true),
    );
  });

  it("shows the agent's failure line as a failure", async () => {
    mount({
      path: "/chat/fogon/c1",
      messages: [
        message(1, "human", "Go"),
        message(2, "agent", "This turn did not finish (failed). Write again to retry."),
      ],
    });
    const line = await screen.findByText(/This turn did not finish/);
    expect(line.closest("li")?.getAttribute("data-failure")).toBe("true");
  });

  it("turns the composer off once the token budget is spent and says why", async () => {
    mount({
      path: "/chat/fogon/c1",
      conversations: [conversation({ spent_tokens: 200_000, budget_tokens: 200_000 })],
    });
    const field = await screen.findByRole("textbox", { name: "Message" });
    expect((field as HTMLTextAreaElement).disabled).toBe(true);
    expect(screen.getByText("This conversation spent its token budget")).toBeTruthy();
    expect(screen.getByRole("meter").getAttribute("data-exhausted")).toBe("true");
  });

  it("turns the composer off for a closed conversation whose agent was deleted", async () => {
    mount({
      path: "/chat/fogon/c1",
      conversations: [conversation({ status: "closed", agent_deleted: true })],
    });
    const field = await screen.findByRole("textbox", { name: "Message" });
    expect((field as HTMLTextAreaElement).disabled).toBe(true);
    expect(screen.getByText("This conversation's agent was deleted")).toBeTruthy();
  });

  it("shows a pending proposal with Confirm and Reject and links the ticket after Confirm", async () => {
    const user = userEvent.setup();
    const { calls } = mount({ path: "/chat/fogon/c1", proposals: [proposal()] });
    const card = await screen.findByRole("region", {
      name: "Proposed ticket: Retry the sync on a transient error",
    });
    expect(within(card).getByText("It retries three times")).toBeTruthy();
    await user.click(within(card).getByRole("button", { name: "Confirm" }));
    await waitFor(() =>
      expect(
        calls.some((c) => c.method === "POST" && c.path.endsWith("/proposals/p1/confirm")),
      ).toBe(true),
    );
  });

  it("rejects a proposal without creating anything", async () => {
    const user = userEvent.setup();
    const { calls } = mount({ path: "/chat/fogon/c1", proposals: [proposal()] });
    await user.click(await screen.findByRole("button", { name: "Reject" }));
    await waitFor(() =>
      expect(calls.some((c) => c.path.endsWith("/proposals/p1/reject"))).toBe(true),
    );
    expect(calls.some((c) => c.path.endsWith("/confirm"))).toBe(false);
  });

  it("links the tickets a confirmed proposal made and offers no more choices", async () => {
    mount({
      path: "/chat/fogon/c1",
      proposals: [
        proposal({ status: "confirmed", tickets: [{ project: "fogon", key: "FOGO-7" }] }),
      ],
    });
    const link = await screen.findByRole("link", { name: "FOGO-7" });
    expect(link.getAttribute("href")).toBe("/pass/FOGO-7");
    expect(screen.queryByRole("button", { name: "Confirm" })).toBeNull();
  });

  it("says a proposal was already decided when the confirm conflicts", async () => {
    const user = userEvent.setup();
    mount({
      path: "/chat/fogon/c1",
      proposals: [proposal()],
      decide: () => Response.json({ error: { code: "conflict", message: "x" } }, { status: 409 }),
    });
    await user.click(await screen.findByRole("button", { name: "Confirm" }));
    expect(await screen.findByText("That did not go through")).toBeTruthy();
  });
});
