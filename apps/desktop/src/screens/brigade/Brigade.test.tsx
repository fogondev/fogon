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

const realMatchMedia = window.matchMedia;

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  window.matchMedia = realMatchMedia;
});

const enc = new TextEncoder();
type Obj = Record<string, unknown>;

const error = (status: number, code: string) =>
  Response.json({ error: { code, message: "x" } }, { status });

const STATION: Obj = {
  name: "developer",
  display_name: "Dev",
  role: "developer",
  provider: "claude",
  runtime: "host",
  tagline: "Writes the code",
};

const QA: Obj = {
  ...STATION,
  name: "qa",
  role: "qa",
  display_name: null,
  tagline: "Tests the delivered work",
};

const DETAIL: Obj = {
  ...STATION,
  personality: { autonomy: "high", verbosity: "low", strictness: null },
  memory: [
    {
      ref: "m1",
      tier: "semantic",
      title: "Use [a link](javascript:alert(1))",
      body: "See https://example.com/x and ![i](https://evil.example/p.png)",
      agent: "developer",
      task: "FOGO-3",
      date: "2026-12-08T09:00:00Z",
    },
  ],
  memory_status: "available",
  recipe: "# Developer\nDo the work.",
  permissions: [
    { rule: "write: src/**", source: "role" },
    { rule: "command: git", source: "role" },
    { rule: "command: cargo", source: "stack_commands" },
    { rule: "network: false", source: "role" },
  ],
  skills: ["tdd"],
  subagents: [],
  provider_config: { permissions: { allow: ["Read"] } },
};

interface Setup {
  list?: () => Response;
  detail?: (agent: string) => Response;
  kitchen?: () => Response;
  health?: () => Response;
}

