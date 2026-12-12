import { buildPath, createClient } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render } from "@testing-library/react";
import { createMemoryRouter, RouterProvider } from "react-router";
import { vi } from "vitest";
import { FogondProvider } from "../../app/connection.tsx";
import { EventStreamProvider } from "../../app/events.tsx";
import { appRoutes } from "../../app/routes.tsx";
import type { Agent } from "./data.ts";
import type { MemoryProposal } from "./memory.ts";

// A fogond in memory for the agents and project settings tests: the routes of `listAgents` to `setDefaultAgent` over
// two workspaces, recording every request so a test can say what the screen sent.

type Json = Record<string, unknown>;

/** What the screens sent: the method, the path with its query and the parsed body. */
export interface Sent {
  method: string;
  path: string;
  body: Json | null;
}

/** A fake project of a workspace, with the agents assigned to it and its default. */
export interface FakeProject {
  name: string;
  workspace: string;
  synced?: boolean;
  agents: string[];
  default: string | null;
}

export function fakeAgent(name: string, workspace: string, over: Partial<Agent> = {}): Agent {
  return {
    workspace,
    name,
    template: "generic",
    instructions: `Instructions of ${name}.`,
    skills: [],
    profile: { provider: "claude-code", model: null, effort: null },
    max_parallel_runs: null,
    talk: { enabled: false },
    sandbox: { image: null },
    mcp_servers: [],
    egress: { allow: [] },
    harness: null,
    can_create: null,
    projects: [],
    default_for: [],
    created_at: "2026-12-10T10:00:00Z",
    updated_at: "2026-12-10T10:00:00Z",
    ...over,
  };
}

/** A fake secret of a workspace: who holds a ciphertext of it. */
export interface FakeSecret {
  workspace: string;
  scope: string;
  name: string;
  runtimes: string[];
}

/** A fake runtime of the secrets screen: `has_key` is whether it gave a public key. */
export interface FakeRuntime {
  name: string;
  has_key: boolean;
  online?: boolean;
}

export interface Seed {
  /** The secrets and the runtimes of the workspace `default`; the routes answer `501` when `remoteSecrets` is false. */
  secrets?: FakeSecret[];
  secretRuntimes?: FakeRuntime[];
  /** Local mode: the secrets routes answer `501 not_supported`. */
  localSecrets?: boolean;
  workspaces?: string[];
  agents?: Agent[];
  projects?: FakeProject[];
  /** The orchestrator answers every agent write with `403 forbidden` (a member token). */
  forbidAgentWrites?: boolean;
  /** What agents proposed for their memory and nobody decided yet, by workspace. */
  proposals?: Array<MemoryProposal & { workspace: string }>;
  /** A remote orchestrator: the proposals are on its own machine (`501 not_supported`). */
  remoteMemory?: boolean;
}

export function fakeProposal(
  id: number,
  agent: string,
  text: string,
  over: Partial<MemoryProposal & { workspace: string }> = {},
): MemoryProposal & { workspace: string } {
  return {
    id,
    agent,
    text,
    ticket: "DEMO-1",
    created_at: "2026-12-11T09:00:00Z",
    workspace: "default",
    ...over,
  };
}

/** The agents with the assignments the projects hold (the daemon computes them the same way). */
function withAssignments(agents: Agent[], projects: FakeProject[]): Agent[] {
  return agents.map((agent) => ({
    ...agent,
    projects: projects
      .filter((p) => p.workspace === agent.workspace && p.agents.includes(agent.name))
      .map((p) => p.name),
    default_for: projects
      .filter((p) => p.workspace === agent.workspace && p.default === agent.name)
      .map((p) => p.name),
  }));
}

/** The path of a route of the contract, built the way the screens build theirs. */
const at = (...segments: string[]) => buildPath(segments);

const error = (status: number, code: string) =>
  Response.json({ error: { code, message: `${code} (test)` } }, { status });

