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

// The themed select (Radix) asks the DOM for what jsdom lacks.
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.setPointerCapture ??= () => {};
Element.prototype.releasePointerCapture ??= () => {};
Element.prototype.scrollIntoView ??= () => {};

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const enc = new TextEncoder();
type Obj = Record<string, unknown>;

const error = (status: number, code: string) =>
  Response.json({ error: { code, message: "x" } }, { status });

/** An `ActivityRun` with every field of the contract. */
function run(id: string, over: Obj = {}): Obj {
  return {
    id,
    agent: "developer",
    role: "developer",
    status: "completed",
    in_flight: false,
    created_at: "2026-12-09T10:00:00Z",
    started_at: "2026-12-09T10:00:00Z",
    completed_at: "2026-12-09T10:05:30Z",
    tokens: { input: 100, output: 20, cache_read: 0, cache_write: 0, total: 120 },
    issue: { key: "FOGO-7", title: "Ship the thing", project: "fogon", status: "in_dev" },
    description: "developer on FOGO-7",
    activity_status: "completed",
    duration_seconds: 330,
    ...over,
  };
}

function issueRef(key: string): Obj {
  return { key, title: `Title of ${key}`, project: "fogon", status: "in_dev" };
}

/** The body rows of the runs table, once it has rows. */
async function runRows(): Promise<HTMLElement[]> {
  const table = await screen.findByRole("table", { name: "Runs" });
  await waitFor(() => expect(within(table).getAllByRole("row").length).toBeGreaterThan(1));
  return within(table).getAllByRole("row").slice(1);
}

/** Pins today's date (only `Date`: the timers stay real for the debounce and the queries). */
function today(day: string) {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date(`${day}T12:00:00Z`));
}

/** Opens the date range picker named `label` and clicks two days of the month it opens on. */
async function pickDays(
  user: ReturnType<typeof userEvent.setup>,
  label: string,
  first: string,
  second: string,
) {
  await user.click(screen.getByRole("button", { name: (name) => name.startsWith(`${label}:`) }));
  const grid = await screen.findByRole("grid");
  await user.click(within(grid).getByRole("button", { name: (name) => name.includes(first) }));
  await user.click(within(grid).getByRole("button", { name: (name) => name.includes(second) }));
  await waitFor(() => expect(screen.queryByRole("grid")).toBeNull());
}

/** The seeded document of the CLI's golden test, plus a stage with missing values. */
const STATS: Obj = {
  schema: "fogon.stats/v2",
  period: { since: "2026-12-01T00:00:00Z", until: "2026-12-07T00:00:00Z" },
  collection: { skipped: true },
  total: {
    runs: 4,
    input_tokens: 650,
    output_tokens: 8,
    total_tokens: 686,
    cost_usd_micros: 1291,
    cost_complete: false,
  },
  by_project: [
    { project: "fogon", runs: 2, total_tokens: 418, cost_usd_micros: 861, cost_complete: true },
    { project: "web", runs: 1, total_tokens: 59, cost_usd_micros: null, cost_complete: false },
  ],
  by_model: [
    {
      model: "claude-sonnet-5-5",
      provider: "claude",
      billing: "api",
      runs: 3,
      total_tokens: 627,
      cost_usd_micros: 1291,
      cost_complete: true,
    },
    {
      model: "mystery-model",
      provider: "claude",
      billing: "api",
      runs: 1,
      total_tokens: 59,
      cost_usd_micros: null,
      cost_complete: false,
    },
  ],
  by_issue: [],
  unpriced_models: ["mystery-model"],
  subscription_providers: [],
};

interface Setup {
  activity?: (url: URL) => Response;
  stats?: (url: URL) => Response;
  problems?: () => Response;
}

