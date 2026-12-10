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

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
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

/** The seeded document of the CLI's golden test, plus a stage with missing values. */
const STATS: Obj = {
  schema: "fogon.stats/v1",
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
  by_role: [
    { role: "developer", runs: 2, total_tokens: 418, cost_usd_micros: 861, cost_complete: true },
    { role: "architect", runs: 1, total_tokens: 59, cost_usd_micros: null, cost_complete: false },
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
  by_stage: [
    {
      stage: "in_dev",
      issues: 1,
      runs: 1,
      seconds: 82800,
      median_seconds: 41400,
      rejections: null,
    },
    { stage: "qa_review", issues: 1, runs: 0, seconds: 7200, median_seconds: 7200, rejections: 1 },
  ],
  human_wait: {
    issues: 1,
    median_seconds: 14400,
    open: 0,
    seconds: 14400,
    stage: "ready_for_human",
  },
  unpriced_models: ["mystery-model"],
  subscription_providers: [],
  incomplete_timelines: ["FOGO-2"],
};

interface Setup {
  activity?: (url: URL) => Response;
  stats?: (url: URL) => Response;
}

function mount(setup: Setup = {}) {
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
            }),
            run("r2", { activity_status: "waiting_on_you", description: "qa on FOGO-8" }),
            run("r1", {
              activity_status: "failed",
              duration_seconds: null,
              description: "devops on FOGO-5",
            }),
          ],
          next_cursor: null,
        }),
    });
    const list = await screen.findByRole("list", { name: "Runs" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows).toHaveLength(3);
    expect(within(rows[0] as HTMLElement).getByText("developer on FOGO-9")).toBeTruthy();
    expect(within(rows[0] as HTMLElement).getByText("Running")).toBeTruthy();
    expect(within(rows[0] as HTMLElement).getByText("1m 5s")).toBeTruthy();
    expect(within(rows[1] as HTMLElement).getByText("Waiting on you")).toBeTruthy();
    expect(within(rows[2] as HTMLElement).getByText("Failed")).toBeTruthy();
  });

  it("shows an empty state when there are no runs", async () => {
    mount();
    expect(await screen.findByText("No runs match")).toBeTruthy();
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
    const list = await screen.findByRole("list", { name: "Runs" });
    expect(list.querySelector("a")).toBeNull();
    expect(list.querySelector("img")).toBeNull();
    expect(list.textContent).toContain("[open](javascript:alert(1))");
    expect(list.textContent).toContain("<img src=x onerror=alert(1)>");
  });

  it("loads more with the cursor and stops when it is null", async () => {
    const m = mount({
      activity: (url) =>
        url.searchParams.get("cursor") === "c1"
          ? Response.json({ runs: [run("r1", { description: "older run" })], next_cursor: null })
          : Response.json({ runs: [run("r2", { description: "newer run" })], next_cursor: "c1" }),
    });
    await screen.findByText("newer run");
    await userEvent.click(screen.getByRole("button", { name: "Load more" }));
    await screen.findByText("older run");
    expect(m.activityCalls().at(-1)).toContain("cursor=c1");
    expect(screen.queryByRole("button", { name: "Load more" })).toBeNull();
  });

  it("maps the filters to query parameters", async () => {
    const m = mount();
    await screen.findByText("No runs match");
    const user = userEvent.setup();
    await user.click(
      within(screen.getByRole("group", { name: "Status" })).getByRole("button", { name: "Failed" }),
    );
    await user.type(screen.getByLabelText("Station"), "developer");
    await user.type(screen.getByLabelText("Issue"), "FOGO-12");
    await user.type(screen.getByLabelText("Since"), "2026-12-01");
    await user.type(screen.getByLabelText("Until"), "2026-12-05");
    await waitFor(() => {
      const last = new URL(`http://x${m.activityCalls().at(-1)}`);
      expect(Object.fromEntries(last.searchParams)).toMatchObject({
        status: "failed",
        agent: "developer",
        issue: "FOGO-12",
        since: "2026-12-01T00:00:00Z",
        until: "2026-12-05T00:00:00Z",
      });
    });
  });

  it("does not send an invalid issue key or an empty date range", async () => {
    const m = mount();
    await screen.findByText("No runs match");
    const user = userEvent.setup();
    await user.type(screen.getByLabelText("Issue"), "not a key");
    expect(await screen.findByText("An issue key looks like FOGO-12.")).toBeTruthy();
    await user.type(screen.getByLabelText("Since"), "2026-12-05");
    await user.type(screen.getByLabelText("Until"), "2026-12-01");
    expect(await screen.findByText("Until must be after Since.")).toBeTruthy();
    for (const call of m.activityCalls()) {
      expect(call).not.toContain("issue=");
      expect(call).not.toContain("until=");
    }
  });

  it("refetches when a run starts, with no polling", async () => {
    let n = 0;
    const m = mount({
      activity: () =>
        Response.json({
          runs: n++ === 0 ? [] : [run("r9", { description: "developer on FOGO-99" })],
          next_cursor: null,
        }),
    });
    await screen.findByText("No runs match");
    expect(m.activityCalls()).toHaveLength(1);
    await m.push("run.started", { run: "r9" });
    await screen.findByText("developer on FOGO-99");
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
    expect(await screen.findByText("Multica did not answer")).toBeTruthy();
    fail = false;
    await userEvent.click(screen.getAllByRole("button", { name: "Try again" })[0] as HTMLElement);
    expect(await screen.findByText("No runs match")).toBeTruthy();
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
    expect(within(stats).getByText("2026-12-01 to 2026-12-07")).toBeTruthy();
    const gates = within(stats).getByRole("table", { name: "Time per gate" });
    expect(within(gates).getByText("in_dev")).toBeTruthy();
    expect(within(gates).getByText("23h 0m")).toBeTruthy();
    expect(within(stats).getByRole("table", { name: "Tokens and cost per role" })).toBeTruthy();
    expect(within(stats).getByRole("table", { name: "Tokens and cost per model" })).toBeTruthy();
    expect(within(stats).getByText("$0.0009")).toBeTruthy();
  });

  it("shows missing values as a dash and flags what is incomplete", async () => {
    mount();
    const stats = await screen.findByRole("region", { name: "Stats" });
    const roles = await within(stats).findByRole("table", { name: "Tokens and cost per role" });
    const architect = within(roles).getByText("architect").closest("tr") as HTMLElement;
    expect(within(architect).getAllByText("—").length).toBeGreaterThan(0);
    const gates = within(stats).getByRole("table", { name: "Time per gate" });
    const inDev = within(gates).getByText("in_dev").closest("tr") as HTMLElement;
    expect(within(inDev).getByText("—")).toBeTruthy();
    expect(within(stats).getByText(/No price for: mystery-model/)).toBeTruthy();
    expect(within(stats).getByText(/Timelines cut short for: FOGO-2/)).toBeTruthy();
  });

  it("survives a document with missing sections", async () => {
    mount({
      stats: () => Response.json({ schema: "fogon.stats/v1", period: { since: "a", until: "b" } }),
    });
    const stats = await screen.findByRole("region", { name: "Stats" });
    expect(await within(stats).findByText("No data for this period")).toBeTruthy();
  });

  it("sends a selected range and does not send an invalid one", async () => {
    const m = mount();
    const user = userEvent.setup();
    await screen.findByRole("region", { name: "Stats" });
    const period = screen.getByRole("group", { name: "Period" });
    await user.click(within(period).getByRole("button", { name: "30 days" }));
    await waitFor(() => expect(m.statsCalls().at(-1)).toMatch(/^\/v1\/stats\?since=/));
    await user.click(within(period).getByRole("button", { name: "Custom" }));
    await user.type(screen.getByLabelText("Stats since"), "2026-12-05");
    await user.type(screen.getByLabelText("Stats until"), "2026-12-01");
    expect(await screen.findByText("Until must be after Since.")).toBeTruthy();
    expect(m.statsCalls().some((c) => c.includes("until=2026-12-01"))).toBe(false);
    await user.clear(screen.getByLabelText("Stats until"));
    await user.type(screen.getByLabelText("Stats until"), "2026-12-07");
    await waitFor(() =>
      expect(m.statsCalls().at(-1)).toBe(
        "/v1/stats?since=2026-12-05T00%3A00%3A00Z&until=2026-12-07T00%3A00%3A00Z",
      ),
    );
  });

  it("explains a stats failure without hiding the runs", async () => {
    mount({
      activity: () => Response.json({ runs: [run("r1")], next_cursor: null }),
      stats: () => error(500, "internal"),
    });
    await screen.findByText("developer on FOGO-7");
    expect(await screen.findByText("The stats failed")).toBeTruthy();
  });
});
