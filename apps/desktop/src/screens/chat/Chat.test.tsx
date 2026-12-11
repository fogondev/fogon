// @vitest-environment jsdom

import { createClient } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FogondProvider } from "../../app/connection.tsx";
import { EventStreamProvider } from "../../app/events.tsx";
import { appRoutes } from "../../app/routes.tsx";

const openUrl = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  openUrl.mockReset();
});

const enc = new TextEncoder();
const CHAT = {
  id: "s1",
  created_at: "2026-12-09T12:00:00Z",
  agent_state: "idle",
  perspectives: [],
};

type Msg = Record<string, unknown>;

/** A chat message with every field of the contract's `ChatMessage`. */
function msg(id: string, at: string, over: Msg = {}): Msg {
  return {
    id,
    at,
    source: "chat",
    issue: null,
    author: "agent",
    quick_actions: [],
    failure: null,
    text: `text of ${id}`,
    card: null,
    card_error: null,
    in_reply_to: null,
    answer: null,
    ...over,
  };
}

const error = (status: number, code: string) =>
  Response.json({ error: { code, message: "x" } }, { status });

interface Setup {
  chat?: Response | (() => Response);
  chats?: unknown[];
  perspectives?: string[];
  agentState?: "thinking" | "idle";
  newest?: Msg[];
  older?: Msg[];
  send?: (body: Record<string, unknown>, headers: Headers) => Response | Promise<Response>;
  startSession?: () => Response;
  health?: Record<string, unknown>;
}

/** A fake daemon routed by URL, with an event stream the test pushes into. */
function mount(setup: Setup = {}) {
  const calls: { method: string; path: string; body?: unknown; headers: Headers }[] = [];
  const streams: ReadableStreamDefaultController<Uint8Array>[] = [];
  const fetchFn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const path = url.pathname + url.search;
    const method = init?.method ?? "GET";
    const headers = new Headers(init?.headers);
    const body = typeof init?.body === "string" ? JSON.parse(init.body) : undefined;
    calls.push({ method, path, body, headers });
    if (url.pathname === "/v1/health") {
      return Response.json({
        contract_version: "2.0.0",
        setup_mode: false,
        chat: { refused: null },
        ...setup.health,
      });
    }
    if (url.pathname === "/v1/events") {
      return new Response(
        new ReadableStream<Uint8Array>({
          start(controller) {
            streams.push(controller);
          },
        }),
        { status: 200 },
      );
    }
    if (url.pathname === "/v1/chat/fogon" && method === "GET") {
      if (typeof setup.chat === "function") {
        return setup.chat();
      }
      return (
        setup.chat ??
        Response.json({
          project: "fogon",
          agent: "fogon",
          chats: setup.chats ?? [
            {
              ...CHAT,
              agent_state: setup.agentState ?? "idle",
              perspectives: setup.perspectives ?? [],
            },
          ],
        })
      );
    }
    if (url.pathname === "/v1/chat/fogon/chats" && method === "POST") {
      return setup.startSession?.() ?? Response.json(CHAT, { status: 201 });
    }
    if (url.pathname === "/v1/chat/fogon/chats/s1/messages" && method === "GET") {
      if (url.searchParams.has("cursor")) {
        return Response.json({ messages: setup.older ?? [], next_cursor: null });
      }
      return Response.json({
        messages: setup.newest ?? [],
        next_cursor: setup.older ? "a1b2c3d4-c1" : null,
      });
    }
    if (url.pathname === "/v1/chat/fogon/chats/s1/messages" && method === "POST") {
      return (
        setup.send?.(body, headers) ??
        Response.json(msg("chat:new", "2026-12-09T12:10:00Z", { author: "human" }), {
          status: 201,
        })
      );
    }
    return error(404, "not_found");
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
    initialEntries: ["/chat/fogon"],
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
  let n = 0;
  const push = async (type: string, data: unknown) => {
    await waitFor(() => expect(streams.length).toBeGreaterThan(0));
    n += 1;
    await act(async () => {
      streams
        .at(-1)
        ?.enqueue(
          enc.encode(`id: a1b2c3d4-${n}\nevent: ${type}\ndata: ${JSON.stringify(data)}\n\n`),
        );
      await new Promise((r) => setTimeout(r, 5));
    });
  };
  return { calls, push, router };
}

