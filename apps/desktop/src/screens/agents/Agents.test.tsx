// @vitest-environment jsdom

import { cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fakeAgent, fakeProposal, mountFogond, polyfillDom, type Sent } from "./fake-fogond.tsx";

// The agents screen (S1, S12): the list, "New agent" from a template, the edit panel, the delete with its
// confirmation, and the workspace the human chose in the sidebar.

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

const demo = { name: "demo", workspace: "default", agents: ["reviewer"], default: "reviewer" };

const SEED = {
  agents: [
    fakeAgent("reviewer", "default", {
      template: "architect",
      instructions: "Read the pull request.",
      skills: ["qa"],
      profile: { provider: "claude-code", model: "opus", effort: "high" },
      max_parallel_runs: 2,
      talk: { enabled: true },
    }),
    fakeAgent("helper", "default"),
    fakeAgent("acme-helper", "acme"),
  ],
  projects: [demo, { name: "shop", workspace: "acme", agents: [], default: null }],
};

const writes = (sent: Sent[]) => sent.filter((request) => request.method !== "GET");

describe("the agents list", () => {
  it("shows each agent with its template, provider and model, and its projects", async () => {
    mountFogond("/agents", { ...SEED, projects: [{ ...demo, agents: ["reviewer", "helper"] }] });
    const table = await screen.findByRole("table", { name: "Agents" });
    const rows = await waitFor(() => {
      const found = within(table).getAllByRole("row").slice(1);
      expect(found).toHaveLength(2);
      return found;
    });
    const reviewer = rows.find((row) => within(row).queryByText("reviewer", { selector: "span" }));
    expect(reviewer?.textContent).toContain("claude-code · opus");
    expect(reviewer?.textContent).toContain("demo");
    const helper = rows.find((row) => within(row).queryByText("helper", { selector: "span" }));
    expect(helper?.textContent).toContain("generic");
    expect(screen.getByRole("link", { name: /reviewer/ }).getAttribute("href")).toBe(
      "/agents/reviewer",
    );
  });

  it("asks for the agents of the workspace and says what to do when there are none", async () => {
    const { sent } = mountFogond("/agents", { agents: [], projects: [] });
    expect(await screen.findByText("No agents yet")).toBeTruthy();
    expect(sent.map((r) => r.path)).toContain("/v1/agents?workspace=default");
  });

  it("is in the sidebar", async () => {
    mountFogond("/agents", SEED);
    const nav = await screen.findByRole("navigation", { name: "Kitchen" });
    expect(within(nav).getByRole("link", { name: "Agents" }).getAttribute("href")).toBe("/agents");
  });
});

describe("creating an agent from a template", () => {
  it("preselects the generic template and posts the name with it", async () => {
    const user = userEvent.setup();
    const { sent, router } = mountFogond("/agents", SEED);
    await screen.findByRole("table", { name: "Agents" });
    await user.click(screen.getByRole("button", { name: "New agent" }));
    const dialog = await screen.findByRole("dialog", { name: "New agent" });
    const template = await within(dialog).findByRole("combobox", { name: "Template" });
    expect(template.textContent).toContain("generic");
    expect(within(dialog).getByText("A general-purpose software agent.")).toBeTruthy();
    const submit = within(dialog).getByRole("button", { name: "Create agent" });
    expect((submit as HTMLButtonElement).disabled).toBe(true);

    await user.type(within(dialog).getByLabelText("Name"), "Bad Name");
    expect(within(dialog).getByText(/Use lowercase letters/)).toBeTruthy();
    await user.clear(within(dialog).getByLabelText("Name"));
    await user.type(within(dialog).getByLabelText("Name"), "writer");
    await user.click(submit);

    await waitFor(() => expect(router.state.location.pathname).toBe("/agents/writer"));
    expect(writes(sent)).toEqual([
      {
        method: "POST",
        path: "/v1/agents?workspace=default",
        body: { name: "writer", template: "generic" },
      },
    ]);
    expect(await screen.findByRole("region", { name: "writer" })).toBeTruthy();
  });

  it("posts another template when it is picked, and says when the name is taken", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents", SEED);
    await screen.findByRole("table", { name: "Agents" });
    await user.click(screen.getByRole("button", { name: "New agent" }));
    const dialog = await screen.findByRole("dialog", { name: "New agent" });
    await user.click(await within(dialog).findByRole("combobox", { name: "Template" }));
    await user.click(await screen.findByRole("option", { name: "reviewer" }));
    await user.type(within(dialog).getByLabelText("Name"), "helper");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));
    await within(dialog).findByText(/That name is taken/);
    expect(writes(sent)[0]?.body).toEqual({ name: "helper", template: "reviewer" });
  });
});

