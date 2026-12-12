import type { Page } from "@playwright/test";

type Json = Record<string, unknown>;

/** What a mocked orchestrator holds: the runtimes and the secrets with who can open each. */
export interface MockedSecrets {
  runtimes: { name: string; online: boolean; has_key: boolean }[];
  secrets: { scope: string; name: string; runtimes: string[]; updated_at: string }[];
}

/**
 * Answers the secrets routes of fogond from a fixture: a real encryption needs runtimes with keys, which a capture does
 * not. What is drawn is the point; the daemon's own tests cover the encryption. The rest of the kitchen still comes from
 * the real daemon.
 */
export async function mockSecrets(page: Page, state: MockedSecrets): Promise<void> {
  const view = (secret: MockedSecrets["secrets"][number]): Json => {
    const [kind = "", owner = ""] = secret.scope.split(":");
    return {
      ...secret,
      kind,
      owner,
      pending: state.runtimes
        .filter((runtime) => runtime.has_key && !secret.runtimes.includes(runtime.name))
        .map((runtime) => runtime.name),
      created_at: secret.updated_at,
    };
  };
  await page.route(/\/v1\/secrets(\/|\?|$)/, async (route) => {
    const method = route.request().method();
    if (method === "GET") {
      return route.fulfill({
        json: { runtimes: state.runtimes, secrets: state.secrets.map(view) },
      });
    }
    return route.fulfill({ status: 204 });
  });
}
