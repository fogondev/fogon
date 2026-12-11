// @vitest-environment jsdom

import { createClient, MAX_ACTION_LINES } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";
import { BrigadeCharacters } from "../../app/characters.tsx";
import { FogondProvider } from "../../app/connection.tsx";
import { EventStreamProvider } from "../../app/events.tsx";
import { appRoutes } from "../../app/routes.tsx";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const enc = new TextEncoder();
type Obj = Record<string, unknown>;

const error = (status: number, code: string) =>
  Response.json({ error: { code, message: "x" } }, { status });

const action = (seq: number, text = `step ${seq}`): Obj => ({
  seq,
  at: `2026-12-09T12:${String(seq % 60).padStart(2, "0")}:00Z`,
  text,
  failed: false,
});

const issue = (key: string, title: string | null = "Add the waitlist"): Obj => ({
  key,
  title,
  project: "fogon",
  status: "in_progress",
});

function card(agent: string, role: string, over: Obj = {}): Obj {
  return {
    agent,
    role,
    state: "idle",
    issue: null,
    branch: null,
    last_actions: [],
    ...over,
  };
}

const STATIONS = [
  card("chief-of-staff", "chief-of-staff", { state: "listening" }),
  card("developer", "developer", {
    state: "cooking",
    issue: issue("FOGO-7"),
    branch: "fogon/FOGO-7",
    last_actions: [action(1), action(2), action(3)],
  }),
  card("qa", "qa", { state: "waiting_on_you", issue: issue("FOGO-8", null) }),
  card("ci-gate", "devops"),
];

interface Setup {
  line?: Response | (() => Response);
  actions?: Response | ((path: string) => Response);
}