describe("editing an agent", () => {
  it("opens the agent's fields and saves what changed", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents/reviewer", SEED);
    const panel = await screen.findByRole("region", { name: "reviewer" });
    expect(within(panel).getByText("Created from the architect template")).toBeTruthy();
    const instructions = within(panel).getByLabelText("Instructions") as HTMLTextAreaElement;
    expect(instructions.value).toBe("Read the pull request.");
    expect((within(panel).getByLabelText("Skills") as HTMLInputElement).value).toBe("qa");
    expect((within(panel).getByLabelText("Model") as HTMLInputElement).value).toBe("opus");
    expect((within(panel).getByLabelText("Parallel runs") as HTMLInputElement).value).toBe("2");
    const save = within(panel).getByRole("button", { name: "Save changes" });
    expect((save as HTMLButtonElement).disabled).toBe(true);

    await user.clear(instructions);
    await user.type(instructions, "Review every PR.");
    await user.clear(within(panel).getByLabelText("Skills"));
    await user.type(within(panel).getByLabelText("Skills"), "qa, security");
    await user.clear(within(panel).getByLabelText("Model"));
    await user.click(within(panel).getByRole("radio", { name: "Medium" }));
    await user.clear(within(panel).getByLabelText("Parallel runs"));
    await user.click(within(panel).getByRole("radio", { name: "Off" }));
    await user.click(save);

    expect(await within(panel).findByText("Saved.")).toBeTruthy();
    expect(writes(sent)).toEqual([
      {
        method: "POST",
        path: "/v1/agents/reviewer?workspace=default",
        body: {
          instructions: "Review every PR.",
          skills: ["qa", "security"],
          provider: "claude-code",
          model: null,
          effort: "medium",
          max_parallel_runs: null,
          talk: { enabled: false },
          sandbox: { image: null },
        },
      },
    ]);
    // The list behind it shows the new model.
    const table = screen.getByRole("table", { name: "Agents" });
    await waitFor(() => expect(within(table).queryByText("claude-code · opus")).toBeNull());
  });

  it("says the user is not allowed, not that the orchestrator is down, on a 403", async () => {
    const user = userEvent.setup();
    mountFogond("/agents/reviewer", { ...SEED, forbidAgentWrites: true });
    const panel = await screen.findByRole("region", { name: "reviewer" });
    await user.type(within(panel).getByLabelText("Instructions"), " More.");
    await user.click(within(panel).getByRole("button", { name: "Save changes" }));
    expect(await within(panel).findByText("You are not allowed to edit this agent")).toBeTruthy();
    expect(within(panel).getByText(/does not allow this/)).toBeTruthy();
    expect(within(panel).queryByText(/did not answer|could not reach/)).toBeNull();
  });

  it("does not save a cap that is not a whole number", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents/reviewer", SEED);
    const panel = await screen.findByRole("region", { name: "reviewer" });
    const cap = within(panel).getByLabelText("Parallel runs");
    await user.clear(cap);
    await user.type(cap, "0");
    expect(within(panel).getByText(/whole number from 1/)).toBeTruthy();
    expect(
      (within(panel).getByRole("button", { name: "Save changes" }) as HTMLButtonElement).disabled,
    ).toBe(true);
    expect(writes(sent)).toEqual([]);
  });
});