const T = (n: number) => `2026-12-09T12:0${n}:00Z`;

describe("the chat screen", () => {
  it("opens the first chat once when the project has none, and the newest one otherwise", async () => {
    const { calls, router } = mount({ chats: [] });
    await screen.findByRole("textbox", { name: "Message" }).catch(() => null);
    await waitFor(() => expect(router.state.location.pathname).toBe("/chat/fogon/s1"));
    const posts = calls.filter((c) => c.method === "POST" && c.path === "/v1/chat/fogon/chats");
    expect(posts).toHaveLength(1);
    cleanup();
    const second = mount({ chats: [CHAT, { ...CHAT, id: "s2" }] });
    await waitFor(() => expect(second.router.state.location.pathname).toBe("/chat/fogon/s2"));
    expect(second.calls.some((c) => c.method === "POST")).toBe(false);
  });

  it("starts a new chat of the project from its header and goes to it", async () => {
    const user = userEvent.setup();
    const { calls, router } = mount({
      startSession: () => Response.json({ ...CHAT, id: "s3" }, { status: 201 }),
    });
    await waitFor(() => expect(router.state.location.pathname).toBe("/chat/fogon/s1"));
    await user.click(await screen.findByRole("button", { name: "New chat" }));
    await waitFor(() => expect(router.state.location.pathname).toBe("/chat/fogon/s3"));
    expect(
      calls.filter((c) => c.method === "POST" && c.path === "/v1/chat/fogon/chats"),
    ).toHaveLength(1);
  });

  it("names the project in the header and links the chats of a project that has several", async () => {
    mount({ chats: [CHAT, { ...CHAT, id: "s2" }] });
    expect(await screen.findByText("fogon")).toBeTruthy();
    const nav = await screen.findByRole("navigation", { name: "Chats" });
    expect(
      within(nav)
        .getAllByRole("link")
        .map((l) => l.textContent),
    ).toEqual(["Chat 1", "Chat 2"]);
    expect(within(nav).getByRole("link", { name: "Chat 2" }).getAttribute("aria-current")).toBe(
      "page",
    );
  });

  it("lights the perspectives the agent loaded in this chat, and one more when the event arrives", async () => {
    const { push } = mount({ perspectives: ["security"] });
    await screen.findByRole("list", { name: "Perspectives" });
    // The page remounts when `/chat/fogon` redirects to the chat: read the row fresh every time.
    const lit = () =>
      within(screen.getByRole("list", { name: "Perspectives" }))
        .getAllByRole("listitem")
        .filter((li) => li.getAttribute("data-lit") === "true")
        .map((li) => li.getAttribute("data-perspective"));
    await waitFor(() => expect(lit()).toEqual(["security"]));
    await push("chat.perspective", { project: "fogon", chat: "s1", skill: "qa" });
    await waitFor(() => expect(lit()).toEqual(["security", "qa"]));
    // Another chat's perspective does not light this one.
    await push("chat.perspective", { project: "fogon", chat: "other", skill: "infra" });
    expect(lit()).toEqual(["security", "qa"]);
  });

  it("shows the history oldest to newest and loads older messages", async () => {
    const user = userEvent.setup();
    const { calls } = mount({
      newest: [msg("chat:3", T(3)), msg("chat:4", T(4))],
      older: [msg("chat:1", T(1)), msg("chat:2", T(2))],
    });
    await screen.findByText("text of chat:4");
    const order = () =>
      screen.getAllByText(/^text of chat:/).map((el) => el.textContent?.replace("text of ", ""));
    expect(order()).toEqual(["chat:3", "chat:4"]);
    await user.click(screen.getByRole("button", { name: "Load older messages" }));
    await screen.findByText("text of chat:1");
    expect(order()).toEqual(["chat:1", "chat:2", "chat:3", "chat:4"]);
    expect(calls.some((c) => c.path.includes("cursor=a1b2c3d4-c1"))).toBe(true);
    expect(screen.queryByRole("button", { name: "Load older messages" })).toBeNull();
  });

  it("renders the messages in the order the API gives them, never by their clock", async () => {
    const user = userEvent.setup();
    // Each page is oldest to newest and the newest page comes first; the stamps disagree on purpose (an agent's
    // clock can run behind), and the thread still follows the API.
    mount({
      newest: [msg("chat:3", T(7)), msg("chat:4", T(2))],
      older: [msg("chat:1", T(9)), msg("chat:2", T(1))],
    });
    await screen.findByText("text of chat:4");
    const order = () =>
      within(screen.getByRole("list", { name: "Conversation" }))
        .getAllByText(/^text of chat:/)
        .map((el) => el.textContent?.replace("text of ", ""));
    expect(order()).toEqual(["chat:3", "chat:4"]);
    await user.click(screen.getByRole("button", { name: "Load older messages" }));
    await screen.findByText("text of chat:1");
    expect(order()).toEqual(["chat:1", "chat:2", "chat:3", "chat:4"]);
  });

  it("names the author once per run of messages and separates the days", async () => {
    const day = (d: number, m: number) => `2025-03-0${d}T12:0${m}:00Z`;
    mount({
      newest: [
        msg("chat:1", day(1, 0)),
        msg("chat:2", day(1, 1)),
        msg("chat:3", day(1, 2), { author: "human", text: "first" }),
        msg("chat:4", day(1, 3), { author: "human", text: "second" }),
        msg("chat:5", day(1, 4)),
        msg("chat:6", day(2, 0)),
      ],
    });
    const thread = await screen.findByRole("list", { name: "Conversation" });
    await within(thread).findByText("text of chat:6");
    // Two runs of the agent on the first day, and a new run on the next day.
    expect(within(thread).getAllByText("Agent")).toHaveLength(3);
    expect(within(thread).getAllByText("You")).toHaveLength(1);
    const days = within(thread).getAllByRole("separator");
    expect(days.map((separator) => separator.textContent)).toEqual(["Mar 1, 2025", "Mar 2, 2025"]);
  });

  it("sends the text with an Idempotency-Key and shows the thinking line while it waits", async () => {
    const user = userEvent.setup();
    let release: (r: Response) => void = () => {};
    const { calls } = mount({
      send: () => new Promise<Response>((r) => (release = r)),
    });
    await user.type(await screen.findByRole("textbox", { name: "Message" }), "Build the waitlist");
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText("The agent is thinking…")).toBeTruthy();
    const post = calls.find((c) => c.method === "POST" && c.path.endsWith("/messages"));
    expect(post?.body).toEqual({ text: "Build the waitlist" });
    expect(post?.headers.get("Idempotency-Key")).toMatch(/^[0-9a-f-]{36}$/);
    release(
      Response.json(msg("chat:9", T(5), { author: "human", text: "Build the waitlist" }), {
        status: 201,
      }),
    );
    expect(await screen.findByText("Build the waitlist")).toBeTruthy();
    await waitFor(() => expect(screen.queryByText("The agent is thinking…")).toBeNull());
    expect((screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement).value).toBe(
      "",
    );
  });

  it("shows the thinking line while the agent is in a turn", async () => {
    mount({ agentState: "thinking" });
    expect(await screen.findByText("The agent is thinking…")).toBeTruthy();
  });

  it("shows a message that arrives as an event, without asking for the history again", async () => {
    const { calls, push } = mount({ newest: [msg("chat:1", T(1))] });
    await screen.findByText("text of chat:1");
    const before = calls.filter((c) =>
      c.path.startsWith("/v1/chat/fogon/chats/s1/messages"),
    ).length;
    await push("chat.message", { project: "fogon", chat: "s1", message: msg("chat:2", T(2)) });
    expect(await screen.findByText("text of chat:2")).toBeTruthy();
    await push("chat.message", { project: "fogon", chat: "s1", message: msg("chat:2", T(2)) });
    expect(screen.getAllByText("text of chat:2")).toHaveLength(1);
    expect(calls.filter((c) => c.path.startsWith("/v1/chat/fogon/chats/s1/messages")).length).toBe(
      before,
    );
  });

  it("renders the human, the agent and fogond notices", async () => {
    mount({
      newest: [
        msg("chat:1", T(1), { author: "human", text: "hello" }),
        msg("fogond:1", T(3), { source: "fogond", author: "fogond", text: "a notice" }),
      ],
    });
    expect(await screen.findByText("hello")).toBeTruthy();
    expect(screen.getByText("You")).toBeTruthy();
    expect(screen.getByText("a notice")).toBeTruthy();
    expect(
      within(screen.getByRole("list", { name: "Conversation" })).getByText("Fogón"),
    ).toBeTruthy();
  });

  it("explains setup_required, not_allowed and orchestrator_unavailable", async () => {
    const user = userEvent.setup();
    cleanup();
    mount({ chat: error(409, "setup_required") });
    expect(await screen.findByText("Fogón is not set up yet")).toBeTruthy();
    cleanup();
    mount({
      chat: error(409, "not_allowed"),
      health: { chat: { refused: "An agent runs as you." } },
    });
    expect(await screen.findByText("The chat is not available")).toBeTruthy();
    expect(screen.getByText("An agent runs as you.")).toBeTruthy();
    cleanup();
    mount({ chat: error(404, "not_found") });
    expect(await screen.findByText("Fogón does not know this chat")).toBeTruthy();
    cleanup();
    mount({
      send: () => error(502, "orchestrator_unavailable"),
    });
    await user.type(await screen.findByRole("textbox", { name: "Message" }), "hi");
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText("Multica did not answer")).toBeTruthy();
    // The text stays so the human can send it again.
    expect((screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement).value).toBe(
      "hi",
    );
  });

  it("explains a refused send (not_allowed) and a missing setup (setup_required)", async () => {
    const user = userEvent.setup();
    mount({ send: () => error(409, "setup_required") });
    await user.type(await screen.findByRole("textbox", { name: "Message" }), "hi");
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText("Fogón is not set up yet")).toBeTruthy();
    cleanup();
    mount({ send: () => error(409, "not_allowed") });
    await user.type(await screen.findByRole("textbox", { name: "Message" }), "hi");
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText("The chat is not available")).toBeTruthy();
  });

  it("renders agent text as inert text and only https links as links showing their host", async () => {
    const user = userEvent.setup();
    const text = [
      "<img src=x onerror=alert(1)>",
      "<script>alert(2)</script>",
      '<a href="javascript:alert(3)">x</a>',
      "[js](javascript:alert(4))",
      "[file](file:///etc/passwd)",
      "![i](https://e.com/i.png)",
      "see [github.com/o/r/pull/1](https://evil.example/x) and https://github.com/o/r/pull/2",
    ].join("\n");
    const { router } = mount({ newest: [msg("chat:1", T(1), { text })] });
    await screen.findByText(/onerror=alert\(1\)/);
    const main = document.querySelector("main") as HTMLElement;
    expect(main.querySelector("img")).toBeNull();
    expect(main.querySelector("script")).toBeNull();
    expect(main.querySelector("[onerror]")).toBeNull();
    for (const a of main.querySelectorAll("a")) {
      expect(a.getAttribute("href") ?? "").not.toMatch(/^(javascript|file|data|tauri):/);
    }
    expect(main.textContent).toContain("[js](javascript:alert(4))");
    expect(main.textContent).toContain("![i](https://e.com/i.png)");
    const evil = screen.getByRole("link", { name: /evil\.example/ });
    expect(evil.textContent).toContain("github.com/o/r/pull/1");
    await user.click(evil);
    expect(openUrl).toHaveBeenCalledWith("https://evil.example/x");
    expect(router.state.location.pathname).toBe("/chat/fogon/s1");
    await user.click(screen.getByRole("link", { name: /github\.com\/o\/r\/pull\/2/ }));
    expect(openUrl).toHaveBeenLastCalledWith("https://github.com/o/r/pull/2");
  });

  it("draws fenced code as a block and backtick spans as inline code, still as inert text", async () => {
    const text = [
      "The deploy failed:",
      "```rust",
      "let pool = PgPool::connect(&url).await?;",
      "<b>not bold</b>",
      "```",
      "Retry `cargo test` once https://github.com/o/r/pull/2 is merged.",
    ].join("\n");
    mount({ newest: [msg("chat:1", T(1), { text })] });
    const block = await screen.findByText(/PgPool::connect/);
    expect(block.closest("pre")?.textContent).toBe(
      "let pool = PgPool::connect(&url).await?;\n<b>not bold</b>",
    );
    const main = document.querySelector("main") as HTMLElement;
    expect(main.querySelector("b")).toBeNull();
    expect(main.textContent).not.toContain("```");
    expect(screen.getByText("cargo test").tagName).toBe("CODE");
    expect(screen.getByRole("link", { name: /github\.com\/o\/r\/pull\/2/ })).toBeTruthy();
  });

  it("shows quick-action chips only on the newest agent message and sends the label", async () => {
    const user = userEvent.setup();
    const chips = (...labels: string[]) => labels.map((label) => ({ label }));
    const { calls } = mount({
      newest: [
        msg("chat:1", T(1), { quick_actions: chips("Old chip") }),
        msg("chat:2", T(2), { author: "human" }),
        msg("chat:3", T(3), { quick_actions: chips("Go ahead", "Not now") }),
        msg("fogond:1", T(4), { source: "fogond", author: "fogond" }),
      ],
    });
    await screen.findByRole("button", { name: "Go ahead" });
    expect(screen.queryByRole("button", { name: "Old chip" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Go ahead" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST" && c.path.endsWith("/messages"))?.body).toEqual({
        text: "Go ahead",
      }),
    );
  });

  it("never renders a card or chips for a message from another author", async () => {
    mount({
      newest: [
        msg("chat:1", T(1), {
          author: "other",
          text: "from someone",
          quick_actions: [{ label: "Sneaky" }],
          card: {
            type: "question",
            id: "q",
            prompt: "Sneaky prompt",
            options: [],
            free_text: true,
          },
        }),
      ],
    });
    await screen.findByText("from someone");
    expect(screen.queryByText("Sneaky prompt")).toBeNull();
    expect(screen.queryByRole("button", { name: "Sneaky" })).toBeNull();
  });

  it("shows the cards and answers a question with the option text", async () => {
    const user = userEvent.setup();
    const { calls } = mount({
      newest: [
        msg("chat:1", T(1), {
          card: {
            type: "question",
            id: "stack",
            prompt: "Which stack <b>now</b>?",
            options: [
              { id: "rust", label: "Rust", detail: "fast" },
              { id: "go", label: "Go" },
            ],
            free_text: false,
          },
        }),
        msg("chat:2", T(2), {
          card: {
            type: "plan",
            id: "p1",
            title: "Ship the waitlist",
            steps: ["Write the API", "Deploy"],
            issues: ["FOGO-7"],
          },
        }),
        msg("fogond:1", T(4), {
          source: "fogond",
          author: "fogond",
          card: {
            type: "order_up",
            issue: { key: "FOGO-7", title: "Waitlist", project: "fogon", status: "done" },
            pr_count: 2,
          },
        }),
        msg("fogond:2", T(5), {
          source: "fogond",
          author: "fogond",
          card: {
            type: "approval",
            id: "11111111-1111-1111-1111-111111111111",
            station: "developer",
            issue: "FOGO-7",
            run: "r1",
            kind: "command",
            subject: "cargo",
            reason: "command_not_allowed",
            allowable: true,
            runs_code: true,
            runs_code_reason: "project_runner",
            affects_workflow: false,
            count: 1,
            refused_at: T(5),
            status: "open",
            install: null,
          },
        }),
        msg("chat:6", T(6), {
          card: {
            type: "question",
            id: "done",
            prompt: "Answered one",
            options: [
              { id: "a", label: "A" },
              { id: "b", label: "B" },
            ],
            free_text: false,
          },
          answer: { choice: "a", text: null },
        }),
      ],
    });
    expect(await screen.findByText("Which stack <b>now</b>?")).toBeTruthy();
    expect(screen.getByText("Ship the waitlist")).toBeTruthy();
    expect(screen.getAllByRole("link", { name: "FOGO-7" })[0]?.getAttribute("href")).toBe(
      "/pass/FOGO-7",
    );
    expect(screen.getByText(/cargo/)).toBeTruthy();
    const approval = screen.getByText(/cargo/).closest("[data-card]") as HTMLElement;
    expect(within(approval).queryAllByRole("button")).toHaveLength(0);
    const answered = screen.getByText("Answered one").closest("[data-card]") as HTMLElement;
    expect(within(answered).queryAllByRole("button")).toHaveLength(0);
    await user.click(screen.getByRole("button", { name: /^Go\b/ }));
    await waitFor(() =>
      // The answer names the card's message and the option, and is never a `steer`.
      expect(calls.find((c) => c.method === "POST" && c.path.endsWith("/messages"))?.body).toEqual({
        text: "Go",
        in_reply_to: "chat:1",
        choice: "go",
      }),
    );
  });
});

