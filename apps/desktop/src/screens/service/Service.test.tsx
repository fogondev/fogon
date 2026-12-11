// @vitest-environment jsdom

import { createClient } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PerspectiveCharacters } from "../../app/characters.tsx";
import { FogondProvider } from "../../app/connection.tsx";
import { EventStreamProvider } from "../../app/events.tsx";
import { appRoutes } from "../../app/routes.tsx";

const NOW = "2026-12-09T12:00:00Z";

// jsdom has no ResizeObserver (the rail's tooltips and the scroll fades use it) and no matchMedia.
class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver ??= ResizeObserverStub as unknown as typeof ResizeObserver;

const savedMatchMedia = window.matchMedia;

/** A window of `width` px: `matchMedia` answers `max-width` queries from it. */
function windowOf(width: number) {
  window.matchMedia = ((query: string) => {
    const max = /max-width:\s*([\d.]+)px/.exec(query);
    return {
      matches: max === null ? false : width <= Number(max[1]),
      media: query,
      onchange: null,
      addEventListener: () => {},
      removeEventListener: () => {},
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => true,
    };
  }) as unknown as typeof window.matchMedia;
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"], now: new Date(NOW) });
});

afterEach(() => {
  cleanup();
  window.matchMedia = savedMatchMedia;
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const enc = new TextEncoder();
type Obj = Record<string, unknown>;

const issue = (key: string, title: string, over: Obj = {}): Obj => ({
  key,
  title,
  project: "fogon",
  status: "todo",
  ...over,
});

const rail = (key: string, title: string, firedAt: string | null): Obj => ({
  ...issue(key, title),
  fired_at: firedAt,
  repo: "fogondev/fogon",
});

const tokens = { input: 10, output: 20, cache_read: 0, cache_write: 0, total: 1234 };

const run = (id: string, over: Obj = {}): Obj => ({
  id,
  agent: "frontend",
  status: "completed",
  in_flight: false,
  created_at: "2026-12-09T10:00:00Z",
  started_at: "2026-12-09T10:00:00Z",
  completed_at: "2026-12-09T10:05:00Z",
  tokens,
  issue: issue("FOGO-12", "Waitlist", { status: "in_dev" }),
  description: "developer on FOGO-12",
  activity_status: "completed",
  duration_seconds: 300,
  ...over,
});

function service(over: Obj = {}): Obj {
  return {
    collected_at: NOW,
    rail: [
      rail("FOGO-20", "Newer", "2026-12-09T11:00:00Z"),
      rail("FOGO-10", "Older", "2026-12-09T09:00:00Z"),
    ],
    burners: [
      {
        agent: "frontend",
        project: "fogon",
        state: "cooking",
        issue: issue("FOGO-12", "Waitlist", { status: "in_dev" }),
        on_burner_seconds: 600,
      },
      {
        agent: "architecture",
        project: "fogon",
        state: "idle",
        issue: null,
        on_burner_seconds: null,
      },
    ],
    pass: [
      {
        ...issue("FOGO-30", "Ship it", { status: "ready_for_human" }),
        pr_count: 2,
        waiting_seconds: 7200,
      },
    ],
    today: { served: 3, burned: 0 },
    ...over,
  };
}

const error = (status: number, code: string) =>
  Response.json({ error: { code, message: "x" } }, { status });

interface Setup {
  service?: (project: string | null) => Response;
  activity?: (issue: string | null) => Response;
  kitchen?: Response;
  kitchenState?: Obj;
  problems?: Obj[];
  path?: string;
}

function mount(setup: Setup = {}) {
  const calls: string[] = [];
  const streams: ReadableStreamDefaultController<Uint8Array>[] = [];
  const fetchFn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    calls.push(`${init?.method === "POST" ? "POST " : ""}${url.pathname}${url.search}`);
    const resolving = /^\/v1\/problems\/([^/]+)\/resolve$/.exec(url.pathname);
    if (resolving !== null) {
      const found = setup.problems?.find((p) => p.id === resolving[1]);
      setup.problems = setup.problems?.filter((p) => p.id !== resolving[1]);
      return Response.json({ ...found, status: "resolved" });
    }
    switch (url.pathname) {
      case "/v1/problems": {
        const open = setup.problems ?? [];
        return Response.json({ open: open.length, problems: open });
      }
      case "/v1/health":
        return Response.json({
          contract_version: "2.0.0",
          setup_mode: false,
          chat: { refused: null },
        });
      case "/v1/events":
        return new Response(
          new ReadableStream<Uint8Array>({
            start(controller) {
              streams.push(controller);
            },
          }),
          { status: 200 },
        );
      case "/v1/service":
        return setup.service?.(url.searchParams.get("project")) ?? Response.json(service());
      case "/v1/kitchen/state":
        return Response.json({
          agents_active: 1,
          waiting_at_pass: false,
          task_blocked: false,
          stations: [],
          ...setup.kitchenState,
        });
      case "/v1/kitchen":
        return (
          setup.kitchen ??
          Response.json({
            orchestrator: { kind: "multica", url: "x", workspace: "w" },
            projects: [
              { name: "fogon", repos: [], agent_profile: "default" },
              { name: "other", repos: [], agent_profile: "default" },
            ],
            agents: [],
            runtimes: [],
          })
        );
      case "/v1/activity":
        return (
          setup.activity?.(url.searchParams.get("issue")) ??
          Response.json({
            runs: [
              run("r1"),
              run("r2", {
                status: "failed",
                activity_status: "failed",
                agent: null,
                tokens: { ...tokens, total: null },
              }),
            ],
            next_cursor: null,
          })
        );
      default:
        return error(404, "not_found");
    }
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
    initialEntries: [setup.path ?? "/service"],
  });
  render(
    <FogondProvider client={client}>
      <QueryClientProvider
        client={
          new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } })
        }
      >
        <EventStreamProvider>
          <PerspectiveCharacters>
            <RouterProvider router={router} />
          </PerspectiveCharacters>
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