describe("the sandbox image of an agent", () => {
  const withImage = {
    ...SEED,
    agents: [
      fakeAgent("reviewer", "default", { sandbox: { image: "fogon-sandbox:gpu" } }),
      fakeAgent("helper", "default"),
    ],
    projects: [demo],
  };

  it("shows the image of the agent, and the machine's own when it has none", async () => {
    mountFogond("/agents/reviewer", withImage);
    const panel = await screen.findByRole("region", { name: "reviewer" });
    const field = within(panel).getByLabelText("Sandbox image") as HTMLInputElement;
    expect(field.value).toBe("fogon-sandbox:gpu");
    cleanup();
    mountFogond("/agents/helper", withImage);
    const plain = await screen.findByRole("region", { name: "helper" });
    const none = within(plain).getByLabelText("Sandbox image") as HTMLInputElement;
    expect(none.value).toBe("");
    expect(none.placeholder).toBe("The machine's image");
    expect(within(plain).getByText(/next time the sandbox is idle/)).toBeTruthy();
  });

  it("saves a new image and clears it by emptying the field", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents/reviewer", withImage);
    const panel = await screen.findByRole("region", { name: "reviewer" });
    const field = within(panel).getByLabelText("Sandbox image");
    await user.clear(field);
    await user.type(field, "team/img:2");
    await user.click(within(panel).getByRole("button", { name: "Save changes" }));
    expect(await within(panel).findByText("Saved.")).toBeTruthy();
    expect(writes(sent)[0]?.body).toMatchObject({ sandbox: { image: "team/img:2" } });
    expect((within(panel).getByLabelText("Sandbox image") as HTMLInputElement).value).toBe(
      "team/img:2",
    );

    await user.clear(within(panel).getByLabelText("Sandbox image"));
    await user.click(within(panel).getByRole("button", { name: "Save changes" }));
    await waitFor(() => expect(writes(sent)).toHaveLength(2));
    expect(writes(sent)[1]?.body).toMatchObject({ sandbox: { image: null } });
  });

  it("does not save an image that is not one word", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents/reviewer", withImage);
    const panel = await screen.findByRole("region", { name: "reviewer" });
    const field = within(panel).getByLabelText("Sandbox image");
    for (const bad of ["two words", "-rm"]) {
      await user.clear(field);
      await user.type(field, bad);
      expect(within(panel).getByText(/one word/)).toBeTruthy();
      expect(
        (within(panel).getByRole("button", { name: "Save changes" }) as HTMLButtonElement).disabled,
      ).toBe(true);
    }
    expect(writes(sent)).toEqual([]);
  });
});

describe("the egress hosts of an agent", () => {
  const withHosts = {
    ...SEED,
    agents: [
      fakeAgent("reviewer", "default", { egress: { allow: ["registry.example.com"] } }),
      fakeAgent("helper", "default"),
    ],
    projects: [demo],
  };

  it("shows the hosts added to the agent and says what is allowed besides", async () => {
    mountFogond("/agents/reviewer", withHosts);
    const panel = await screen.findByRole("region", { name: "reviewer" });
    expect((within(panel).getByLabelText("Allowed hosts") as HTMLInputElement).value).toBe(
      "registry.example.com",
    );
    expect(within(panel).getByText(/the model API, the git host of the project/)).toBeTruthy();
  });

  it("saves the hosts as the whole list, sorted, and sends nothing when they did not change", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents/reviewer", withHosts);
    const panel = await screen.findByRole("region", { name: "reviewer" });
    await user.clear(within(panel).getByLabelText("Instructions"));
    await user.type(within(panel).getByLabelText("Instructions"), "New.");
    await user.click(within(panel).getByRole("button", { name: "Save changes" }));
    await waitFor(() => expect(writes(sent)).toHaveLength(1));
    expect(writes(sent)[0]?.body).not.toHaveProperty("egress");

    const field = within(panel).getByLabelText("Allowed hosts");
    await user.clear(field);
    await user.type(field, "B.example.com, *.cdn.example.org registry.example.com");
    await user.click(within(panel).getByRole("button", { name: "Save changes" }));
    await waitFor(() => expect(writes(sent)).toHaveLength(2));
    expect(writes(sent)[1]?.body).toMatchObject({
      egress: { allow: ["*.cdn.example.org", "b.example.com", "registry.example.com"] },
    });

    await user.clear(within(panel).getByLabelText("Allowed hosts"));
    await user.click(within(panel).getByRole("button", { name: "Save changes" }));
    await waitFor(() => expect(writes(sent)).toHaveLength(3));
    expect(writes(sent)[2]?.body).toMatchObject({ egress: { allow: [] } });
  });

  it("does not save a host that is a URL, has a port or is a bare wildcard", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents/helper", withHosts);
    const panel = await screen.findByRole("region", { name: "helper" });
    const field = within(panel).getByLabelText("Allowed hosts");
    for (const bad of ["https://evil.example/x", "host.example:80", "*.com"]) {
      await user.clear(field);
      await user.type(field, bad);
      expect(within(panel).getByText(/is not a host name/)).toBeTruthy();
      expect(
        (within(panel).getByRole("button", { name: "Save changes" }) as HTMLButtonElement).disabled,
      ).toBe(true);
    }
    expect(writes(sent)).toEqual([]);
  });
});

