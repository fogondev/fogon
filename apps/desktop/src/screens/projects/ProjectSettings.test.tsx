// @vitest-environment jsdom

import { cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fakeAgent, mountFogond, polyfillDom, type Sent } from "../agents/fake-fogond.tsx";

// A project's settings (S1): the workspace's agents, which of them work on the project, and which one is its default.

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

beforeEach(() => {
  polyfillDom();
  window.localStorage.clear();
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

const agents = () => [
  fakeAgent("lead", "default", { template: "generic" }),
  fakeAgent("helper", "default"),
  fakeAgent("acme-helper", "acme"),
];

const projects = () => [
  { name: "demo", workspace: "default", agents: ["lead"], default: "lead" },
  { name: "shop", workspace: "acme", agents: [], default: null },
];

const writes = (sent: Sent[]) => sent.filter((request) => request.method !== "GET");

/** The row of an agent in the project's list. */
async function rowOf(name: string): Promise<HTMLElement> {
  const list = await screen.findByRole("list", { name: "Agents of the project" });
  return await waitFor(() => {
    const row = within(list).getByText(name).closest("li");
    expect(row).not.toBeNull();
    return row as HTMLElement;
  });
}

describe("a project's agents", () => {
  it("lists the workspace's agents with the assigned ones and the default marked", async () => {
    mountFogond("/projects/demo", { agents: agents(), projects: projects() });
    const lead = await rowOf("lead");
    expect(within(lead).getByText("Default")).toBeTruthy();
    expect(within(lead).getByRole("button", { name: "Unassign lead" })).toBeTruthy();
    const helper = await rowOf("helper");
    expect(within(helper).getByRole("button", { name: "Assign helper" })).toBeTruthy();
    expect(within(helper).queryByText("Default")).toBeNull();
    expect(screen.queryByText("acme-helper")).toBeNull();
  });

  it("the default agent cannot be unassigned from here", async () => {
    mountFogond("/projects/demo", { agents: agents(), projects: projects() });
    const lead = await rowOf("lead");
    expect(
      (within(lead).getByRole("button", { name: "Unassign lead" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });

  it("assigns an agent and takes it off again", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/projects/demo", { agents: agents(), projects: projects() });
    const helper = await rowOf("helper");
    await user.click(within(helper).getByRole("button", { name: "Assign helper" }));
    expect(
      await within(await rowOf("helper")).findByRole("button", { name: "Unassign helper" }),
    ).toBeTruthy();
    await user.click(
      within(await rowOf("helper")).getByRole("button", { name: "Unassign helper" }),
    );
    expect(
      await within(await rowOf("helper")).findByRole("button", { name: "Assign helper" }),
    ).toBeTruthy();
    expect(writes(sent)).toEqual([
      { method: "POST", path: "/v1/projects/demo/agents", body: { agent: "helper" } },
      { method: "DELETE", path: "/v1/projects/demo/agents/helper", body: null },
    ]);
  });

  it("makes another agent the default, which assigns it too", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/projects/demo", { agents: agents(), projects: projects() });
    const helper = await rowOf("helper");
    await user.click(within(helper).getByRole("button", { name: "Make helper the default" }));
    await waitFor(() => expect(screen.getAllByText("Default")).toHaveLength(1));
    expect(within(await rowOf("helper")).getByText("Default")).toBeTruthy();
    expect(writes(sent)).toEqual([
      { method: "POST", path: "/v1/projects/demo/default-agent", body: { agent: "helper" } },
    ]);
    // The former default is still assigned and can now be taken off.
    expect(
      (
        within(await rowOf("lead")).getByRole("button", {
          name: "Unassign lead",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(false);
  });

  it("offers the agents of the project's own workspace", async () => {
    const { sent } = mountFogond("/projects/shop", { agents: agents(), projects: projects() });
    await rowOf("acme-helper");
    expect(screen.queryByText("lead")).toBeNull();
    expect(sent.map((r) => r.path)).toContain("/v1/agents?workspace=acme");
  });

  it("says what to do when the workspace has no agent", async () => {
    mountFogond("/projects/demo", { agents: [], projects: projects() });
    expect(await screen.findByText("No agents in this workspace")).toBeTruthy();
    expect(screen.getByRole("link", { name: "Go to Agents" }).getAttribute("href")).toBe("/agents");
  });

  it("is reached from the project's chat", async () => {
    mountFogond("/chat/demo", { agents: agents(), projects: projects() });
    const link = await screen.findByRole("link", { name: "Settings" });
    expect(link.getAttribute("href")).toBe("/projects/demo");
  });
});
