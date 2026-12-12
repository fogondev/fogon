// @vitest-environment jsdom

import { createClient } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FogondProvider } from "./connection.tsx";
import { EventStreamProvider } from "./events.tsx";
import { appRoutes } from "./routes.tsx";

const pick = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: pick }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  pick.mockReset();
});

const enc = new TextEncoder();

type Json = Record<string, unknown>;

function project(name: string, over: Json = {}): Json {
  return {
    name,
    path: `/Users/me/${name}`,
    source: "folder",
    repos: [{ url: `https://github.com/acme/${name}`, home: true }],
    base_branch: "develop",
    synced: true,
    chat: true,
    ...over,
  };
}

function plan(over: Json = {}): Json {
  return {
    fingerprint: "0123456789abcdef",
    empty: false,
    changes: [{ action: "create", kind: "project", target: "alpha", detail: "new project" }],
    blockers: [],
    warnings: [],
    ...over,
  };
}

const inspection = (
  present: boolean,
  projectName: string | null = present ? "alpha" : null,
): Json => ({
  path: "/Users/me/alpha",
  git_root: true,
  fogon: {
    present,
    adr: present,
    contracts: present,
    specs: present,
    scope: present,
    project_name: projectName,
  },
  home_repo: "https://github.com/acme/alpha",
  linked_repos: [],
  project: null,
});

const failure = (status: number, code: string, message: string, details?: Json) =>
  Response.json({ error: { code, message, ...(details ? { details } : {}) } }, { status });

interface Setup {
  projects?: Json[];
  inspect?: () => Response;
  bring?: (body: Json) => Response;
  plan?: () => Response;
  apply?: (body: Json) => Response;
  remove?: (name: string) => Response;
  kitchen?: Json;
}

function mount(setup: Setup = {}, path = "/chat") {
  const calls: { method: string; path: string; body?: Json }[] = [];
  const streams: ReadableStreamDefaultController<Uint8Array>[] = [];
  let projects = setup.projects ?? [];
  const fetchFn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? "GET";
    const body = typeof init?.body === "string" ? (JSON.parse(init.body) as Json) : undefined;
    calls.push({ method, path: url.pathname, body });
    if (url.pathname === "/v1/health") {
      return Response.json({
        contract_version: "2.0.0",
        setup_mode: false,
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
    if (url.pathname === "/v1/kitchen/state") {
      return Response.json(
        setup.kitchen ?? {
          agents_active: 0,
          waiting_at_pass: false,
          task_blocked: false,
          stations: [],
        },
      );
    }
    if (url.pathname === "/v1/projects" && method === "GET") {
      return Response.json({ projects, warnings: [] });
    }
    if (url.pathname === "/v1/setup/projects/inspect") {
      return setup.inspect?.() ?? Response.json(inspection(true));
    }
    if (url.pathname === "/v1/setup/projects" && method === "POST") {
      return (
        setup.bring?.(body ?? {}) ??
        Response.json({ name: "alpha", path: "/Users/me/alpha", created: [], sync_needed: false })
      );
    }
    if (url.pathname === "/v1/sync/plan") {
      return setup.plan?.() ?? Response.json(plan());
    }
    if (url.pathname === "/v1/sync" && method === "POST") {
      return setup.apply?.(body ?? {}) ?? Response.json({ applied: [], failed: [] });
    }
    if (url.pathname.startsWith("/v1/projects/") && method === "DELETE") {
      const name = decodeURIComponent(url.pathname.split("/")[3] ?? "");
      projects = projects.filter((p) => p.name !== name);
      return setup.remove?.(name) ?? Response.json({ name, sync_needed: true }, { status: 200 });
    }
    if (url.pathname === "/v1/agents") {
      return Response.json({
        agents: [
          {
            workspace: "default",
            name: "fogon",
            template: "generic",
            instructions: "",
            skills: [],
            profile: {},
            max_parallel_runs: null,
            talk: { enabled: true },
            projects: projects.map((p) => p.name),
            default_for: projects.map((p) => p.name),
            created_at: "2026-12-09T12:00:00Z",
            updated_at: "2026-12-09T12:00:00Z",
          },
        ],
      });
    }
    if (url.pathname === "/v1/conversations" && method === "GET") {
      return Response.json({
        conversations: [
          {
            id: "s1",
            workspace: "default",
            agent: "fogon",
            project: url.searchParams.get("project"),
            title: "New conversation",
            status: "open",
            agent_deleted: false,
            spent_tokens: 0,
            budget_tokens: 200000,
            created_at: "2026-12-09T12:00:00Z",
            updated_at: "2026-12-09T12:00:00Z",
          },
        ],
      });
    }
    if (/^\/v1\/conversations\/s1$/.test(url.pathname)) {
      return Response.json({
        id: "s1",
        workspace: "default",
        agent: "fogon",
        project: "alpha",
        title: "New conversation",
        status: "open",
        agent_deleted: false,
        spent_tokens: 0,
        budget_tokens: 200000,
        created_at: "2026-12-09T12:00:00Z",
        updated_at: "2026-12-09T12:00:00Z",
      });
    }
    if (/^\/v1\/conversations\/s1\/messages$/.test(url.pathname) && method === "GET") {
      return Response.json({ messages: [] });
    }
    if (/^\/v1\/conversations\/s1\/proposals$/.test(url.pathname)) {
      return Response.json({ proposals: [] });
    }
    return failure(404, "not_found", "x");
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
        ?.enqueue(enc.encode(`id: a1b2c3d4-9\nevent: ${type}\ndata: ${JSON.stringify(data)}\n\n`));
      await new Promise((r) => setTimeout(r, 5));
    });
  };
  const setProjects = (next: Json[]) => {
    projects = next;
  };
  return { calls, router, push, setProjects };
}