describe("the MCP servers of an agent", () => {
  const acme = {
    name: "acme",
    transport: "stdio" as const,
    command: "npx",
    args: ["-y", "@acme/mcp"],
    secrets: ["ACME_TOKEN"],
    tools: ["search"],
  };
  const withServers = {
    ...SEED,
    agents: [
      fakeAgent("reviewer", "default", { mcp_servers: [acme] }),
      fakeAgent("helper", "default"),
    ],
    projects: [demo],
  };

  it("shows fogon as always on, with no way to remove it, and the declared servers with their tools", async () => {
    mountFogond("/agents/reviewer", withServers);
    const panel = await screen.findByRole("region", { name: "reviewer" });
    const list = within(panel).getByRole("list", { name: "MCP servers" });
    expect(within(list).getByText("Always on")).toBeTruthy();
    expect(within(list).queryByRole("button", { name: "Remove fogon" })).toBeNull();
    expect(within(list).getByText("stdio npx -y @acme/mcp")).toBeTruthy();
    expect(within(list).getByText("search")).toBeTruthy();
    expect(within(list).getByText("ACME_TOKEN")).toBeTruthy();
  });

  it("adds a server, saves the whole list, and an untouched agent never sends it", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents/helper", withServers);
    const panel = await screen.findByRole("region", { name: "helper" });
    await user.type(within(panel).getByLabelText("Server name"), "docs");
    await user.click(within(panel).getByRole("radio", { name: "URL" }));
    await user.type(within(panel).getByLabelText("URL"), "https://docs.example.com/mcp");
    await user.type(within(panel).getByLabelText("Secrets"), "DOCS_KEY");
    await user.type(within(panel).getByLabelText("Allowed tools"), "read, list");
    await user.click(within(panel).getByRole("button", { name: "Add server" }));
    const list = within(panel).getByRole("list", { name: "MCP servers" });
    expect(within(list).getByText("http https://docs.example.com/mcp")).toBeTruthy();
    await user.click(within(panel).getByRole("button", { name: "Save changes" }));
    expect(await within(panel).findByText("Saved.")).toBeTruthy();
    expect(writes(sent)).toHaveLength(1);
    expect(writes(sent)[0]?.body).toMatchObject({
      mcp_servers: [
        {
          name: "docs",
          transport: "http",
          url: "https://docs.example.com/mcp",
          secrets: ["DOCS_KEY"],
          tools: ["read", "list"],
        },
      ],
    });
  });

  it("adds a stdio server with its arguments and install command", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents/helper", withServers);
    const panel = await screen.findByRole("region", { name: "helper" });
    await user.type(within(panel).getByLabelText("Server name"), "acme");
    await user.type(within(panel).getByLabelText("Command"), "npx");
    await user.type(within(panel).getByLabelText("Arguments"), "-y @acme/mcp");
    await user.type(within(panel).getByLabelText("Install command"), "npm i -g @acme/mcp");
    await user.type(within(panel).getByLabelText("Allowed tools"), "search");
    await user.click(within(panel).getByRole("button", { name: "Add server" }));
    await user.click(within(panel).getByRole("button", { name: "Save changes" }));
    await waitFor(() => expect(writes(sent)).toHaveLength(1));
    expect(writes(sent)[0]?.body).toMatchObject({
      mcp_servers: [
        {
          name: "acme",
          transport: "stdio",
          command: "npx",
          args: ["-y", "@acme/mcp"],
          install: "npm i -g @acme/mcp",
          tools: ["search"],
        },
      ],
    });
  });

  it("removes a server and saves the list without it", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents/reviewer", withServers);
    const panel = await screen.findByRole("region", { name: "reviewer" });
    await user.click(within(panel).getByRole("button", { name: "Remove acme" }));
    await user.click(within(panel).getByRole("button", { name: "Save changes" }));
    await waitFor(() => expect(writes(sent)).toHaveLength(1));
    expect(writes(sent)[0]?.body).toMatchObject({ mcp_servers: [] });
    expect(within(panel).queryByRole("button", { name: "Remove acme" })).toBeNull();
  });

  it("does not let fogon, a wildcard, an http url or a repeated name be added", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents/reviewer", withServers);
    const panel = await screen.findByRole("region", { name: "reviewer" });
    const name = within(panel).getByLabelText("Server name");
    const add = within(panel).getByRole("button", { name: "Add server" }) as HTMLButtonElement;
    await user.type(name, "fogon");
    expect(within(panel).getByText(/fogon is always present/)).toBeTruthy();
    expect(add.disabled).toBe(true);
    await user.clear(name);
    await user.type(name, "acme");
    expect(within(panel).getByText(/already has a server/)).toBeTruthy();
    await user.clear(name);
    await user.type(name, "other");
    await user.type(within(panel).getByLabelText("Command"), "npx");
    await user.type(within(panel).getByLabelText("Allowed tools"), "*");
    expect(within(panel).getByText(/no wildcard/)).toBeTruthy();
    expect(add.disabled).toBe(true);
    await user.clear(within(panel).getByLabelText("Allowed tools"));
    await user.click(within(panel).getByRole("radio", { name: "URL" }));
    await user.type(within(panel).getByLabelText("URL"), "http://example.com/mcp");
    expect(within(panel).getByText(/Use an https URL/)).toBeTruthy();
    expect(add.disabled).toBe(true);
    expect(writes(sent)).toEqual([]);
  });
});