const problem = (id: string, over: Obj = {}): Obj => ({
  type: "problem",
  id,
  project: "fogon",
  kind: "credential",
  summary: "GitHub token rejected by gh",
  details: null,
  run: null,
  count: 3,
  first_seen_at: "2026-12-09T09:00:00Z",
  last_seen_at: "2026-12-09T11:55:00Z",
  status: "open",
  resolved_at: null,
  ...over,
});

describe("the problems the agents reported", () => {
  it("lists them on Service with kind, summary, count and last seen, and badges the sidebar", async () => {
    mount({
      problems: [
        problem("p1"),
        problem("p2", { kind: "missing_file", summary: "no .env", count: 1 }),
      ],
    });
    const list = await screen.findByRole("list", { name: "Problems" });
    const items = within(list).getAllByRole("listitem");
    expect(items).toHaveLength(2);
    expect(items[0]?.textContent).toContain("Credential");
    expect(items[0]?.textContent).toContain("GitHub token rejected by gh");
    expect(items[0]?.textContent).toContain("reported 3 times");
    expect(items[0]?.textContent).toContain("5m ago");
    expect(items[1]?.textContent).toContain("Missing file");
    expect(items[1]?.textContent).toContain("reported once");
    const nav = screen.getByRole("navigation", { name: "Kitchen" });
    expect(within(nav).getByText(/2 open problems reported by the agents/)).toBeTruthy();
  });

  it("shows nothing when there are none", async () => {
    mount();
    await screen.findByRole("list", { name: "The rail" });
    expect(screen.queryByRole("list", { name: "Problems" })).toBeNull();
    expect(screen.queryByText(/open problem/)).toBeNull();
  });

  it("resolves one and takes it off the list", async () => {
    const { calls } = mount({ problems: [problem("p1")] });
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: /Resolve: GitHub token/ }));
    await waitFor(() => expect(calls).toContain("POST /v1/problems/p1/resolve"));
    await waitFor(() => expect(screen.queryByRole("list", { name: "Problems" })).toBeNull());
  });

  it("refreshes when a new problem is announced", async () => {
    const setup: Setup = { problems: [] };
    const { push } = mount(setup);
    await screen.findByRole("list", { name: "The rail" });
    setup.problems = [problem("p9", { summary: "disk full" })];
    await push("problem.created", { id: "p9", project: "fogon", kind: "environment" });
    expect(await screen.findByText("disk full")).toBeTruthy();
  });
});

