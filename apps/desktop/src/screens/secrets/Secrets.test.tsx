// @vitest-environment jsdom

import { cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { type FakeSecret, mountFogond, polyfillDom, type Sent } from "../agents/fake-fogond.tsx";

// The secrets screen (S6, D143): what each secret belongs to, the runtimes that cannot open it yet (pending), the
// masked form that sends the value once and forgets it, and the delete with its confirmation.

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

const VALUE = "hunter2-plaintext-value";

const demo = { name: "demo", workspace: "default", agents: [], default: null };

/** `alpha` holds both secrets; `beta` registered later and has a key; `gamma` has no key. */
const SEED = {
  projects: [demo],
  secretRuntimes: [
    { name: "alpha", has_key: true },
    { name: "beta", has_key: true },
    { name: "gamma", has_key: false },
  ],
  secrets: [
    { workspace: "default", scope: "project:demo", name: "API_KEY", runtimes: ["alpha"] },
    {
      workspace: "default",
      scope: "agent:reviewer",
      name: "GH_TOKEN",
      runtimes: ["alpha", "beta"],
    },
  ] satisfies FakeSecret[],
};

const writes = (sent: Sent[]) => sent.filter((request) => request.method !== "GET");

async function rowOf(name: string) {
  const table = await screen.findByRole("table", { name: "Secrets" });
  return waitFor(() => {
    const row = within(table)
      .getAllByRole("row")
      .find((candidate) => within(candidate).queryByText(name, { selector: "span" }));
    expect(row).toBeTruthy();
    return row as HTMLElement;
  });
}

describe("the secrets list", () => {
  it("says which runtimes a secret is pending for and which secrets are ready", async () => {
    mountFogond("/secrets", SEED);
    const pending = await rowOf("API_KEY");
    expect(pending.textContent).toContain("Pending for beta");
    expect(pending.textContent).toContain("project demo");
    const ready = await rowOf("GH_TOKEN");
    expect(ready.textContent).toContain("Ready");
    expect(ready.textContent).not.toContain("Pending");
    // A runtime without a key is not pending: nothing can be encrypted to it yet.
    expect(document.body.textContent).not.toContain("Pending for beta, gamma");
    expect(screen.getByText("1 secret is pending for a runtime")).toBeTruthy();
  });

  it("asks for the secrets of the workspace and shows the runtimes with and without a key", async () => {
    const { sent } = mountFogond("/secrets", SEED);
    await rowOf("API_KEY");
    expect(sent.map((request) => request.path)).toContain("/v1/secrets");
    const runtimes = screen.getByRole("list", { name: "Runtimes" });
    expect(within(runtimes).getByText("No key yet: run `fogon runtime key` on it")).toBeTruthy();
  });

  it("puts a count in the sidebar while a secret is pending", async () => {
    mountFogond("/secrets", SEED);
    const nav = await screen.findByRole("navigation", { name: "Kitchen" });
    const link = within(nav).getByRole("link", { name: /Secrets/ });
    expect(link.getAttribute("href")).toBe("/secrets");
    await waitFor(() => expect(link.textContent).toContain("1 secret pending for a runtime"));
  });

  it("has no badge when every secret is ready", async () => {
    mountFogond("/secrets", {
      ...SEED,
      secrets: [
        {
          workspace: "default",
          scope: "project:demo",
          name: "API_KEY",
          runtimes: ["alpha", "beta"],
        },
      ],
    });
    await rowOf("API_KEY");
    const nav = screen.getByRole("navigation", { name: "Kitchen" });
    expect(within(nav).getByRole("link", { name: /Secrets/ }).textContent).not.toContain("pending");
  });

  it("explains that secrets need a remote orchestrator in local mode", async () => {
    mountFogond("/secrets", { ...SEED, localSecrets: true });
    expect(await screen.findByText("Secrets need a remote orchestrator")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "New secret" })).toBeNull();
  });

  it("says what to do when there are none", async () => {
    mountFogond("/secrets", { ...SEED, secrets: [] });
    expect(await screen.findByText("No secrets yet")).toBeTruthy();
  });
});