describe("deleting an agent", () => {
  it("asks first, says what happens to its projects and tickets, then deletes", async () => {
    const user = userEvent.setup();
    const { sent, router } = mountFogond("/agents/helper", {
      ...SEED,
      projects: [{ ...demo, agents: ["reviewer", "helper"] }],
    });
    const panel = await screen.findByRole("region", { name: "helper" });
    await user.click(within(panel).getByRole("button", { name: "Delete agent" }));
    const dialog = await screen.findByRole("dialog", { name: "Delete helper?" });
    expect(dialog.textContent).toContain("taken off 1 project (demo)");
    expect(dialog.textContent).toContain("Tickets assigned to it lose their agent");
    // Nothing is sent until the confirmation.
    expect(writes(sent)).toEqual([]);

    await user.click(within(dialog).getByRole("button", { name: "Delete agent" }));
    await waitFor(() => expect(router.state.location.pathname).toBe("/agents"));
    expect(writes(sent)).toEqual([
      { method: "DELETE", path: "/v1/agents/helper?workspace=default", body: null },
    ]);
  });

  it("cancels without sending anything", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents/helper", SEED);
    const panel = await screen.findByRole("region", { name: "helper" });
    await user.click(within(panel).getByRole("button", { name: "Delete agent" }));
    const dialog = await screen.findByRole("dialog", { name: "Delete helper?" });
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(writes(sent)).toEqual([]);
  });

  it("says why a project's default agent cannot be deleted", async () => {
    const user = userEvent.setup();
    mountFogond("/agents/reviewer", SEED);
    const panel = await screen.findByRole("region", { name: "reviewer" });
    await user.click(within(panel).getByRole("button", { name: "Delete agent" }));
    const dialog = await screen.findByRole("dialog", { name: "Delete reviewer?" });
    await user.click(within(dialog).getByRole("button", { name: "Delete agent" }));
    expect(
      await within(dialog).findByText(/Make another agent the default of demo first/),
    ).toBeTruthy();
  });
});