const projectsNav = () => screen.findByRole("navigation", { name: "Projects" });

describe("the sidebar projects (S1)", () => {
  it("lists the projects of the daemon, each linking to its own chat, and highlights the open one", async () => {
    mount({ projects: [project("alpha"), project("beta")] }, "/chat/beta");
    const nav = await projectsNav();
    const alpha = await within(nav).findByRole("link", { name: /alpha/ });
    const beta = within(nav).getByRole("link", { name: /beta/ });
    expect(alpha.getAttribute("href")).toBe("/chat/alpha");
    expect(beta.getAttribute("href")).toBe("/chat/beta");
    expect(beta.getAttribute("aria-current")).toBe("page");
    expect(alpha.getAttribute("aria-current")).toBeNull();
  });

  it("has no hard-coded project left in the app's sources", () => {
    const sources = import.meta.glob(["../**/*.ts", "../**/*.tsx", "!../**/*.test.*"], {
      query: "?raw",
      import: "default",
      eager: true,
    }) as Record<string, string>;
    expect(Object.keys(sources).length).toBeGreaterThan(10);
    for (const [file, text] of Object.entries(sources)) {
      expect(text, file).not.toContain("DEFAULT_PROJECT");
      expect(text, file).not.toMatch(/["'`]\/chat\/fogon["'`]/);
    }
  });

  it("refetches the list when the kitchen changes", async () => {
    const { push, setProjects } = mount({ projects: [project("alpha")] }, "/chat/alpha");
    const nav = await projectsNav();
    await within(nav).findByRole("link", { name: /alpha/ });
    setProjects([project("alpha"), project("gamma")]);
    await push("kitchen.changed", { open: true });
    expect(await within(nav).findByRole("link", { name: /gamma/ })).toBeTruthy();
  });

  it("opens the only project's chat from /chat", async () => {
    const { router } = mount({ projects: [project("alpha")] }, "/chat");
    await waitFor(() => expect(router.state.location.pathname).toBe("/chat/alpha/s1"));
  });

  it("asks which project a new chat is about when there are several", async () => {
    const user = userEvent.setup();
    const { router } = mount({ projects: [project("alpha"), project("beta")] }, "/chat");
    expect(await screen.findByText("Which project is this chat about?")).toBeTruthy();
    expect(router.state.location.pathname).toBe("/chat");
    await user.click(
      within(screen.getByRole("list", { name: "Choose a project" })).getByRole("link", {
        name: "beta",
      }),
    );
    await waitFor(() => expect(router.state.location.pathname).toBe("/chat/beta/s1"));
  });

  it("shows an empty state with an Open a folder action when there are no projects", async () => {
    mount({ projects: [] }, "/chat");
    expect(await screen.findByText("No projects yet")).toBeTruthy();
    expect(screen.getAllByRole("button", { name: /Open a folder/ }).length).toBeGreaterThan(0);
  });
});

describe("the chat of a project", () => {
  it("shows which project it is in its header", async () => {
    mount({ projects: [project("alpha")] }, "/chat/alpha");
    const header = (await screen.findByRole("heading", { name: "Agent" })).closest("header");
    expect(within(header as HTMLElement).getByText("alpha")).toBeTruthy();
  });

  it("says why a project that is not synced has no chat, and offers the sync", async () => {
    const user = userEvent.setup();
    const { calls } = mount(
      { projects: [project("alpha", { synced: false, chat: false })] },
      "/chat/alpha",
    );
    expect(await screen.findByText("alpha is not synced yet")).toBeTruthy();
    expect(calls.some((c) => c.path.startsWith("/v1/conversations"))).toBe(false);
    await user.click(screen.getByRole("button", { name: "Review the sync" }));
    expect(await screen.findByRole("list", { name: "Sync plan" })).toBeTruthy();
  });
});

async function openFolder(user: ReturnType<typeof userEvent.setup>, path: string) {
  pick.mockResolvedValueOnce(path);
  const nav = await projectsNav();
  await user.click(within(nav).getByRole("button", { name: /Open folder/ }));
}

describe("opening a folder (S2)", () => {
  it("asks the app's pick_folder command for a directory, then registers a folder that already has .fogon/", async () => {
    const user = userEvent.setup();
    const { calls } = mount({ projects: [] });
    await openFolder(user, "/Users/me/alpha");
    expect(pick).toHaveBeenCalledWith("pick_folder");
    const dialog = await screen.findByRole("dialog");
    const found = await within(dialog).findByText(/Found .fogon\/ here/);
    expect(found.textContent).toBe("Found .fogon/ here: Fogón loads the project alpha from it.");
    expect(within(dialog).queryByRole("textbox", { name: "Project name" })).toBeNull();
    expect(calls.find((c) => c.path === "/v1/setup/projects/inspect")?.body).toEqual({
      path: "/Users/me/alpha",
    });
    await user.click(within(dialog).getByRole("button", { name: "Open project" }));
    expect(await within(dialog).findByText("alpha is open")).toBeTruthy();
    expect(calls.find((c) => c.path === "/v1/setup/projects")?.body).toEqual({
      path: "/Users/me/alpha",
    });
  });

  it("asks for a name, defaulting to the folder name, when there is no .fogon/", async () => {
    const user = userEvent.setup();
    const { calls } = mount({ inspect: () => Response.json(inspection(false)) });
    await openFolder(user, "/Users/me/My_Cool Repo");
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText(/no .fogon\/ here: Fogón will create it/)).toBeTruthy();
    const name = within(dialog).getByRole("textbox", { name: "Project name" }) as HTMLInputElement;
    expect(name.value).toBe("my-cool-repo");
    await user.clear(name);
    await user.type(name, "cool");
    await user.click(within(dialog).getByRole("button", { name: "Open project" }));
    await within(dialog).findByText("alpha is open");
    expect(calls.find((c) => c.path === "/v1/setup/projects")?.body).toEqual({
      path: "/Users/me/My_Cool Repo",
      name: "cool",
    });
  });

  it("does nothing when the picker is cancelled", async () => {
    const user = userEvent.setup();
    const { calls } = mount({ projects: [] });
    pick.mockResolvedValueOnce(null);
    const nav = await projectsNav();
    await user.click(within(nav).getByRole("button", { name: /Open folder/ }));
    await waitFor(() => expect(pick).toHaveBeenCalled());
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(calls.some((c) => c.path.startsWith("/v1/setup"))).toBe(false);
  });

  it("shows the daemon's message when the folder is refused", async () => {
    const user = userEvent.setup();
    mount({
      bring: () => failure(400, "invalid_path", "the folder has no GitHub origin"),
    });
    await openFolder(user, "/Users/me/alpha");
    const dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Open project" }));
    const alert = await within(dialog).findByRole("alert");
    expect(alert.textContent).toContain("the folder has no GitHub origin");
    expect(alert.textContent).toContain("invalid_path");
  });

  it("asks for the name up front when the .fogon/ has no project file", async () => {
    const user = userEvent.setup();
    const { calls } = mount({ inspect: () => Response.json(inspection(true, null)) });
    await openFolder(user, "/Users/me/alpha");
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText(/no project file: name the project/)).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Open project" }));
    await within(dialog).findByText("alpha is open");
    const posts = calls.filter((c) => c.path === "/v1/setup/projects");
    expect(posts).toHaveLength(1);
    expect(posts[0]?.body).toEqual({ path: "/Users/me/alpha", name: "alpha" });
  });

  it("asks for the name when the .fogon/ has no project file (invalid_name)", async () => {
    const user = userEvent.setup();
    let attempts = 0;
    const { calls } = mount({
      bring: () => {
        attempts += 1;
        return attempts === 1
          ? failure(400, "invalid_name", "a name is required")
          : Response.json({
              name: "alpha",
              path: "/x",
              created: ["project.yaml"],
              sync_needed: false,
            });
      },
    });
    await openFolder(user, "/Users/me/alpha");
    const dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Open project" }));
    await user.click(await within(dialog).findByRole("button", { name: "Open project" }));
    await within(dialog).findByText("alpha is open");
    const posts = calls.filter((c) => c.path === "/v1/setup/projects");
    expect(posts[1]?.body).toEqual({ path: "/Users/me/alpha", name: "alpha" });
  });

  it("shows the sync plan of a project that needs it and applies it with the fingerprint", async () => {
    const user = userEvent.setup();
    const { calls } = mount({
      bring: () => Response.json({ name: "alpha", path: "/x", created: [], sync_needed: true }),
      plan: () =>
        Response.json(plan({ warnings: ["agent qa is on another runtime"], blockers: [] })),
      apply: () =>
        Response.json({
          applied: [{ action: "create", kind: "project", target: "alpha" }],
          failed: [],
        }),
    });
    await openFolder(user, "/Users/me/alpha");
    const dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Open project" }));
    const list = await within(dialog).findByRole("list", { name: "Sync plan" });
    expect(within(list).getByText(/new project/)).toBeTruthy();
    expect(within(dialog).getByText(/agent qa is on another runtime/)).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Apply" }));
    expect(await within(dialog).findByText("Synced: 1 change applied")).toBeTruthy();
    const post = calls.find((c) => c.method === "POST" && c.path === "/v1/sync");
    expect(post?.body).toEqual({ fingerprint: "0123456789abcdef" });
  });

  it("shows the notes of a plan, such as the deprecation of agent_profiles", async () => {
    const user = userEvent.setup();
    mount({
      bring: () => Response.json({ name: "alpha", path: "/x", created: [], sync_needed: true }),
      plan: () =>
        Response.json(
          plan({
            changes: [
              { action: "update", kind: "agent", target: "alpha-agent", detail: "model: opus" },
            ],
            notes: ["agent_profiles in factory.yaml are deprecated (D139)"],
          }),
        ),
    });
    await openFolder(user, "/Users/me/alpha");
    const dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Open project" }));
    const list = await within(dialog).findByRole("list", { name: "Sync plan" });
    expect(within(list).getByText(/update agent/)).toBeTruthy();
    expect(within(dialog).getByText(/agent_profiles in factory.yaml are deprecated/)).toBeTruthy();
  });

  it("cannot apply a plan with blockers", async () => {
    const user = userEvent.setup();
    mount({
      bring: () => Response.json({ name: "alpha", path: "/x", created: [], sync_needed: true }),
      plan: () => Response.json(plan({ blockers: ["the orchestrator has no runtime"] })),
    });
    await openFolder(user, "/Users/me/alpha");
    const dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Open project" }));
    expect(await within(dialog).findByText(/the orchestrator has no runtime/)).toBeTruthy();
    expect(
      (within(dialog).getByRole("button", { name: "Apply" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });

  it("shows the new plan on a 409 conflict and applies nothing", async () => {
    const user = userEvent.setup();
    const moved = plan({
      fingerprint: "fedcba9876543210",
      changes: [{ action: "update", kind: "agent", target: "qa", detail: "runtime changed" }],
    });
    const { calls } = mount({
      bring: () => Response.json({ name: "alpha", path: "/x", created: [], sync_needed: true }),
      apply: () => failure(409, "conflict", "the plan moved", { plan: moved }),
    });
    await openFolder(user, "/Users/me/alpha");
    const dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Open project" }));
    await user.click(await within(dialog).findByRole("button", { name: "Apply" }));
    expect(await within(dialog).findByText(/The plan changed/)).toBeTruthy();
    expect(within(dialog).getByText(/runtime changed/)).toBeTruthy();
    expect(within(dialog).queryByText(/new project/)).toBeNull();
    // The next apply carries the new fingerprint.
    await user.click(within(dialog).getByRole("button", { name: "Apply" }));
    const posts = calls.filter((c) => c.method === "POST" && c.path === "/v1/sync");
    expect(posts.map((c) => c.body)).toEqual([
      { fingerprint: "0123456789abcdef" },
      { fingerprint: "fedcba9876543210" },
    ]);
  });

  it("applies a plan with one click: a sync never deletes, so there is no extra confirmation", async () => {
    const user = userEvent.setup();
    const { calls } = mount({
      bring: () => Response.json({ name: "alpha", path: "/x", created: [], sync_needed: true }),
    });
    await openFolder(user, "/Users/me/alpha");
    const dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Open project" }));
    await user.click(await within(dialog).findByRole("button", { name: "Apply" }));
    await within(dialog).findByText(/^Synced:/);
    expect(calls.find((c) => c.method === "POST" && c.path === "/v1/sync")?.body).toEqual({
      fingerprint: "0123456789abcdef",
    });
  });

  it("says where a sync stopped when one change fails", async () => {
    const user = userEvent.setup();
    mount({
      bring: () => Response.json({ name: "alpha", path: "/x", created: [], sync_needed: true }),
      apply: () =>
        Response.json({
          applied: [],
          failed: [{ message: "The orchestrator refused the project" }],
        }),
    });
    await openFolder(user, "/Users/me/alpha");
    const dialog = await screen.findByRole("dialog");
    await user.click(await within(dialog).findByRole("button", { name: "Open project" }));
    await user.click(await within(dialog).findByRole("button", { name: "Apply" }));
    expect(await within(dialog).findByText(/The orchestrator refused the project/)).toBeTruthy();
  });
});

describe("removing a project (S6)", () => {
  it("explains what removing does, deletes the project, then shows the sync plan", async () => {
    const user = userEvent.setup();
    const { calls } = mount({ projects: [project("alpha")] }, "/chat/alpha");
    const nav = await projectsNav();
    await user.click(await within(nav).findByRole("button", { name: "Remove project alpha" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(/It leaves Fogón's list/)).toBeTruthy();
    expect(within(dialog).getByText(/folder is not touched/)).toBeTruthy();
    expect(calls.some((c) => c.method === "DELETE")).toBe(false);
    await user.click(within(dialog).getByRole("button", { name: "Remove project" }));
    expect(await within(dialog).findByRole("list", { name: "Sync plan" })).toBeTruthy();
    expect(calls.find((c) => c.method === "DELETE")?.path).toBe("/v1/projects/alpha");
  });

  it("offers no removal for a project that factory.yaml lists", async () => {
    mount({ projects: [project("alpha", { source: "factory", path: null })] }, "/chat/alpha");
    const nav = await projectsNav();
    await within(nav).findByRole("link", { name: /alpha/ });
    expect(within(nav).queryByRole("button", { name: /Remove project/ })).toBeNull();
  });

  it("shows the daemon's message when the removal is refused", async () => {
    const user = userEvent.setup();
    mount(
      {
        projects: [project("alpha")],
        remove: () => failure(409, "not_allowed", "remove it from factory.yaml"),
      },
      "/chat/alpha",
    );
    const nav = await projectsNav();
    await user.click(await within(nav).findByRole("button", { name: "Remove project alpha" }));
    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Remove project" }));
    expect((await within(dialog).findByRole("alert")).textContent).toContain(
      "remove it from factory.yaml",
    );
  });
});

describe("the sidebar footer: the kitchen's Ember", () => {
  const kitchen = (over: Json): Json => ({
    agents_active: 0,
    waiting_at_pass: false,
    task_blocked: false,
    stations: [],
    ...over,
  });

  it.each([
    [kitchen({}), "Quiet", "Nothing on the burners"],
    [kitchen({ agents_active: 1 }), "Cooking", "1 agent at work"],
    [kitchen({ agents_active: 3 }), "Cooking", "3 agents at work"],
    [
      kitchen({ agents_active: 1, waiting_at_pass: true }),
      "Order up",
      "Waiting on you at the pass",
    ],
    [
      kitchen({ agents_active: 1, waiting_at_pass: true, task_blocked: true }),
      "Blocked",
      "A task is blocked",
    ],
  ])(
    "says the kitchen's state and its detail in the Ember card, and links to the service board (%#)",
    async (state, title, detail) => {
      mount({ projects: [project("alpha")], kitchen: state }, "/chat/alpha");
      const line = await screen.findByText(detail);
      const card = line.closest("a") as HTMLElement;
      expect(card.getAttribute("href")).toBe("/service");
      expect(within(card).getByText(title)).toBeTruthy();
      // The card holds the kitchen's Ember at 56 px, as Andrew's sidebar does.
      expect(card.querySelector('svg[width="56"]')).toBeTruthy();
      expect(card.hasAttribute("data-ember-card")).toBe(true);
    },
  );

  it("follows kitchen.changed without asking again", async () => {
    const { push } = mount({ projects: [project("alpha")] }, "/chat/alpha");
    await screen.findByText("Nothing on the burners");
    await push("kitchen.changed", kitchen({ agents_active: 3 }));
    expect(await screen.findByText("3 agents at work")).toBeTruthy();
  });
});