/** A window narrower than the rail breakpoint (the sidebar's media query). */
function narrowWindow() {
  window.matchMedia = ((query: string) => ({
    matches: query.includes("max-width: 1099.98px"),
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
}

function mount(path: string, setup: Setup = {}) {
  const calls: string[] = [];
  const streams: ReadableStreamDefaultController<Uint8Array>[] = [];
  const fetchFn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    calls.push(`${init?.method ?? "GET"} ${url.pathname}${url.search}`);
    if (url.pathname === "/v1/health") {
      return setup.health?.() ?? Response.json({ contract_version: "1.4.0", setup_mode: false });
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
    if (url.pathname === "/v1/kitchen/state") {
      return setup.kitchen?.() ?? error(404, "not_found");
    }
    if (url.pathname === "/v1/brigade") {
      return setup.list?.() ?? Response.json({ stations: [STATION, QA] });
    }
    const agent = /^\/v1\/brigade\/(.+)$/.exec(url.pathname)?.[1];
    if (agent !== undefined) {
      return (
        setup.detail?.(agent) ??
        Response.json(agent === "qa" ? { ...DETAIL, ...QA, recipe: "# QA\nTaste it." } : DETAIL)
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
  const router = createMemoryRouter(appRoutes({ gallery: false }), { initialEntries: [path] });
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
  const push = async (type: string, data: unknown) => {
    await waitFor(() => expect(streams.length).toBeGreaterThan(0));
    await act(async () => {
      streams
        .at(-1)
        ?.enqueue(enc.encode(`id: a1b2c3d4-1\nevent: ${type}\ndata: ${JSON.stringify(data)}\n\n`));
      await new Promise((r) => setTimeout(r, 5));
    });
  };
  return { calls, push, router };
}

const roster = () => screen.findByRole("list", { name: "Stations" });
const rows = async () => within(await roster()).getAllByRole("link");
const profileName = (name: string) => screen.findByRole("heading", { level: 2, name });
const main = () => within(screen.getByRole("main"));

describe("Brigade roster", () => {
  it("lists every station with its character, name, role and provider, beside the first one's profile", async () => {
    mount("/brigade");
    const links = await rows();
    expect(links).toHaveLength(2);
    const dev = links[0] as HTMLElement;
    expect(dev.getAttribute("href")).toBe("/brigade/developer");
    expect(within(dev).getByText("Dev")).toBeTruthy();
    // The role reads as words, and only when the station's name does not already say it.
    expect(dev.textContent).toContain("Developer · claude");
    const qa = links[1] as HTMLElement;
    expect(qa.getAttribute("href")).toBe("/brigade/qa");
    expect(within(qa).getByText("QA")).toBeTruthy();
    expect(qa.textContent).not.toContain("QA ·");
    expect(qa.querySelector("[data-station='qa']")).not.toBeNull();
    // `/brigade` shows the first station: its row is the current one and its profile is open.
    expect(dev.getAttribute("aria-current")).toBe("true");
    expect(qa.getAttribute("aria-current")).toBeNull();
    expect(await profileName("Dev")).toBeTruthy();
    expect(screen.getByRole("heading", { level: 1, name: "Brigade" })).toBeTruthy();
    expect(main().getByText(/2 stations/)).toBeTruthy();
  });

  it("opens a station from its row, keeps it in the address, and goes back with the browser", async () => {
    const user = userEvent.setup();
    const m = mount("/brigade/developer");
    await profileName("Dev");
    await user.click((await rows())[1] as HTMLElement);
    expect(await profileName("QA")).toBeTruthy();
    expect(m.router.state.location.pathname).toBe("/brigade/qa");
    expect(((await rows())[1] as HTMLElement).getAttribute("aria-current")).toBe("true");
    await act(async () => {
      await m.router.navigate(-1);
    });
    expect(await profileName("Dev")).toBeTruthy();
  });

  it("deep-links a station", async () => {
    mount("/brigade/qa");
    expect(await profileName("QA")).toBeTruthy();
    expect(((await rows())[1] as HTMLElement).getAttribute("aria-current")).toBe("true");
  });

  it("moves through the roster with the arrow keys and opens a station with Enter", async () => {
    const user = userEvent.setup();
    const m = mount("/brigade");
    const [dev, qa] = (await rows()) as [HTMLElement, HTMLElement];
    await profileName("Dev");
    // The roster is one tab stop: the current station.
    expect(dev.tabIndex).toBe(0);
    expect(qa.tabIndex).toBe(-1);
    dev.focus();
    await user.keyboard("{ArrowDown}");
    expect(document.activeElement).toBe(qa);
    await user.keyboard("{Enter}");
    await waitFor(() => expect(m.router.state.location.pathname).toBe("/brigade/qa"));
    await user.keyboard("{ArrowUp}");
    expect(document.activeElement?.getAttribute("href")).toBe("/brigade/developer");
  });

  it("says how many stations cook right now, and shows each one's state, from the kitchen's state", async () => {
    mount("/brigade/developer", {
      kitchen: () =>
        Response.json({
          agents_active: 1,
          waiting_at_pass: false,
          task_blocked: false,
          stations: [
            { agent: "developer", state: "cooking" },
            { agent: "qa", state: "idle" },
          ],
        }),
    });
    const pill = await main().findByText("1 cooking");
    expect(pill.closest("[data-status-pill]")?.getAttribute("data-status")).toBe("cooking");
    const header = screen.getByRole("heading", { level: 2, name: "Dev" }).closest("header");
    expect(within(header as HTMLElement).getByText("Cooking")).toBeTruthy();
    // The cooking station's row says so to a screen reader too.
    expect(((await rows())[0] as HTMLElement).textContent).toContain("Cooking");
  });

  it("refetches when a station changes", async () => {
    let n = 0;
    const m = mount("/brigade", {
      list: () =>
        Response.json({
          stations: [{ ...STATION, display_name: n++ === 0 ? "First" : "Second" }],
        }),
    });
    expect(within(await roster()).getByText("First")).toBeTruthy();
    await m.push("station.changed", { agent: "developer" });
    expect(await within(await roster()).findByText("Second")).toBeTruthy();
  });

  it("explains a failure of the list and retries", async () => {
    let fail = true;
    mount("/brigade", {
      list: () =>
        fail ? error(502, "orchestrator_unavailable") : Response.json({ stations: [STATION] }),
    });
    expect(await screen.findByText("Multica did not answer")).toBeTruthy();
    fail = false;
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await profileName("Dev")).toBeTruthy();
  });

  it("shows an empty brigade with the one thing to do", async () => {
    mount("/brigade", { list: () => Response.json({ stations: [] }) });
    expect(await screen.findByText("No stations yet")).toBeTruthy();
    expect(screen.getByText("factory.yaml", { exact: false })).toBeTruthy();
  });

  it("says the kitchen is closed when fogond is not running, and points to the setup", async () => {
    const m = mount("/brigade", { health: () => new Response("", { status: 500 }) });
    expect(await screen.findByText("The kitchen is closed")).toBeTruthy();
    const link = screen.getByRole("link", { name: "How to open it" });
    expect(link.getAttribute("href")).toBe("/welcome");
    expect(m.calls.filter((c) => c.includes("/v1/brigade"))).toEqual([]);
  });

  it("makes no request for an invalid agent route", async () => {
    const m = mount("/brigade/A");
    expect(await screen.findByTestId("not-found")).toBeTruthy();
    expect(m.calls.filter((c) => c.includes("/v1/brigade"))).toEqual([]);
  });
});

describe("Brigade on a narrow window", () => {
  it("is the roster alone at /brigade, each row opening its profile", async () => {
    narrowWindow();
    const m = mount("/brigade");
    const links = await rows();
    expect(screen.getByRole("heading", { level: 1, name: "Brigade" })).toBeTruthy();
    expect(screen.queryByRole("tablist")).toBeNull();
    // Nothing is picked until a station is opened, and no profile is read for nothing.
    expect((links[0] as HTMLElement).getAttribute("aria-current")).toBeNull();
    expect(m.calls.filter((c) => c.startsWith("GET /v1/brigade/"))).toEqual([]);
  });

  it("shows a station's profile as its own page, with the way back to the roster", async () => {
    narrowWindow();
    const m = mount("/brigade/developer");
    expect(await screen.findByRole("heading", { level: 1, name: "Dev" })).toBeTruthy();
    expect(screen.queryByRole("list", { name: "Stations" })).toBeNull();
    const trail = screen.getByRole("navigation", { name: "Breadcrumb" });
    await userEvent.click(within(trail).getByRole("link", { name: "Brigade" }));
    await waitFor(() => expect(m.router.state.location.pathname).toBe("/brigade"));
    expect(await roster()).toBeTruthy();
  });
});

describe("Station profile", () => {
  it("heads the profile with the character, the name, the role, the lede and the provider and runtime, read-only", async () => {
    mount("/brigade/developer");
    const header = (await profileName("Dev")).closest("header") as HTMLElement;
    expect(header.querySelector("[data-station='developer']")).not.toBeNull();
    expect(within(header).getByText("Developer")).toBeTruthy();
    expect(within(header).getByText("Writes the code")).toBeTruthy();
    const facts = within(header).getByRole("region", { name: "Setup" });
    expect(within(facts).getByText("Provider")).toBeTruthy();
    expect(within(facts).getByText("claude")).toBeTruthy();
    expect(within(facts).getByText("Runtime")).toBeTruthy();
    expect(within(facts).getByText("host")).toBeTruthy();
    expect(facts.textContent).toContain("factory.yaml");
  });

  it("leaves out the role line when the name already says it", async () => {
    mount("/brigade/qa");
    const header = (await profileName("QA")).closest("header") as HTMLElement;
    expect(within(header).queryByText("QA", { selector: "p" })).toBeNull();
  });

  it("opens on the recipe: the role's ROLE.md, numbered, as text", async () => {
    mount("/brigade/developer");
    await profileName("Dev");
    const tabs = screen.getByRole("tablist");
    expect(
      within(tabs)
        .getAllByRole("tab")
        .map((t) => t.textContent),
    ).toEqual(["Recipe", "Permissions", "Personality", "Skills", "Memory"]);
    expect(within(tabs).getByRole("tab", { name: "Recipe" }).getAttribute("aria-selected")).toBe(
      "true",
    );
    const panel = await screen.findByRole("tabpanel");
    expect(within(panel).getByText("Do the work.")).toBeTruthy();
    expect(panel.querySelectorAll("[data-line-number]")).toHaveLength(2);
  });

  it("shows the permissions grouped by kind, each with where it comes from, and the generated settings", async () => {
    const user = userEvent.setup();
    const m = mount("/brigade/developer");
    await profileName("Dev");
    await user.click(screen.getByRole("tab", { name: "Permissions" }));
    expect(m.router.state.location.search).toBe("?tab=permissions");
    const panel = screen.getByRole("tabpanel");
    expect(within(panel).getByText(/Enforced by the provider/)).toBeTruthy();
    const write = within(panel).getByRole("region", { name: /Can write/ });
    expect(within(write).getByText("src/**")).toBeTruthy();
    const commands = within(panel).getByRole("region", { name: /Commands allowed/ });
    expect(within(commands).getByText("git")).toBeTruthy();
    expect(within(commands).getByText("From stack commands")).toBeTruthy();
    expect(within(commands).getByText("cargo")).toBeTruthy();
    expect(within(panel).getByText("network: off")).toBeTruthy();
    const settings = within(panel).getByRole("region", { name: /Generated for claude/ });
    expect(within(settings).getByText(/"allow"/)).toBeTruthy();
  });

  it("shows the personality as read-only meters, without strictness", async () => {
    mount("/brigade/developer?tab=personality");
    await profileName("Dev");
    const panel = screen.getByRole("tabpanel");
    const autonomy = within(panel).getByRole("meter", { name: "Autonomy" });
    expect(autonomy.getAttribute("aria-valuenow")).toBe("3");
    expect(autonomy.getAttribute("aria-valuetext")).toBe("High");
    const verbosity = within(panel).getByRole("meter", { name: "Verbosity" });
    expect(verbosity.getAttribute("aria-valuetext")).toBe("Low");
    expect(within(panel).getByText(/before asking the Chief of Staff/)).toBeTruthy();
    expect(within(panel).queryByText(/Strictness/)).toBeNull();
  });

  it("shows the skills and the subagents, and says when there are none", async () => {
    mount("/brigade/developer?tab=skills");
    await profileName("Dev");
    const panel = screen.getByRole("tabpanel");
    const skills = within(panel).getByRole("region", { name: /Skills/ });
    expect(within(skills).getByText("tdd")).toBeTruthy();
    const subagents = within(panel).getByRole("region", { name: /Subagents/ });
    expect(within(subagents).getByText("No subagents")).toBeTruthy();
  });

  it("says once when a station has neither skills nor subagents", async () => {
    mount("/brigade/developer?tab=skills", {
      detail: () => Response.json({ ...DETAIL, skills: [], subagents: [] }),
    });
    expect(await screen.findByText("No skills or subagents")).toBeTruthy();
    expect(screen.queryByRole("region", { name: /Skills/ })).toBeNull();
  });

  it("shows each memory entry with what was learned, who learned it, on which task and when, as inert text", async () => {
    mount("/brigade/developer?tab=memory");
    await profileName("Dev");
    const panel = screen.getByRole("tabpanel");
    expect(within(panel).getByText("Semantic")).toBeTruthy();
    expect(panel.textContent).toContain("[a link](javascript:alert(1))");
    expect(panel.textContent).toContain("Learned by Developer");
    expect(panel.textContent).toContain("FOGO-3");
    expect(panel.querySelector("time")).not.toBeNull();
    expect(panel.querySelector("img")).toBeNull();
    expect(within(panel).queryByRole("link", { name: /a link/ })).toBeNull();
  });

  it("says when the memory database is missing or cannot be read", async () => {
    mount("/brigade/developer?tab=memory", {
      detail: () => Response.json({ ...DETAIL, memory: [], memory_status: "missing" }),
    });
    expect(await screen.findByText("No memory database yet")).toBeTruthy();
    cleanup();
    mount("/brigade/developer?tab=memory", {
      detail: () => Response.json({ ...DETAIL, memory: [], memory_status: "unreadable" }),
    });
    expect(await screen.findByText("The memory database cannot be read")).toBeTruthy();
  });

  it("keeps the open tab when another station is picked", async () => {
    const user = userEvent.setup();
    const m = mount("/brigade/developer?tab=permissions");
    await profileName("Dev");
    expect(((await rows())[1] as HTMLElement).getAttribute("href")).toBe(
      "/brigade/qa?tab=permissions",
    );
    await user.click((await rows())[1] as HTMLElement);
    await profileName("QA");
    expect(m.router.state.location.search).toBe("?tab=permissions");
    expect(screen.getByRole("tab", { name: "Permissions" }).getAttribute("aria-selected")).toBe(
      "true",
    );
  });

  it("explains calmly why a role with two agents shows no profile, keeping the station's header", async () => {
    mount("/brigade/developer", { detail: () => error(409, "refused") });
    expect(await screen.findByText("Two agents share a role")).toBeTruthy();
    const header = (await profileName("Dev")).closest("header") as HTMLElement;
    expect(within(header).getByText("Writes the code")).toBeTruthy();
    expect(screen.queryByRole("tablist")).toBeNull();
    expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
  });

  it("explains an unknown station", async () => {
    mount("/brigade/ghost", { detail: () => error(404, "not_found") });
    expect(await screen.findByText("The brigade has no such station")).toBeTruthy();
  });

  it("explains a failed profile and retries it", async () => {
    let fail = true;
    mount("/brigade/developer", {
      detail: () => (fail ? error(502, "orchestrator_unavailable") : Response.json(DETAIL)),
    });
    expect(await screen.findByText("Multica did not answer")).toBeTruthy();
    fail = false;
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(
      await within(await screen.findByRole("tabpanel")).findByText("Do the work."),
    ).toBeTruthy();
  });

  it("cuts a recipe and a provider config over 64 KiB and says so", async () => {
    const user = userEvent.setup();
    mount("/brigade/developer", {
      detail: () =>
        Response.json({
          ...DETAIL,
          recipe: "a".repeat(70_000),
          provider_config: { big: "b".repeat(70_000) },
        }),
    });
    await profileName("Dev");
    const recipe = await within(await screen.findByRole("tabpanel")).findByText(/^a+$/);
    expect(recipe.textContent?.length).toBe(65_536);
    expect(screen.getByText("Truncated at 64 KiB")).toBeTruthy();
    await user.click(screen.getByRole("tab", { name: "Permissions" }));
    expect(screen.getByText("Truncated at 64 KiB")).toBeTruthy();
  });

  it("is read-only: no fields, switches or edit actions, and only GET requests", async () => {
    const user = userEvent.setup();
    const m = mount("/brigade/developer");
    await profileName("Dev");
    for (const tab of ["Recipe", "Permissions", "Personality", "Skills", "Memory"]) {
      await user.click(screen.getByRole("tab", { name: tab }));
      for (const role of ["textbox", "switch", "checkbox", "combobox", "slider"]) {
        expect(main().queryAllByRole(role), `${tab}: ${role}`).toHaveLength(0);
      }
      // The only buttons are the copy buttons of the recipe and the settings.
      for (const button of main().queryAllByRole("button")) {
        expect(button.getAttribute("aria-label") ?? button.textContent).toMatch(/^Copy/);
      }
    }
    expect(m.calls.filter((c) => !c.startsWith("GET"))).toEqual([]);
  });
});