describe("the chat in Andrew's shape", () => {
  it("says what the agent is under its name, with the project beside the name", async () => {
    mount({ newest: [msg("chat:1", T(1), { text: "Morning." })] });
    const bar = await screen.findByRole("banner");
    expect(
      within(bar).getByText("This project's agent: ask it for a change, a status, or a decision."),
    ).toBeTruthy();
    expect(within(bar).getByText("fogon")).toBeTruthy();
  });

  it("puts the human in the bubble and names the agent in its colour", async () => {
    mount({
      newest: [
        msg("chat:1", T(1), { text: "Morning." }),
        msg("chat:2", T(2), { author: "human", text: "Add Google sign-in" }),
      ],
    });
    const mine = (await screen.findByText("Add Google sign-in")).closest("[data-bubble]");
    expect(mine?.className).toContain("bg-surface-bubble");
    expect(screen.getByText("Morning.").closest("[data-bubble]")).toBeNull();
    expect(screen.getByText("Agent", { selector: "span" }).className).toContain(
      "text-ink-foreground",
    );
  });

  it("tints a question's answers with the fire and keeps the quick replies quiet", async () => {
    mount({
      newest: [
        msg("chat:1", T(1), {
          quick_actions: [{ label: "Summarize yesterday" }],
          card: {
            type: "question",
            id: "q1",
            prompt: "Who can sign in?",
            options: [
              { id: "all", label: "Everyone" },
              { id: "team", label: "The team" },
            ],
            free_text: true,
          },
        }),
      ],
    });
    const everyone = await screen.findByRole("button", { name: "Everyone" });
    expect(everyone.className).toContain("bg-fire-tint");
    const chip = screen.getByRole("button", { name: "Summarize yesterday" });
    expect(chip.className).toContain("rounded-full");
    expect(chip.className).not.toContain("fire");
  });

  it("sends with a Send button beside the field", async () => {
    mount();
    await screen.findByRole("textbox", { name: "Message" });
    const send = screen.getByRole("button", { name: "Send" });
    expect(send.textContent).toBe("Send");
  });
});