function mount(setup: Setup = {}) {
  const calls: string[] = [];
  const streams: ReadableStreamDefaultController<Uint8Array>[] = [];
  const fetchFn = vi.fn(async (input: RequestInfo | URL) => {
    const url = new URL(String(input));
    calls.push(url.pathname + url.search);
    if (url.pathname === "/v1/health") {
      return Response.json({ contract_version: "2.0.0", setup_mode: false });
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
    if (url.pathname === "/v1/projects") {
      return Response.json({
        projects: ["fogon", "web"].map((name) => ({
          name,
          path: `/Users/me/${name}`,
          source: "folder",
          repos: [{ url: `https://github.com/acme/${name}`, home: true }],
          base_branch: "develop",
          synced: true,
          chat: true,
        })),
      });
    }
    if (url.pathname === "/v1/problems") {
      return setup.problems?.() ?? Response.json({ open: 0, problems: [] });
    }
    if (url.pathname === "/v1/activity") {
      return setup.activity?.(url) ?? Response.json({ runs: [], next_cursor: null });
    }
    if (url.pathname === "/v1/stats") {
      return setup.stats?.(url) ?? Response.json(STATS);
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
    initialEntries: ["/activity"],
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
  const activityCalls = () => calls.filter((c) => c.startsWith("/v1/activity"));
  const statsCalls = () => calls.filter((c) => c.startsWith("/v1/stats"));
  return { calls, push, activityCalls, statsCalls };
}

describe("Activity: runs", () => {
  it("lists the runs in the order the daemon sends them, with a label per status", async () => {
    mount({
      activity: () =>
        Response.json({
          runs: [
            run("r3", {
              activity_status: "running",
              in_flight: true,
              duration_seconds: 65,
              description: "developer on FOGO-9",
              issue: { key: "FOGO-9", title: "Hero copy", project: "fogon", status: "in_dev" },
            }),
            run("r2", {
              activity_status: "waiting_on_you",
              agent: "qa",
              description: "qa on FOGO-8",
            }),
            run("r1", {
              activity_status: "failed",
              agent: null,
              duration_seconds: null,
              description: "unmapped on FOGO-5",
            }),
          ],
          next_cursor: null,
        }),
    });
    const rows = await runRows();
    expect(rows).toHaveLength(3);
    expect(within(rows[0] as HTMLElement).getByText("FOGO-9")).toBeTruthy();
    expect(within(rows[0] as HTMLElement).getByText("Cooking")).toBeTruthy();
    expect(within(rows[0] as HTMLElement).getByText("1m 5s")).toBeTruthy();
    expect(within(rows[1] as HTMLElement).getByText("Waiting on you")).toBeTruthy();
    expect(within(rows[2] as HTMLElement).getByText("Failed")).toBeTruthy();
    expect(within(rows[2] as HTMLElement).getByText("—")).toBeTruthy();
  });

  it("shows an empty state when there are no runs", async () => {
    mount();
    expect(await screen.findByText("No runs yet")).toBeTruthy();
  });

  it("renders agent and issue text inert (no link, no image, no markup)", async () => {
    mount({
      activity: () =>
        Response.json({
          runs: [
            run("r1", {
              issue: {
                key: "FOGO-7",
                title:
                  "[open](javascript:alert(1)) ![x](https://evil.example/p.png) <img src=x onerror=alert(1)>",
                project: "fogon",
                status: "in_dev",
              },
            }),
          ],
          next_cursor: null,
        }),
    });
    await runRows();
    const table = screen.getByRole("table", { name: "Runs" });
    // The one link of a row is its own: the issue on the service board, never one from the text.
    const links = [...table.querySelectorAll("a")].map((a) => a.getAttribute("href"));
    expect(links).toEqual(["/service?issue=FOGO-7"]);
    expect(table.querySelector("img")).toBeNull();
    expect(table.textContent).toContain("[open](javascript:alert(1))");
    expect(table.textContent).toContain("<img src=x onerror=alert(1)>");
  });

  it("loads more with the cursor and stops when it is null", async () => {
    const m = mount({
      activity: (url) =>
        url.searchParams.get("cursor") === "c1"
          ? Response.json({ runs: [run("r1", { issue: issueRef("FOGO-1") })], next_cursor: null })
          : Response.json({ runs: [run("r2", { issue: issueRef("FOGO-2") })], next_cursor: "c1" }),
    });
    await screen.findByText("FOGO-2");
    await userEvent.click(screen.getByRole("button", { name: "Load more" }));
    await screen.findByText("FOGO-1");
    expect(m.activityCalls().at(-1)).toContain("cursor=c1");
    expect(screen.queryByRole("button", { name: "Load more" })).toBeNull();
  });

  it("maps the filters to query parameters", async () => {
    today("2026-12-10");
    const m = mount();
    await screen.findByText("No runs yet");
    const user = userEvent.setup();
    await user.click(
      within(screen.getByRole("radiogroup", { name: "Status" })).getByRole("radio", {
        name: "Failed",
      }),
    );
    await user.click(screen.getByRole("combobox", { name: "Project" }));
    await user.click(await screen.findByRole("option", { name: "web" }));
    await user.type(screen.getByLabelText("Issue"), "FOGO-12");
    // The picker's range includes its last day; the daemon's `until` excludes it: Dec 1 to Dec 4 is until Dec 5.
    await pickDays(user, "Dates", "December 1, 2026", "December 4, 2026");
    await waitFor(() => {
      const last = new URL(`http://x${m.activityCalls().at(-1)}`);
      expect(Object.fromEntries(last.searchParams)).toMatchObject({
        status: "failed",
        project: "web",
        issue: "FOGO-12",
        since: "2026-12-01T00:00:00Z",
        until: "2026-12-05T00:00:00Z",
      });
    });
  });

  it("filters by each status with the vocabulary's words, and All sends none", async () => {
    const m = mount();
    await screen.findByText("No runs yet");
    const user = userEvent.setup();
    const group = screen.getByRole("radiogroup", { name: "Status" });
    const names = within(group)
      .getAllByRole("radio")
      .map((radio) => radio.textContent);
    expect(names).toEqual(["All", "Cooking", "Waiting on you", "Failed", "Done"]);
    const sent = (status: string) =>
      waitFor(() => {
        const last = new URL(`http://x${m.activityCalls().at(-1)}`);
        expect(last.searchParams.get("status")).toBe(status);
      });
    // "All" is the first request: no status at all.
    expect(m.activityCalls()[0]).toBe("/v1/activity");
    for (const [name, status] of [
      ["Cooking", "running"],
      ["Waiting on you", "waiting_on_you"],
      ["Failed", "failed"],
      ["Done", "completed"],
    ] as const) {
      await user.click(within(group).getByRole("radio", { name }));
      await sent(status);
    }
  });

  it("sends a one-day range and a reversed pick in order", async () => {
    today("2026-12-10");
    const m = mount();
    await screen.findByText("No runs yet");
    const user = userEvent.setup();
    await pickDays(user, "Dates", "December 3, 2026", "December 3, 2026");
    await waitFor(() =>
      expect(m.activityCalls().at(-1)).toBe(
        "/v1/activity?since=2026-12-03T00%3A00%3A00Z&until=2026-12-04T00%3A00%3A00Z",
      ),
    );
    await pickDays(user, "Dates", "December 9, 2026", "December 7, 2026");
    await waitFor(() =>
      expect(m.activityCalls().at(-1)).toBe(
        "/v1/activity?since=2026-12-07T00%3A00%3A00Z&until=2026-12-10T00%3A00%3A00Z",
      ),
    );
    expect(screen.getByRole("button", { name: "Dates: Dec 7 – Dec 9" })).toBeTruthy();
  });

  it("clears every filter at once", async () => {
    const m = mount();
    await screen.findByText("No runs yet");
    const user = userEvent.setup();
    await user.type(screen.getByLabelText("Issue"), "FOGO-12");
    expect(await screen.findByText("No runs match")).toBeTruthy();
    await user.click(screen.getAllByRole("button", { name: "Clear filters" })[0] as HTMLElement);
    expect((screen.getByLabelText("Issue") as HTMLInputElement).value).toBe("");
    await waitFor(() => expect(m.activityCalls().at(-1)).toBe("/v1/activity"));
  });

  it("names the issue filter in its placeholder, without one project's key", async () => {
    mount();
    await screen.findByText("No runs yet");
    // A key prefix ("FOGO-…") belongs to one project and reads as a cut-off value.
    expect(screen.getByLabelText("Issue").getAttribute("placeholder")).toBe("Issue");
  });

  it("does not send an invalid issue key", async () => {
    const m = mount();
    await screen.findByText("No runs yet");
    const user = userEvent.setup();
    await user.type(screen.getByLabelText("Issue"), "not a key");
    expect(await screen.findByText("An issue key looks like FOGO-12.")).toBeTruthy();
    expect(screen.getByLabelText("Issue").getAttribute("aria-invalid")).toBe("true");
    for (const call of m.activityCalls()) {
      expect(call).not.toContain("issue=");
    }
  });

  it("refetches when a run starts, with no polling", async () => {
    let n = 0;
    const m = mount({
      activity: () =>
        Response.json({
          runs: n++ === 0 ? [] : [run("r9", { issue: issueRef("FOGO-99") })],
          next_cursor: null,
        }),
    });
    await screen.findByText("No runs yet");
    expect(m.activityCalls()).toHaveLength(1);
    await m.push("run.started", { run: "r9" });
    await screen.findByText("FOGO-99");
    expect(m.activityCalls()).toHaveLength(2);
  });

  it("explains a failure and retries", async () => {
    let fail = true;
    mount({
      activity: () =>
        fail
          ? error(502, "orchestrator_unavailable")
          : Response.json({ runs: [], next_cursor: null }),
    });
    expect(await screen.findByText("The orchestrator did not answer")).toBeTruthy();
    fail = false;
    await userEvent.click(screen.getAllByRole("button", { name: "Try again" })[0] as HTMLElement);
    expect(await screen.findByText("No runs yet")).toBeTruthy();
  });

  it("points to setup when the kitchen is not set up", async () => {
    mount({ activity: () => error(409, "setup_required") });
    expect(await screen.findByText("Fogón is not set up yet")).toBeTruthy();
  });
});

describe("Activity: stats", () => {
  it("asks for the default period and renders the document", async () => {
    const m = mount();
    const stats = await screen.findByRole("region", { name: "Stats" });
    expect(m.statsCalls()).toEqual(["/v1/stats"]);
    await within(stats).findByText("686");
    // `until` is excluded: the period ends on Dec 6.
    expect(within(stats).getByText("Dec 1 – Dec 6")).toBeTruthy();
    expect(within(stats).getByRole("table", { name: "Tokens and cost per project" })).toBeTruthy();
    expect(within(stats).getByRole("table", { name: "Tokens and cost per model" })).toBeTruthy();
    const card = (label: string) =>
      within(stats)
        .getAllByText(label)
        .find((el) => el.tagName === "DT")
        ?.closest("dl") as HTMLElement;
    const cost = card("Cost");
    expect(within(cost).getByText("<$0.01")).toBeTruthy();
    expect(within(cost).getByText("Some runs have no price")).toBeTruthy();
  });

  it("shows missing values as a dash and flags what is unpriced", async () => {
    mount();
    const stats = await screen.findByRole("region", { name: "Stats" });
    const projects = await within(stats).findByRole("table", {
      name: "Tokens and cost per project",
    });
    const projectRow = within(projects).getByText("web").closest("tr") as HTMLElement;
    expect(within(projectRow).getAllByText("—").length).toBeGreaterThan(0);
    expect(within(stats).getByText(/No price for: mystery-model/)).toBeTruthy();
  });

  it("survives a document with missing sections", async () => {
    mount({
      stats: () => Response.json({ schema: "fogon.stats/v2", period: { since: "a", until: "b" } }),
    });
    const stats = await screen.findByRole("region", { name: "Stats" });
    expect(await within(stats).findByText("No data for this period")).toBeTruthy();
  });

  it("sends a selected range, through the day it ends on", async () => {
    today("2026-12-10");
    const m = mount();
    const user = userEvent.setup();
    await screen.findByRole("region", { name: "Stats" });
    const period = screen.getByRole("radiogroup", { name: "Period" });
    await user.click(within(period).getByRole("radio", { name: "30 days" }));
    await waitFor(() => expect(m.statsCalls().at(-1)).toMatch(/^\/v1\/stats\?since=/));
    await user.click(within(period).getByRole("radio", { name: "Custom" }));
    await pickDays(user, "Stats period", "December 5, 2026", "December 6, 2026");
    await waitFor(() =>
      expect(m.statsCalls().at(-1)).toBe(
        "/v1/stats?since=2026-12-05T00%3A00%3A00Z&until=2026-12-07T00%3A00%3A00Z",
      ),
    );
    await user.click(within(period).getByRole("radio", { name: "7 days" }));
    expect(screen.queryByRole("button", { name: /^Stats period/ })).toBeNull();
  });

  it("explains a stats failure without hiding the runs", async () => {
    mount({
      activity: () => Response.json({ runs: [run("r1")], next_cursor: null }),
      stats: () => error(500, "internal"),
    });
    await screen.findByText("FOGO-7");
    expect(await screen.findByText("The stats failed")).toBeTruthy();
  });
});

describe("Activity: per project", () => {
  it("asks the runs and the stats of the project picked, and shows its open problems", async () => {
    const problem = (project: string, summary: string) => ({
      type: "problem",
      id: `00000000-0000-4000-8000-00000000000${summary.length % 9}`,
      project,
      kind: "tool_failure",
      summary,
      details: null,
      run: null,
      count: 1,
      first_seen_at: "2026-12-09T10:00:00Z",
      last_seen_at: "2026-12-09T10:00:00Z",
      status: "open",
      resolved_at: null,
    });
    const m = mount({
      problems: () =>
        Response.json({
          open: 2,
          problems: [problem("fogon", "fogon build broke"), problem("web", "web token expired")],
        }),
    });
    await screen.findByText("No runs yet");
    expect(await screen.findByText("web token expired")).toBeTruthy();
    expect(screen.getByText("fogon build broke")).toBeTruthy();
    const user = userEvent.setup();
    await user.click(screen.getByRole("combobox", { name: "Project" }));
    await user.click(await screen.findByRole("option", { name: "web" }));
    await waitFor(() => {
      expect(m.activityCalls().at(-1)).toContain("project=web");
      expect(m.statsCalls().at(-1)).toContain("project=web");
    });
    expect(screen.queryByText("fogon build broke")).toBeNull();
    expect(screen.getByText("web token expired")).toBeTruthy();
    // Back to every project: the unfiltered requests are the ones of the first load, and every problem shows.
    await user.click(screen.getByRole("combobox", { name: "Project" }));
    await user.click(await screen.findByRole("option", { name: "All projects" }));
    expect(await screen.findByText("fogon build broke")).toBeTruthy();
    expect(m.activityCalls()[0]).toBe("/v1/activity");
  });
});