function mount(path: string, setup: Setup = {}) {
  const calls: string[] = [];
  const streams: ReadableStreamDefaultController<Uint8Array>[] = [];
  const fetchFn = vi.fn(async (input: RequestInfo | URL) => {
    const url = new URL(String(input));
    calls.push(url.pathname + url.search);
    if (url.pathname === "/v1/health") {
      return Response.json({ contract_version: "1.4.0", setup_mode: false });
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
    if (url.pathname === "/v1/line") {
      const line = setup.line;
      return typeof line === "function" ? line() : (line ?? Response.json({ stations: STATIONS }));
    }
    if (url.pathname.startsWith("/v1/line/") && url.pathname.endsWith("/actions")) {
      const actions = setup.actions;
      return typeof actions === "function"
        ? actions(url.pathname)
        : (actions ??
            Response.json({
              agent: "developer",
              run: "run-1",
              issue: "FOGO-7 Add the waitlist",
              actions: [action(1), action(2), action(3), action(4)],
              files_touched: ["src/main.rs", "docs/a b.md"],
            }));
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
  const router = createMemoryRouter(appRoutes({ gallery: false }), { initialEntries: [path] });
  render(
    <FogondProvider client={client}>
      <QueryClientProvider
        client={
          new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } })
        }
      >
        <EventStreamProvider>
          <BrigadeCharacters>
            <RouterProvider router={router} />
          </BrigadeCharacters>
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

describe("the line board", () => {
  it("shows one station per agent with role, state, issue, branch and the last actions", async () => {
    mount("/line");
    const stations = await screen.findAllByRole("listitem", { name: /station$/ });
    expect(stations).toHaveLength(4);
    const dev = screen.getByRole("listitem", { name: "developer station" });
    expect(within(dev).getByText("Developer")).toBeTruthy();
    expect(within(dev).getByText("Cooking")).toBeTruthy();
    expect(within(dev).getByText("FOGO-7")).toBeTruthy();
    expect(within(dev).getByText("Add the waitlist")).toBeTruthy();
    expect(within(dev).getByText("fogon/FOGO-7")).toBeTruthy();
    expect(within(dev).getAllByText(/^step \d$/)).toHaveLength(3);
    const qa = screen.getByRole("listitem", { name: "qa station" });
    expect(within(qa).getByText("Waiting on you")).toBeTruthy();
    const idle = screen.getByRole("listitem", { name: "ci-gate station" });
    expect(within(idle).getByText("Idle")).toBeTruthy();
    expect(within(idle).getByText("Nothing on this station")).toBeTruthy();
  });

  it("leads each station's panel with its role's character at 40 px, not Ember", async () => {
    mount("/line");
    const dev = await screen.findByRole("listitem", { name: "developer station" });
    expect(dev.querySelector('span[data-station="developer"]')?.className).toContain("size-10");
    expect(dev.querySelector("svg[data-character]")?.getAttribute("width")).toBe("40");
    expect(dev.querySelector("svg[data-ember]")).toBeNull();
  });

  it("prints a station's last actions in the well, with a cursor only while it cooks", async () => {
    mount("/line");
    const dev = await screen.findByRole("listitem", { name: "developer station" });
    const tail = within(dev).getByRole("list", { name: "Last actions of developer" });
    expect(
      within(tail)
        .getAllByRole("listitem")
        .map((li) => li.textContent),
    ).toEqual(["›step 1", "›step 2", "›step 3"]);
    expect(tail.querySelector("[data-cursor]")).not.toBeNull();
    const qa = screen.getByRole("listitem", { name: "qa station" });
    expect(within(qa).getByText("No actions yet")).toBeTruthy();
  });

  it("says what is cooking in a live pill beside the title", async () => {
    mount("/line");
    const pill = (await screen.findByText("1 cooking · 1 waiting on you")).closest(
      "[data-status-pill]",
    );
    expect(pill?.getAttribute("data-status")).toBe("cooking");
  });

  it("shows each station's state on its character: cooking, waiting, resting while it listens", async () => {
    mount("/line");
    const character = async (agent: string) =>
      (await screen.findByRole("listitem", { name: `${agent} station` })).querySelector(
        "svg[data-character]",
      );
    expect((await character("developer"))?.getAttribute("data-state")).toBe("cooking");
    expect((await character("qa"))?.getAttribute("data-state")).toBe("waiting");
    expect((await character("chief-of-staff"))?.getAttribute("data-state")).toBe("resting");
    // The CI gate is told apart by its agent name: fogond reports its role as devops.
    const gate = await character("ci-gate");
    expect(gate?.getAttribute("data-role")).toBe("ci-gate");
    expect(gate?.getAttribute("data-state")).toBe("idle");
  });

  it("appends a station.action to the card, keeping 3, without asking again", async () => {
    const { calls, push } = mount("/line");
    await screen.findByText("step 3");
    await push("station.action", { agent: "developer", run: "run-1", line: action(4) });
    const dev = screen.getByRole("listitem", { name: "developer station" });
    await waitFor(() => expect(within(dev).getByText("step 4")).toBeTruthy());
    expect(within(dev).queryByText("step 1")).toBeNull();
    expect(within(dev).getAllByText(/^step \d$/)).toHaveLength(3);
    expect(calls.filter((c) => c === "/v1/line")).toHaveLength(1);
  });

  it("refetches the board when a station changes state", async () => {
    let fetched = 0;
    const { push } = mount("/line", {
      line: () => {
        fetched += 1;
        return Response.json({
          stations: fetched === 1 ? STATIONS : [card("developer", "developer", { state: "idle" })],
        });
      },
    });
    await screen.findByText("Cooking");
    await push("station.changed", { agent: "developer", from: "cooking", to: "idle" });
    await waitFor(() => expect(screen.queryByText("Cooking")).toBeNull());
    expect(fetched).toBe(2);
    // The station that changed says so with a short fill.
    const developer = screen.getByRole("listitem", { name: "developer station" });
    expect(developer.getAttribute("data-changed")).toBe("1");
  });

  it("leads with what needs a look: cooking, then waiting, then the quiet stations", async () => {
    mount("/line");
    const stations = await screen.findAllByRole("listitem", { name: /station$/ });
    expect(stations.map((station) => station.getAttribute("aria-label"))).toEqual([
      "developer station",
      "qa station",
      // The daemon's order among stations in the same state stays.
      "chief-of-staff station",
      "ci-gate station",
    ]);
  });

  it("opens a station's detail from its card, with its state and its issue's title in the header", async () => {
    const user = userEvent.setup();
    mount("/line", {
      actions: () =>
        Response.json({
          agent: "developer",
          run: "run-1",
          issue: "FOGO-7",
          actions: [action(1)],
          files_touched: [],
        }),
    });
    await user.click(await screen.findByRole("link", { name: "Developer" }));
    const header = screen.getByRole("banner");
    // What the board already knows: the station's state and the issue's title, nothing asked again.
    expect(await within(header).findByText("Cooking")).toBeTruthy();
    const issue = within(header).getByRole("link", { name: "FOGO-7 Add the waitlist" });
    expect(issue.getAttribute("href")).toBe("/service?issue=FOGO-7");
  });

  it("opens a station's detail from its card", async () => {
    const user = userEvent.setup();
    const { router } = mount("/line");
    await user.click(await screen.findByRole("link", { name: "Developer" }));
    expect(router.state.location.pathname).toBe("/line/developer");
    await screen.findByText("step 4");
  });

  it("names a station, with its role only when the name does not say it", async () => {
    mount("/line");
    const gate = await screen.findByRole("listitem", { name: "ci-gate station" });
    expect(within(gate).getByText("CI gate")).toBeTruthy();
    expect(within(gate).getByText("DevOps")).toBeTruthy();
    const dev = screen.getByRole("listitem", { name: "developer station" });
    expect(within(dev).getAllByText(/^developer$/i)).toHaveLength(1);
  });

  it("shows the state of a listening station in its own word", async () => {
    mount("/line");
    const chief = await screen.findByRole("listitem", { name: "chief-of-staff station" });
    expect(within(chief).getByText("Listening")).toBeTruthy();
  });

  it("shows what an action acted on in mono, apart from its verb", async () => {
    mount("/line", {
      line: Response.json({
        stations: [
          card("developer", "developer", {
            state: "cooking",
            last_actions: [action(1, "Edited apps/site/Hero.astro"), action(2, "Ran pnpm")],
          }),
        ],
      }),
    });
    const path = await screen.findByText("apps/site/Hero.astro");
    expect(path.tagName).toBe("CODE");
    expect(screen.getByText("Edited")).toBeTruthy();
    expect(screen.getByText("pnpm").tagName).toBe("CODE");
  });

  it("sums up what is cooking and what waits on you in the header", async () => {
    mount("/line");
    expect(await screen.findByText("1 cooking · 1 waiting on you")).toBeTruthy();
  });

  it("says when nothing is cooking", async () => {
    mount("/line", { line: Response.json({ stations: [card("developer", "developer")] }) });
    expect(await screen.findByText("Nothing cooking")).toBeTruthy();
  });

  it("says so when the daemon returns no stations", async () => {
    mount("/line", { line: Response.json({ stations: [] }) });
    expect(await screen.findByText("No stations yet")).toBeTruthy();
  });

  it.each([
    ["setup_required", 409, "Fogón is not set up yet"],
    ["orchestrator_unavailable", 502, "Multica did not answer"],
    ["internal", 500, "The line failed"],
  ])("explains a %s error", async (code, status, title) => {
    mount("/line", { line: error(status, code) });
    expect(await screen.findByText(title)).toBeTruthy();
  });

  it("renders agent text as inert text", async () => {
    mount("/line", {
      line: Response.json({
        stations: [
          card("developer", "developer", {
            state: "cooking",
            issue: issue("FOGO-7", "<img src=x onerror=alert(1)>"),
            last_actions: [action(1, "[click](javascript:alert(1)) <script>x</script>")],
          }),
        ],
      }),
    });
    await screen.findByText("<img src=x onerror=alert(1)>");
    expect(document.querySelector("img")).toBeNull();
    expect(document.querySelector("script")).toBeNull();
    expect(document.querySelector('a[href^="javascript"]')).toBeNull();
  });
});

describe("a station's detail", () => {
  it("asks for the agent's actions and lists them with the files touched", async () => {
    const { calls } = mount("/line/developer");
    await screen.findByText("step 4");
    expect(calls).toContain("/v1/line/developer/actions");
    expect(screen.getAllByText(/^step \d$/)).toHaveLength(4);
    const file = screen.getByText("docs/a b.md");
    expect(file.tagName).toBe("CODE");
    expect(screen.getByText("src/main.rs")).toBeTruthy();
    expect(screen.getByText("FOGO-7 Add the waitlist")).toBeTruthy();
  });

  it("watches the station at full width, as the Watching panel does", async () => {
    const user = userEvent.setup();
    mount("/line");
    await user.click(await screen.findByRole("link", { name: "Developer" }));
    const header = screen.getByRole("banner");
    // The character at the portrait size, wearing the state; the name in its role's colour.
    await within(header).findByText("Cooking");
    const portrait = header.querySelector('[data-station="developer"]') as HTMLElement;
    expect(portrait.className).toContain("size-26");
    const heading = within(header).getByRole("heading", { level: 1, name: "Developer" });
    expect(heading.querySelector(".text-role-developer")).not.toBeNull();
    // The whole log numbered in the well, the cursor after the last line while it cooks.
    const log = await screen.findByRole("list", { name: "Log of developer" });
    const items = within(log).getAllByRole("listitem");
    expect(items[0]?.textContent?.startsWith("01")).toBe(true);
    expect(items.at(-1)?.querySelector("[data-cursor]")).not.toBeNull();
    // Read-only: the one way to change something is the Chief of Staff.
    expect(screen.getByRole("link", { name: "Ask the Chief of Staff about this" })).toBeTruthy();
  });

  it("is a page about one station: held at the focus measure, centred, the bar on its edge", async () => {
    mount("/line/developer");
    await screen.findByText("step 4");
    expect(screen.getByRole("main").dataset.pageWidth).toBe("focus");
  });

  it("titles the page with the station and leads back to the line", async () => {
    const user = userEvent.setup();
    const { router } = mount("/line/developer");
    expect(screen.getByRole("heading", { level: 1, name: "Developer" })).toBeTruthy();
    const trail = screen.getByRole("navigation", { name: "Breadcrumb" });
    await user.click(within(trail).getByRole("link", { name: "The line" }));
    expect(router.state.location.pathname).toBe("/line");
  });

  it("links the run's issue to the service", async () => {
    mount("/line/developer", {
      actions: Response.json({
        agent: "developer",
        run: "run-1",
        issue: "FOGO-7",
        actions: [action(1)],
        files_touched: [],
      }),
    });
    const link = await screen.findByRole("link", { name: "FOGO-7" });
    expect(link.getAttribute("href")).toBe("/service?issue=FOGO-7");
  });

  it("shows each action's object in mono and counts the edits of each file touched", async () => {
    mount("/line/developer", {
      actions: Response.json({
        agent: "developer",
        run: "run-1",
        issue: null,
        actions: [
          action(1, "Read src/main.rs"),
          action(2, "Edited src/main.rs"),
          action(3, "Edited src/main.rs"),
          action(4, "Wrote docs/a.md"),
        ],
        files_touched: ["src/main.rs", "docs/a.md"],
      }),
    });
    const log = await screen.findByRole("region", { name: /^Actions/ });
    // The whole log, numbered in the well as the Watching panel prints it: the verb, then its object in mono.
    const lines = await within(log).findByRole("list", { name: "Log of developer" });
    const items = within(lines).getAllByRole("listitem");
    expect(items.map((li) => li.querySelector("code")?.parentElement?.textContent)).toEqual([
      "Read src/main.rs",
      "Edited src/main.rs",
      "Edited src/main.rs",
      "Wrote docs/a.md",
    ]);
    // The page has room for when each line happened, at its end.
    expect(items.every((li) => li.querySelector("time") !== null)).toBe(true);
    expect(
      within(log)
        .getAllByText("src/main.rs")
        .every((node) => node.tagName === "CODE"),
    ).toBe(true);
    expect(within(log).getByText("docs/a.md").tagName).toBe("CODE");
    const files = screen.getByRole("list", { name: "Files touched" });
    const rows = within(files).getAllByRole("listitem");
    expect(rows.map((row) => row.textContent)).toEqual(["src/main.rs2 edits", "docs/a.md1 edit"]);
  });

  it("appends a station.action of the open run, once per seq", async () => {
    const { push, calls } = mount("/line/developer");
    await screen.findByText("step 4");
    await push("station.action", { agent: "developer", run: "run-1", line: action(5) });
    await screen.findByText("step 5");
    await push("station.action", { agent: "developer", run: "run-1", line: action(5) });
    expect(screen.getAllByText("step 5")).toHaveLength(1);
    expect(calls.filter((c) => c.startsWith("/v1/line/developer/actions"))).toHaveLength(1);
  });

  it("keeps the newest 2,000 actions and says so", async () => {
    const full = Array.from({ length: MAX_ACTION_LINES }, (_, i) => action(i + 1));
    const { push } = mount("/line/developer", {
      actions: Response.json({
        agent: "developer",
        run: "run-1",
        issue: null,
        actions: full,
        files_touched: [],
      }),
    });
    await screen.findByText("step 2000");
    await push("station.action", {
      agent: "developer",
      run: "run-1",
      line: action(MAX_ACTION_LINES + 1),
    });
    await screen.findByText("step 2001");
    expect(screen.queryByText("step 1")).toBeNull();
    expect(screen.getByText("Showing the newest 2,000 actions")).toBeTruthy();
    expect(screen.getAllByText(/^step \d+$/)).toHaveLength(MAX_ACTION_LINES);
  });

  it("explains a station that has not run yet", async () => {
    mount("/line/developer", {
      actions: Response.json({
        agent: "developer",
        run: null,
        issue: null,
        actions: [],
        files_touched: [],
      }),
    });
    expect(await screen.findByText("No run to show yet")).toBeTruthy();
  });

  it("explains an agent the factory does not have", async () => {
    mount("/line/ghost", { actions: error(404, "not_found") });
    expect(await screen.findByText("Fogón does not know this station")).toBeTruthy();
  });

  it("explains an unavailable orchestrator and retries on request", async () => {
    const user = userEvent.setup();
    let hits = 0;
    mount("/line/developer", {
      actions: () => {
        hits += 1;
        return hits === 1
          ? error(502, "orchestrator_unavailable")
          : Response.json({
              agent: "developer",
              run: "run-1",
              issue: null,
              actions: [action(1)],
              files_touched: [],
            });
      },
    });
    await screen.findByText("Multica did not answer");
    await user.click(screen.getByRole("button", { name: "Try again" }));
    await screen.findByText("step 1");
  });

  it("renders action text and paths as inert text", async () => {
    mount("/line/developer", {
      actions: Response.json({
        agent: "developer",
        run: "run-1",
        issue: "<b>x</b>",
        actions: [action(1, "<img src=x onerror=alert(1)> [a](javascript:alert(1))")],
        files_touched: ["<script>y</script>"],
      }),
    });
    await screen.findByText("<script>y</script>");
    expect(document.querySelector("img, script, b")).toBeNull();
    expect(document.querySelector('a[href^="javascript"]')).toBeNull();
  });
});

describe("the Watching panel", () => {
  const saved = window.matchMedia;
  afterEach(() => {
    window.matchMedia = saved;
  });

  /** A window `width` px wide: `matchMedia` answers `min-width` and `max-width` queries from it. */
  function windowOf(width: number) {
    window.matchMedia = ((query: string) => {
      const min = /min-width:\s*([\d.]+)px/.exec(query);
      const max = /max-width:\s*([\d.]+)px/.exec(query);
      return {
        matches:
          (min === null || width >= Number(min[1])) && (max === null || width <= Number(max[1])),
        media: query,
        addEventListener: () => {},
        removeEventListener: () => {},
      };
    }) as unknown as typeof window.matchMedia;
  }

  it("watches the station that needs a look first beside the board on a wide window", async () => {
    windowOf(1440);
    const { calls } = mount("/line");
    const aside = await screen.findByRole("complementary", { name: "Watching" });
    expect(within(aside).getByRole("link", { name: "Developer" }).getAttribute("href")).toBe(
      "/line/developer",
    );
    const log = await within(aside).findByRole("list", { name: "Log of developer" });
    expect(within(log).getAllByRole("listitem")).toHaveLength(4);
    expect(within(log).getAllByRole("listitem")[0]?.textContent).toBe("01step 1");
    expect(log.querySelector("[data-cursor]")).not.toBeNull();
    expect(
      within(aside).getByRole("list", { name: "Files touched beside the line" }).textContent,
    ).toContain("src/main.rs");
    expect(calls).toContain("/v1/line/developer/actions");
    expect(
      screen.getByRole("listitem", { name: "developer station" }).getAttribute("data-watched"),
    ).toBe("true");
  });

  it("watches another station from its card, keeping the board", async () => {
    windowOf(1440);
    const user = userEvent.setup();
    const { router, calls } = mount("/line");
    const qa = await screen.findByRole("listitem", { name: "qa station" });
    // The card is the way to watch it: no second, smaller "Watch" control beside its link.
    expect(within(qa).queryByRole("button", { name: /^Watch / })).toBeNull();
    await user.click(within(qa).getByRole("link", { name: "QA" }));
    expect(router.state.location.pathname).toBe("/line");
    expect(router.state.location.search).toBe("?watch=qa");
    const aside = await screen.findByRole("complementary", { name: "Watching" });
    expect(within(aside).getByRole("link", { name: "QA" })).toBeTruthy();
    await waitFor(() => expect(calls).toContain("/v1/line/qa/actions"));
    expect(screen.getByRole("listitem", { name: "qa station" }).getAttribute("data-watched")).toBe(
      "true",
    );
  });

  it("keeps the station's whole log one click away, from the Watching title", async () => {
    windowOf(1440);
    const user = userEvent.setup();
    const { router } = mount("/line?watch=qa");
    const aside = await screen.findByRole("complementary", { name: "Watching" });
    await user.click(within(aside).getByRole("link", { name: "QA" }));
    expect(router.state.location.pathname).toBe("/line/qa");
  });

  it("is not there on a narrow window: a station opens its own page", async () => {
    windowOf(820);
    const { calls } = mount("/line");
    const dev = await screen.findByRole("listitem", { name: "developer station" });
    expect(within(dev).getByRole("link", { name: "Developer" }).getAttribute("href")).toBe(
      "/line/developer",
    );
    expect(screen.queryByRole("complementary", { name: "Watching" })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Watch / })).toBeNull();
    expect(calls).not.toContain("/v1/line/developer/actions");
  });
});