export function mountFogond(path: string, seed: Seed = {}) {
  const workspaces = seed.workspaces ?? ["default"];
  let agents = seed.agents ?? [];
  let proposals = seed.proposals ?? [];
  const projects = seed.projects ?? [];
  let secrets = seed.secrets ?? [];
  const secretRuntimes = seed.secretRuntimes ?? [];
  const sent: Sent[] = [];

  const fetchFn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? "GET";
    const body =
      typeof init?.body === "string" ? (JSON.parse(init.body) as Json) : (null as Json | null);
    const route = url.pathname;
    const workspace = url.searchParams.get("workspace") ?? "default";
    if (![at("health"), at("events")].includes(route)) {
      sent.push({ method, path: `${route}${url.search}`, body });
    }
    if (route === at("health")) {
      return Response.json({ contract_version: "2.3.0", setup_mode: false });
    }
    if (route === at("events")) {
      return new Response(new ReadableStream<Uint8Array>({ start() {} }), { status: 200 });
    }
    if (route === at("kitchen", "state")) {
      return Response.json({
        agents_active: 0,
        waiting_at_pass: false,
        task_blocked: false,
        stations: [],
      });
    }
    if (route === at("workspaces")) {
      return Response.json({ workspaces: workspaces.map((name) => ({ name })) });
    }
    if (route === at("projects")) {
      const wanted = url.searchParams.get("workspace");
      const found = projects
        .filter((p) => wanted === null || p.workspace === wanted)
        .map((p) => ({
          name: p.name,
          workspace: p.workspace,
          path: `/Users/me/${p.name}`,
          source: "folder",
          repos: [{ url: `https://github.com/acme/${p.name}`, home: true }],
          base_branch: "develop",
          synced: p.synced ?? true,
          chat: p.synced ?? true,
        }));
      return Response.json({ projects: found, warnings: [] });
    }
    if (/^\/v1\/chat\/[a-z-]+$/.test(route)) {
      return Response.json({ project: "x", agent: "fogon", chats: [] });
    }
    if (route.startsWith(at("secrets"))) {
      if (seed.localSecrets === true) {
        return error(501, "not_supported");
      }
      const view = (secret: FakeSecret) => {
        const [kind = "", owner = ""] = secret.scope.split(":");
        return {
          scope: secret.scope,
          kind,
          owner,
          name: secret.name,
          runtimes: secret.runtimes,
          pending: secretRuntimes
            .filter((r) => r.has_key && !secret.runtimes.includes(r.name))
            .map((r) => r.name),
          created_at: "2026-12-10T10:00:00Z",
          updated_at: "2026-12-11T10:00:00Z",
        };
      };
      const mine = (secret: FakeSecret) => secret.workspace === workspace;
      if (route === at("secrets") && method === "GET") {
        return Response.json({
          runtimes: secretRuntimes.map((r) => ({ online: true, ...r })),
          secrets: secrets.filter(mine).map(view),
        });
      }
      if (route === at("secrets") && method === "POST" && body !== null) {
        // The fake never keeps the value: only who can open it.
        const holders =
          (body.runtimes as string[] | undefined) ??
          secretRuntimes.filter((r) => r.has_key).map((r) => r.name);
        const saved: FakeSecret = {
          workspace,
          scope: String(body.scope),
          name: String(body.name),
          runtimes: holders,
        };
        secrets = [
          ...secrets.filter((s) => !(mine(s) && s.scope === saved.scope && s.name === saved.name)),
          saved,
        ];
        return Response.json(view(saved));
      }
      const target = /^\/v1\/secrets\/([^/]+)\/([^/]+)$/.exec(route);
      if (target !== null && method === "DELETE") {
        const [scope, name] = [
          decodeURIComponent(target[1] ?? ""),
          decodeURIComponent(target[2] ?? ""),
        ];
        if (!secrets.some((s) => mine(s) && s.scope === scope && s.name === name)) {
          return error(404, "not_found");
        }
        secrets = secrets.filter((s) => !(mine(s) && s.scope === scope && s.name === name));
        return new Response(null, { status: 204 });
      }
      return error(404, "not_found");
    }
    if (route === at("agent-templates")) {
      return Response.json({
        templates: [
          { name: "generic", description: "A general-purpose software agent." },
          { name: "reviewer", description: "Reads pull requests and says what to change." },
        ],
      });
    }
    if (route === at("agents") && method === "GET") {
      const mine = agents.filter((agent) => agent.workspace === workspace);
      return Response.json({ agents: withAssignments(mine, projects) });
    }
    if (seed.forbidAgentWrites === true && method !== "GET" && route.startsWith(at("agents"))) {
      return error(403, "forbidden");
    }
    if (route === at("agents") && method === "POST" && body !== null) {
      const name = String(body.name);
      if (agents.some((agent) => agent.workspace === workspace && agent.name === name)) {
        return error(409, "conflict");
      }
      const created = fakeAgent(name, workspace, {
        template: String(body.template ?? "generic"),
      });
      agents = [...agents, created];
      return Response.json(created, { status: 201 });
    }
    const memory =
      /^\/v1\/agents\/([a-z0-9-]+)\/memory\/proposals(?:\/(\d+)\/(approve|reject))?$/.exec(route);
    if (memory !== null) {
      if (seed.remoteMemory === true) {
        return error(501, "not_supported");
      }
      const [, name, id, decision] = memory;
      const mine = (p: MemoryProposal & { workspace: string }) =>
        p.workspace === workspace && p.agent === name;
      if (decision === undefined && method === "GET") {
        return Response.json({ proposals: proposals.filter(mine) });
      }
      if (method === "POST" && proposals.some((p) => mine(p) && p.id === Number(id))) {
        proposals = proposals.filter((p) => !(mine(p) && p.id === Number(id)));
        return new Response(null, { status: 204 });
      }
      return error(404, "not_found");
    }
    const one = /^\/v1\/agents\/([a-z0-9-]+)$/.exec(route);
    if (one !== null) {
      const name = one[1];
      const at = agents.findIndex((agent) => agent.workspace === workspace && agent.name === name);
      if (at < 0) {
        return error(404, "not_found");
      }
      if (method === "DELETE") {
        if (projects.some((p) => p.workspace === workspace && p.default === name)) {
          return error(409, "conflict");
        }
        agents = agents.filter((_, index) => index !== at);
        return new Response(null, { status: 204 });
      }
      if (method === "POST" && body !== null) {
        const before = agents[at] as Agent;
        const profile = {
          provider: String(body.provider ?? before.profile.provider),
          model: (body.model ?? null) as string | null,
          effort: (body.effort ?? null) as string | null,
        };
        const updated: Agent = {
          ...before,
          instructions: String(body.instructions ?? before.instructions),
          skills: (body.skills ?? before.skills) as string[],
          profile,
          max_parallel_runs: (body.max_parallel_runs ?? null) as number | null,
          talk: (body.talk ?? before.talk) as Agent["talk"],
          sandbox: {
            image: ((body.sandbox as { image?: string | null } | undefined)?.image ??
              before.sandbox.image) as string | null,
          },
          mcp_servers: (body.mcp_servers ?? before.mcp_servers) as Agent["mcp_servers"],
          egress: (body.egress ?? before.egress) as Agent["egress"],
          updated_at: "2026-12-11T10:00:00Z",
        };
        agents = agents.map((agent, index) => (index === at ? updated : agent));
        return Response.json(withAssignments([updated], projects)[0]);
      }
      return Response.json(withAssignments([agents[at] as Agent], projects)[0]);
    }
    const assignment =
      /^\/v1\/projects\/([a-z0-9-]+)\/(agents|default-agent)(?:\/([a-z0-9-]+))?$/.exec(route);
    if (assignment !== null) {
      const project = projects.find((p) => p.name === assignment[1]);
      if (project === undefined) {
        return error(404, "not_found");
      }
      const name = assignment[3] ?? String(body?.agent);
      if (method === "DELETE") {
        if (project.default === name) {
          return error(409, "conflict");
        }
        project.agents = project.agents.filter((agent) => agent !== name);
        return new Response(null, { status: 204 });
      }
      if (assignment[2] === "default-agent") {
        project.default = name;
      }
      if (!project.agents.includes(name)) {
        project.agents = [...project.agents, name];
      }
      const agent = agents.find((a) => a.workspace === project.workspace && a.name === name);
      return Response.json(withAssignments([agent as Agent], projects)[0]);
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
  return { sent, router, projects };
}

/** What jsdom lacks and the themed select, the dialogs and the sidebar ask the DOM for. */
export function polyfillDom(): void {
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.setPointerCapture ??= () => {};
  Element.prototype.releasePointerCapture ??= () => {};
  Element.prototype.scrollIntoView ??= () => {};
  class ResizeObserverStub {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  globalThis.ResizeObserver ??= ResizeObserverStub as unknown as typeof ResizeObserver;
  window.matchMedia = ((query: string) => ({
    matches: false,
    media: query,
    onchange: null,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
    dispatchEvent: () => true,
  })) as unknown as typeof window.matchMedia;
}