describe("setting a secret", () => {
  it("masks the value, sends it once for every runtime with a key and forgets it", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/secrets", { ...SEED, secrets: [] });
    await user.click(await screen.findByRole("button", { name: "New secret" }));
    const dialog = await screen.findByRole("dialog", { name: "New secret" });
    const field = within(dialog).getByLabelText("Value") as HTMLInputElement;
    expect(field.type).toBe("password");
    await user.type(within(dialog).getByLabelText("Name"), "DB_URL");
    await user.type(field, VALUE);
    // gamma has no key: it cannot be ticked.
    expect(
      (within(dialog).getByRole("checkbox", { name: /gamma/ }) as HTMLInputElement).disabled,
    ).toBe(true);
    await user.click(within(dialog).getByRole("button", { name: "Set secret" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const [write] = writes(sent);
    expect(write?.path).toBe("/v1/secrets");
    expect(write?.method).toBe("POST");
    // Every runtime with a key is the default, so the body names none.
    expect(write?.body).toEqual({ scope: "project:demo", name: "DB_URL", value: VALUE });
    // The value is nowhere on the page, nor in any later request.
    expect(document.body.textContent).not.toContain(VALUE);
    expect(JSON.stringify(sent.filter((r) => r !== write))).not.toContain(VALUE);

    // Opening the form again starts empty.
    await user.click(screen.getByRole("button", { name: "New secret" }));
    const again = await screen.findByRole("dialog", { name: "New secret" });
    expect((within(again).getByLabelText("Value") as HTMLInputElement).value).toBe("");
  });

  it("encrypts only to the runtimes that stay ticked", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/secrets", { ...SEED, secrets: [] });
    await user.click(await screen.findByRole("button", { name: "New secret" }));
    const dialog = await screen.findByRole("dialog", { name: "New secret" });
    await user.type(within(dialog).getByLabelText("Name"), "TOKEN");
    await user.type(within(dialog).getByLabelText("Value"), VALUE);
    await user.click(within(dialog).getByRole("checkbox", { name: /beta/ }));
    await user.click(within(dialog).getByRole("button", { name: "Set secret" }));
    await waitFor(() => expect(writes(sent)).toHaveLength(1));
    expect(writes(sent)[0]?.body).toEqual({
      scope: "project:demo",
      name: "TOKEN",
      value: VALUE,
      runtimes: ["alpha"],
    });
  });

  it("refuses a name the daemon would refuse before anything is sent", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/secrets", { ...SEED, secrets: [] });
    await user.click(await screen.findByRole("button", { name: "New secret" }));
    const dialog = await screen.findByRole("dialog", { name: "New secret" });
    await user.type(within(dialog).getByLabelText("Name"), "FOGON_X");
    await user.type(within(dialog).getByLabelText("Value"), VALUE);
    expect(
      (within(dialog).getByRole("button", { name: "Set secret" }) as HTMLButtonElement).disabled,
    ).toBe(true);
    expect(within(dialog).getByText(/never FOGON_/)).toBeTruthy();
    expect(writes(sent)).toEqual([]);
  });

  it("sets a pending secret again for the runtimes that cannot open it, and the list follows", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/secrets", SEED);
    const row = await rowOf("API_KEY");
    await user.click(within(row).getByRole("button", { name: "Set for pending" }));
    const dialog = await screen.findByRole("dialog", { name: "Set API_KEY again" });
    // Scope and name are fixed; every runtime with a key is ticked, the pending one included.
    expect(within(dialog).queryByLabelText("Name")).toBeNull();
    expect(
      (within(dialog).getByRole("checkbox", { name: /beta/ }) as HTMLInputElement).checked,
    ).toBe(true);
    await user.type(within(dialog).getByLabelText("Value"), VALUE);
    await user.click(within(dialog).getByRole("button", { name: "Set again" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(writes(sent)[0]?.body).toEqual({ scope: "project:demo", name: "API_KEY", value: VALUE });
    await waitFor(async () => expect((await rowOf("API_KEY")).textContent).toContain("Ready"));
    expect(screen.queryByText(/pending for a runtime/)).toBeNull();
  });

  it("warns that a runtime left unticked loses a secret set again", async () => {
    const user = userEvent.setup();
    mountFogond("/secrets", SEED);
    const row = await rowOf("API_KEY");
    await user.click(within(row).getByRole("button", { name: "Set for pending" }));
    const dialog = await screen.findByRole("dialog", { name: "Set API_KEY again" });
    expect(within(dialog).queryByText(/lose it/)).toBeNull();
    await user.click(within(dialog).getByRole("checkbox", { name: /beta/ }));
    expect(within(dialog).getByText(/beta will lose it/)).toBeTruthy();
  });
});

describe("deleting a secret", () => {
  it("asks first, and a cancel sends nothing", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/secrets", SEED);
    const row = await rowOf("GH_TOKEN");
    await user.click(within(row).getByRole("button", { name: "Delete GH_TOKEN" }));
    const dialog = await screen.findByRole("dialog", { name: "Delete GH_TOKEN?" });
    expect(dialog.textContent).toContain("agent reviewer");
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(writes(sent)).toEqual([]);
    expect(await rowOf("GH_TOKEN")).toBeTruthy();
  });

  it("deletes it after the confirmation and the list loses it", async () => {
    const user = userEvent.setup();
    const { sent } = mountFogond("/secrets", SEED);
    const row = await rowOf("GH_TOKEN");
    await user.click(within(row).getByRole("button", { name: "Delete GH_TOKEN" }));
    const dialog = await screen.findByRole("dialog", { name: "Delete GH_TOKEN?" });
    await user.click(within(dialog).getByRole("button", { name: "Delete secret" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(writes(sent).map((r) => `${r.method} ${r.path}`)).toEqual([
      "DELETE /v1/secrets/agent%3Areviewer/GH_TOKEN",
    ]);
    await waitFor(() => expect(screen.queryByText("GH_TOKEN")).toBeNull());
  });
});