describe("the service screen", () => {
  it("shows the rail oldest first with key, title and age", async () => {
    mount();
    const list = await screen.findByRole("list", { name: "The rail" });
    const items = within(list).getAllByRole("listitem");
    expect(items.map((li) => li.textContent)).toEqual([
      expect.stringContaining("FOGO-10"),
      expect.stringContaining("FOGO-20"),
    ]);
    expect(items[0]?.textContent).toContain("Older");
    expect(items[0]?.textContent).toContain("3h");
    expect(items[1]?.textContent).toContain("1h");
  });

  it("shows one burner per station with its state, issue and time on the burner", async () => {
    mount();
    const burners = await screen.findByRole("list", { name: "Burners" });
    const [dev, arch] = within(burners).getAllByRole("listitem");
    expect(dev?.textContent).toContain("Frontend");
    expect(dev?.textContent).toContain("Cooking");
    expect(dev?.textContent).toContain("FOGO-12");
    expect(dev?.textContent).toContain("10m");
    expect(arch?.textContent).toContain("Idle");
    expect(arch?.textContent).toContain("Nothing on the burner");
  });

  it("lets the burners fill an ultrawide's row, up to 30 rem a card, so a small brigade is not stretched thin", async () => {
    mount();
    const burners = await screen.findByRole("list", { name: "Burners" });
    const count = within(burners).getAllByRole("listitem").length;
    // `count` cards of 30 rem and the 0.75 rem gaps between them (the DOM folds the sum).
    expect(burners.style.maxWidth).toBe(`calc(${count * 30 + (count - 1) * 0.75}rem)`);
  });

  it("stands each station's character on its burner, lit by its state", async () => {
    mount();
    const burners = await screen.findByRole("list", { name: "Burners" });
    const [dev, arch] = within(burners).getAllByRole("listitem");
    // The character at 56 px, bare on the stove: big enough to read its gear and its face.
    const avatar = dev?.querySelector('[data-perspective="frontend"]');
    expect(avatar?.className).toContain("size-14");
    expect(arch?.querySelector('[data-perspective="architecture"]')).not.toBeNull();
    // Ember stays for the brand moments: no burner draws it; each draws its station's character instead.
    expect(burners.querySelector("svg[data-ember]")).toBeNull();
    expect(dev?.querySelector("svg[data-character]")?.getAttribute("data-state")).toBe("cooking");
    expect(arch?.querySelector("svg[data-character]")?.getAttribute("data-state")).toBe("idle");
    // A cooking burner burns all eight petals; an idle one is off.
    expect(dev?.querySelector("[data-burner]")?.getAttribute("data-lit")).toBe("8");
    expect(arch?.querySelector("[data-burner]")?.getAttribute("data-lit")).toBe("0");
    // The station's name wears its role's colour.
    expect(within(dev as HTMLElement).getByText("Frontend").className).toContain(
      "text-perspective-frontend",
    );
  });

  it("says how hot the kitchen is beside the title, from the kitchen state", async () => {
    mount({ kitchenState: { agents_active: 2, waiting_at_pass: true, task_blocked: false } });
    const pill = await screen.findByText("Kitchen is hot · 2 burners on");
    expect(pill.closest("[data-status-pill]")?.getAttribute("data-status")).toBe("cooking");
    cleanup();
    mount({ kitchenState: { agents_active: 0, waiting_at_pass: false, task_blocked: false } });
    expect(await screen.findByText("Kitchen is quiet")).toBeTruthy();
  });

  it("hangs the rail's tickets as paper with their repository", async () => {
    mount({
      service: () =>
        Response.json(
          service({
            rail: [
              {
                ...rail("FOGO-10", "Older", "2026-12-09T09:00:00Z"),
                repo: "https://github.com/fogondev/fogon.git",
              },
            ],
          }),
        ),
    });
    const list = await screen.findByRole("list", { name: "The rail" });
    const [older] = within(list).getAllByRole("listitem");
    expect(older?.textContent).toContain("for fogondev/fogon");
    expect(older?.textContent).toContain("fired 3h ago");
  });

  it("calls an order up under a lit lamp, the oldest order as the one primary", async () => {
    mount({
      service: () =>
        Response.json(
          service({
            pass: [
              { ...issue("FOGO-30", "Ship it"), pr_count: 2, waiting_seconds: 7200 },
              { ...issue("FOGO-31", "Then this"), pr_count: 1, waiting_seconds: 600 },
            ],
          }),
        ),
    });
    const pass = await screen.findByRole("list", { name: "The pass" });
    expect(pass.textContent).toContain("Order up!");
    // How long it has waited, as the reference says it ("Waiting 12 min"), not when it came up.
    expect(pass.textContent).toContain("2 PRs ready to taste · waiting 2h");
    expect(pass.textContent).toContain("1 PR ready to taste · waiting 10m");
    expect(pass.textContent).not.toContain(" up ");
    const [first, second] = within(pass).getAllByRole("link", {
      name: /Taste FOGO-3\d at the pass/,
    });
    expect(first?.className).toContain("bg-primary");
    expect(second?.className).not.toContain("bg-primary");
    expect(document.querySelector("[data-pass-lamp]")?.getAttribute("data-lit")).toBe("true");
    // The first order's bell rings; the next waits its turn.
    const bells = pass.querySelectorAll("[data-ringing]");
    expect([...bells].map((bell) => bell.getAttribute("data-ringing"))).toEqual(["true", "false"]);
  });

  it("turns the lamp off when nothing is at the pass", async () => {
    mount({ service: () => Response.json(service({ pass: [] })) });
    await screen.findByText("Nothing is waiting at the pass");
    expect(document.querySelector("[data-pass-lamp]")?.getAttribute("data-lit")).toBe("false");
  });

  it("offers the chat of the agent in the header, the filtered project's when one is picked", async () => {
    mount({ path: "/service?project=other" });
    const talk = await screen.findByRole("link", { name: "Talk to the agent" });
    expect(talk.getAttribute("href")).toBe("/chat/other");
  });

  it("shows the pass with the PR count and the waiting time, linking to the pass", async () => {
    mount();
    const pass = await screen.findByRole("list", { name: "The pass" });
    expect(pass.textContent).toContain("FOGO-30");
    expect(pass.textContent).toContain("2 PRs");
    expect(pass.textContent).toContain("2h");
    expect(
      within(pass)
        .getByRole("link", { name: /FOGO-30/ })
        .getAttribute("href"),
    ).toBe("/pass/FOGO-30");
  });

  it("shows today's counts", async () => {
    mount();
    const today = await screen.findByRole("group", { name: "Today" });
    expect(today.textContent).toContain("3");
    expect(today.textContent).toContain("Served");
    expect(today.textContent).toContain("Burned");
  });

  it("shows empty states when the board has nothing", async () => {
    mount({
      service: () =>
        Response.json(
          service({
            rail: [],
            burners: [],
            pass: [],
            today: { served: 0, burned: 0 },
          }),
        ),
    });
    expect(await screen.findByText("Nothing is waiting in the rail")).toBeTruthy();
    expect(screen.getByText("Nothing is waiting at the pass")).toBeTruthy();
  });

  it("filters by project with /v1/service?project=", async () => {
    const user = userEvent.setup();
    const { calls } = mount();
    await screen.findByRole("list", { name: "The rail" });
    expect(calls).toContain("/v1/service");
    await user.click(await screen.findByRole("radio", { name: "other" }));
    await waitFor(() => expect(calls).toContain("/v1/service?project=other"));
  });

  it("shows the issue detail with its runs when an issue is selected", async () => {
    const user = userEvent.setup();
    const { calls } = mount();
    const rail = await screen.findByRole("list", { name: "The rail" });
    await user.click(within(rail).getByRole("button", { name: /FOGO-10/ }));
    const detail = await screen.findByRole("region", { name: "FOGO-10" });
    await waitFor(() => expect(calls).toContain("/v1/activity?issue=FOGO-10&limit=50"));
    // The ticket's log: each run is a station's turn, how it went, how long and how many tokens.
    const runs = await within(detail).findByRole("list", { name: "Runs" });
    const [first, second] = within(runs).getAllByRole("listitem");
    expect(first?.textContent).toContain("Frontend");
    expect(first?.textContent).toContain("Done");
    expect(first?.textContent).toContain("5m · 1.2k tokens");
    expect(second?.textContent).toContain("Failed");
    expect(second?.textContent).toContain("No station");
    expect(second?.textContent).not.toContain("tokens");
    // SV-8: a run no station took wears a neutral mark, not a character.
    expect(second?.querySelector("svg[data-character]")).toBeNull();
    expect(second?.querySelector("[data-unattributed]")).not.toBeNull();
    // Not at the pass yet: nothing to decide there.
    expect(within(detail).queryByRole("link", { name: "Open the pass" })).toBeNull();
    expect(within(detail).getByRole("link", { name: "Ask in the chat" }).getAttribute("href")).toBe(
      "/chat/fogon",
    );
  });

  it("heads the detail with the ticket's paper: key, title, how long it has hung and where it goes", async () => {
    const user = userEvent.setup();
    windowOf(1440);
    mount();
    const rail = await screen.findByRole("list", { name: "The rail" });
    await user.click(within(rail).getByRole("button", { name: /FOGO-10/ }));
    const detail = await screen.findByRole("region", { name: "FOGO-10" });
    // The heading says the key and the title once; the paper draws them, hidden from screen readers.
    expect(within(detail).getByRole("heading", { level: 2, name: "FOGO-10 Older" })).toBeTruthy();
    const paper = detail.querySelector("[data-ticket-paper]") as HTMLElement;
    expect(paper.textContent).toContain("FOGO-10");
    expect(paper.textContent).toContain("Older");
    expect(paper.textContent).toContain("fired");
    expect(paper.textContent).toContain("for fogondev/fogon");
    // The bar says the issue's status in words; it hangs on the rail, waiting for a burner.
    expect(within(detail).getByText("To do")).toBeTruthy();
    expect(within(detail).getByRole("heading", { name: "On the rail" })).toBeTruthy();
  });

  it("stands the station that holds the issue on its stove in the detail, with its state", async () => {
    windowOf(1440);
    mount({ path: "/service?issue=FOGO-12" });
    const detail = await screen.findByRole("region", { name: "FOGO-12" });
    const heading = await within(detail).findByRole("heading", { name: "On the burner" });
    const section = heading.closest("section") as HTMLElement;
    expect(section.querySelector('[data-burner][data-burner-state="cooking"]')).not.toBeNull();
    expect(within(section).getByText("Frontend").className).toContain("text-perspective-frontend");
    expect(within(section).getByText("Cooking")).toBeTruthy();
    expect((detail.querySelector("[data-ticket-paper]") as HTMLElement).textContent).toContain(
      "lit",
    );
  });

  it("offers the pass in the detail only for an issue that is at the pass", async () => {
    const user = userEvent.setup();
    mount();
    const atPass = await screen.findByRole("list", { name: "The pass" });
    await user.click(within(atPass).getByRole("button", { name: /FOGO-30/ }));
    const detail = await screen.findByRole("region", { name: "FOGO-30" });
    expect(within(detail).getByRole("link", { name: "Open the pass" }).getAttribute("href")).toBe(
      "/pass/FOGO-30",
    );
  });

  it("keeps the detail beside the board on a wide window and marks the selected row", async () => {
    const user = userEvent.setup();
    windowOf(1440);
    mount();
    const rail = await screen.findByRole("list", { name: "The rail" });
    await user.click(within(rail).getByRole("button", { name: /FOGO-10/ }));
    const detail = await screen.findByRole("region", { name: "FOGO-10" });
    // A panel beside the board, not a dialog over it: the board stays usable.
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(detail.closest("main")).toBeNull();
    expect(
      within(rail)
        .getByRole("button", { name: /FOGO-10/ })
        .getAttribute("aria-current"),
    ).toBe("true");
    expect(
      within(rail)
        .getByRole("button", { name: /FOGO-20/ })
        .getAttribute("aria-current"),
    ).toBe(null);
    // Picking another row swaps the detail.
    await user.click(within(rail).getByRole("button", { name: /FOGO-20/ }));
    expect(await screen.findByRole("region", { name: "FOGO-20" })).toBeTruthy();
    expect(screen.queryByRole("region", { name: "FOGO-10" })).toBeNull();
  });

  it("closes the side panel with Esc and gives the focus back to its row", async () => {
    const user = userEvent.setup();
    windowOf(1440);
    const { router } = mount();
    const rail = await screen.findByRole("list", { name: "The rail" });
    await user.click(within(rail).getByRole("button", { name: /FOGO-10/ }));
    const detail = await screen.findByRole("region", { name: "FOGO-10" });
    within(detail).getByRole("button", { name: "Close" }).focus();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("region", { name: "FOGO-10" })).toBeNull());
    expect(router.state.location.search).toBe("");
    expect(document.activeElement).toBe(within(rail).getByRole("button", { name: /FOGO-10/ }));
  });

  it("closes the side panel with its close button", async () => {
    const user = userEvent.setup();
    windowOf(1440);
    mount({ path: "/service?issue=FOGO-12" });
    const detail = await screen.findByRole("region", { name: "FOGO-12" });
    await user.click(within(detail).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "FOGO-12" })).toBeNull());
  });

  it("shows the detail as a sheet over the board on a narrow window, closed by Esc", async () => {
    const user = userEvent.setup();
    windowOf(820);
    const { router } = mount();
    const burners = await screen.findByRole("list", { name: "Burners" });
    await user.click(within(burners).getByRole("button", { name: /FOGO-12/ }));
    const sheet = await screen.findByRole("dialog");
    expect(sheet.textContent).toContain("FOGO-12");
    expect(within(sheet).getByRole("region", { name: "FOGO-12" })).toBeTruthy();
    // SV-9: the paper, the stove and the runs share one width (the ticket's), centred in the full-width sheet.
    const ticket = (sheet.querySelector("[data-ticket-paper]") as HTMLElement)
      .parentElement as HTMLElement;
    expect(ticket.className).toContain("max-w-md");
    expect(ticket.className).toContain("mx-auto");
    expect(within(sheet).getByRole("link", { name: "Ask in the chat" })).toBeTruthy();
    // The sheet holds the focus while it is open.
    await waitFor(() => expect(sheet.contains(document.activeElement)).toBe(true));
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(router.state.location.search).toBe("");
    await waitFor(() =>
      expect(document.activeElement).toBe(within(burners).getByRole("button", { name: /FOGO-12/ })),
    );
  });

  it("sorts the idle stations last", async () => {
    mount({
      service: () =>
        Response.json(
          service({
            burners: [
              {
                agent: "architecture",
                project: "fogon",
                state: "idle",
                issue: null,
                on_burner_seconds: null,
              },
              {
                agent: "frontend",
                project: "fogon",
                state: "cooking",
                issue: issue("FOGO-12", "Waitlist", { status: "in_dev" }),
                on_burner_seconds: 600,
              },
            ],
          }),
        ),
    });
    const burners = await screen.findByRole("list", { name: "Burners" });
    const names = within(burners)
      .getAllByRole("listitem")
      .map((li) => li.textContent);
    expect(names[0]).toContain("Frontend");
    expect(names[1]).toContain("Architecture");
  });

  it("shows no PR count at the pass when no pull request is linked", async () => {
    mount({
      service: () =>
        Response.json(
          service({
            pass: [
              {
                ...issue("FOGO-30", "Ship it", { status: "ready_for_human" }),
                pr_count: 0,
                waiting_seconds: 7200,
              },
            ],
          }),
        ),
    });
    const pass = await screen.findByRole("list", { name: "The pass" });
    expect(pass.textContent).not.toContain("PR");
  });

  it("picks the project from a select when there are many", async () => {
    mount({
      kitchen: Response.json({
        orchestrator: { kind: "multica", url: "x", workspace: "w" },
        projects: ["fogon", "one", "two", "three"].map((name) => ({
          name,
          repos: [],
          agent_profile: "default",
        })),
        agents: [],
        runtimes: [],
      }),
    });
    const select = await screen.findByRole("combobox", { name: "Project" });
    expect(select.textContent).toContain("All projects");
    expect(screen.queryByRole("radio", { name: "fogon" })).toBeNull();
  });

  it("opens the detail of the issue in the URL", async () => {
    mount({ path: "/service?issue=FOGO-12" });
    expect(await screen.findByRole("region", { name: "FOGO-12" })).toBeTruthy();
  });

  it("says when an issue has no runs", async () => {
    mount({
      path: "/service?issue=FOGO-12",
      activity: () => Response.json({ runs: [], next_cursor: null }),
    });
    expect(await screen.findByText("No runs yet")).toBeTruthy();
  });

  it("updates from a station event without a poll", async () => {
    let n = 0;
    const { calls, push } = mount({
      service: () =>
        Response.json(
          n++ === 0
            ? service()
            : service({ rail: [rail("FOGO-99", "Brand new", "2026-12-09T11:30:00Z")] }),
        ),
    });
    await screen.findByText("Older");
    const before = calls.filter((c) => c.startsWith("/v1/service")).length;
    await push("issue.status_changed", { issue: issue("FOGO-99", "Brand new") });
    expect(await screen.findByText("Brand new")).toBeTruthy();
    expect(calls.filter((c) => c.startsWith("/v1/service")).length).toBe(before + 1);
  });

  it("marks the burner whose state just changed, and only that one", async () => {
    let n = 0;
    const architect = (state: string) => ({
      agent: "architecture",
      project: "fogon",
      state,
      issue: null,
      on_burner_seconds: null,
    });
    const { push } = mount({
      service: () => {
        const base = service() as { burners: Obj[] };
        const [developer] = base.burners;
        return Response.json(
          service({ burners: [developer, architect(n++ === 0 ? "idle" : "blocked")] }),
        );
      },
    });
    const burners = await screen.findByRole("list", { name: "Burners" });
    const row = (name: string) => within(burners).getByText(name).closest("li") as HTMLElement;
    expect(row("Architecture").hasAttribute("data-changed")).toBe(false);
    await push("station.changed", { agent: "architecture" });
    await waitFor(() => expect(row("Architecture").getAttribute("data-changed")).toBe("1"));
    expect(row("Frontend").hasAttribute("data-changed")).toBe(false);
  });

  it("walks a ticket from the rail onto a burner and up to the pass, moving only what moved", async () => {
    let n = 0;
    const { push } = mount({
      service: () => {
        const first = n++ === 0;
        const base = service() as { burners: Obj[]; pass: Obj[] };
        const [developer, architect] = base.burners;
        // Then: the architect takes FOGO-10 off the rail, and FOGO-12 goes up to the pass.
        return Response.json(
          first
            ? base
            : service({
                rail: [rail("FOGO-20", "Newer", "2026-12-09T11:00:00Z")],
                burners: [
                  developer,
                  {
                    ...architect,
                    state: "cooking",
                    issue: issue("FOGO-10", "Older"),
                    on_burner_seconds: 5,
                  },
                ],
                pass: [
                  ...base.pass,
                  {
                    ...issue("FOGO-12", "Waitlist", { status: "ready_for_human" }),
                    pr_count: 1,
                    waiting_seconds: 1,
                  },
                ],
              }),
        );
      },
    });
    const burners = await screen.findByRole("list", { name: "Burners" });
    // A board loads still: nothing lands, nothing rises.
    expect(burners.querySelector("[data-landing]")).toBeNull();
    expect(document.querySelector(".fogon-rise-up, .fogon-hang")).toBeNull();
    await push("issue.status_changed", { issue: issue("FOGO-10", "Older") });
    const card = await waitFor(() => {
      const landed = burners.querySelector<HTMLElement>("[data-landing]");
      expect(landed).not.toBeNull();
      return landed as HTMLElement;
    });
    expect(card.dataset.landing).toBe("FOGO-10");
    expect(within(card).getByText("Architecture")).toBeTruthy();
    // The developer kept its ticket: its burner does not move.
    expect(burners.querySelectorAll("[data-landing]")).toHaveLength(1);
    const pass = screen.getByRole("list", { name: "The pass" });
    const risen = [...pass.querySelectorAll(".fogon-rise-up")].map((el) => el.textContent);
    expect(risen).toHaveLength(1);
    expect(risen[0]).toContain("FOGO-12");
  });

  it("renders agent text as text, not markup", async () => {
    mount({
      service: () =>
        Response.json(service({ rail: [rail("FOGO-1", "<img src=x onerror=alert(1)>", NOW)] })),
    });
    expect(await screen.findByText("<img src=x onerror=alert(1)>")).toBeTruthy();
    expect(document.querySelector("img")).toBeNull();
  });

  it("explains setup_required, not_allowed and a daemon failure", async () => {
    mount({ service: () => error(409, "setup_required") });
    expect(await screen.findByText("Fogón is not set up yet")).toBeTruthy();
    cleanup();
    mount({ service: () => error(403, "not_allowed") });
    expect(await screen.findByText("The service board is not available")).toBeTruthy();
    cleanup();
    mount({ service: () => error(502, "orchestrator_unavailable") });
    expect(await screen.findByText("Multica did not answer")).toBeTruthy();
    cleanup();
    mount({ service: () => error(500, "internal") });
    expect(await screen.findByText("The service board failed")).toBeTruthy();
  });

  it("explains a failure loading the runs of an issue", async () => {
    mount({ path: "/service?issue=FOGO-12", activity: () => error(500, "internal") });
    expect(await screen.findByText("The runs failed to load")).toBeTruthy();
  });
});