describe("the workspace", () => {
  it("lists and creates in the workspace chosen in the sidebar", async () => {
    window.localStorage.setItem("fogon.workspace", "acme");
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents", { ...SEED, workspaces: ["default", "acme"] });
    const table = await screen.findByRole("table", { name: "Agents" });
    await within(table).findByText("acme-helper");
    expect(within(table).queryByText("reviewer")).toBeNull();
    expect(sent.map((r) => r.path)).toContain("/v1/agents?workspace=acme");

    await user.click(screen.getByRole("button", { name: "New agent" }));
    const dialog = await screen.findByRole("dialog", { name: "New agent" });
    await user.type(await within(dialog).findByLabelText("Name"), "ops");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));
    await waitFor(() => expect(writes(sent)).toHaveLength(1));
    expect(writes(sent)[0]?.path).toBe("/v1/agents?workspace=acme");
  });

  it("follows a switch of workspace", async () => {
    const user = userEvent.setup();
    mountFogond("/agents", { ...SEED, workspaces: ["default", "acme"] });
    const table = await screen.findByRole("table", { name: "Agents" });
    await within(table).findByText("reviewer");
    await user.click(await screen.findByRole("combobox", { name: "Workspace" }));
    await user.click(await screen.findByRole("option", { name: "acme" }));
    await within(screen.getByRole("table", { name: "Agents" })).findByText("acme-helper");
    expect(
      within(screen.getByRole("table", { name: "Agents" })).queryByText("reviewer"),
    ).toBeNull();
  });
});

describe("the memory an agent proposed", () => {
  const PROPOSALS = [
    fakeProposal(1, "reviewer", "Check the migration plan before anything else."),
    fakeProposal(2, "reviewer", "Ask for the rollback plan.", { ticket: "DEMO-4" }),
    fakeProposal(3, "helper", "A note of another agent."),
    fakeProposal(4, "reviewer", "A note of another workspace.", { workspace: "acme" }),
  ];

  it("lists what this agent proposed, with the ticket each came from, and nothing else", async () => {
    const { sent } = mountFogond("/agents/reviewer", { ...SEED, proposals: PROPOSALS });
    const panel = await screen.findByRole("region", { name: "reviewer" });
    const list = await within(panel).findByRole("list", { name: "Memory proposals" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows).toHaveLength(2);
    expect(rows[0]?.textContent).toContain("Check the migration plan before anything else.");
    expect(rows[0]?.textContent).toContain("DEMO-1");
    expect(rows[1]?.textContent).toContain("DEMO-4");
    expect(within(panel).queryByText("A note of another agent.")).toBeNull();
    expect(sent.map((r) => r.path)).toContain(
      "/v1/agents/reviewer/memory/proposals?workspace=default",
    );
  });

  it("approves one proposal: it is sent to the daemon and leaves the list", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents/reviewer", { ...SEED, proposals: PROPOSALS });
    const panel = await screen.findByRole("region", { name: "reviewer" });
    const list = await within(panel).findByRole("list", { name: "Memory proposals" });
    await user.click(within(list).getAllByRole("button", { name: /Approve/ })[0] as HTMLElement);
    await waitFor(() =>
      expect(within(list).queryByText("Check the migration plan before anything else.")).toBeNull(),
    );
    expect(writes(sent)).toEqual([
      {
        method: "POST",
        path: "/v1/agents/reviewer/memory/proposals/1/approve?workspace=default",
        body: {},
      },
    ]);
    expect(within(list).getByText("Ask for the rollback plan.")).toBeTruthy();
  });

  it("rejects one proposal the same way", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/agents/reviewer", { ...SEED, proposals: PROPOSALS });
    const panel = await screen.findByRole("region", { name: "reviewer" });
    const list = await within(panel).findByRole("list", { name: "Memory proposals" });
    await user.click(within(list).getAllByRole("button", { name: /Reject/ })[1] as HTMLElement);
    await waitFor(() => expect(within(list).queryByText("Ask for the rollback plan.")).toBeNull());
    expect(writes(sent).map((r) => r.path)).toEqual([
      "/v1/agents/reviewer/memory/proposals/2/reject?workspace=default",
    ]);
  });

  it("says when nothing waits, and when the memory is on another machine", async () => {
    mountFogond("/agents/helper", { ...SEED, proposals: [] });
    const panel = await screen.findByRole("region", { name: "helper" });
    expect(await within(panel).findByText("Nothing waiting for you")).toBeTruthy();
    cleanup();
    mountFogond("/agents/helper", { ...SEED, remoteMemory: true });
    const remote = await screen.findByRole("region", { name: "helper" });
    expect(
      await within(remote).findByText(/memory is on the orchestrator's own machine/),
    ).toBeTruthy();
  });
});
