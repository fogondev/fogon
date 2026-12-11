import {
  type ClientState,
  type ConnectionProvider,
  type ConnectionResult,
  createClient,
  type FogondClient,
} from "@fogon/fogond-client";
import { createContext, type ReactNode, useContext, useEffect, useSyncExternalStore } from "react";

/** The shell's answer when the webview runs in a browser with no Tauri and no test provider. */
const noShell: ConnectionProvider = async () => ({ status: "not_running", reason: "no_shell" });

/** Asks the Tauri command; the only place the webview learns the daemon's URL and token. */
const tauriProvider: ConnectionProvider = async () => {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke("fogond_connection");
};

/** Asks the shell to find or start `fogond`; it answers like `fogond_connection`. */
export type FogondStarter = () => Promise<ConnectionResult>;

/** The Tauri command that starts the daemon. Only the shell can: a browser has no starter. */
const tauriStarter: FogondStarter = async () => {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke("fogond_start");
};

/** The starter of this build: the command in the Tauri shell, none in a browser. */
export function pickStarter(): FogondStarter | null {
  return "__TAURI_INTERNALS__" in window ? tauriStarter : null;
}

/**
 * Picks the connection provider. In the Tauri shell it is the command; in a browser, the test provider exists only
 * in `e2e` builds (the release build drops the branch, and the string with it).
 */
export async function pickProvider(): Promise<ConnectionProvider> {
  if ("__TAURI_INTERNALS__" in window) {
    return tauriProvider;
  }
  if (import.meta.env.MODE === "e2e") {
    return (await import("./e2e-provider.ts")).e2eProvider;
  }
  return noShell;
}

/** The app's client: it asks the provider lazily, so the provider can be picked at start. */
export function createAppClient(): FogondClient {
  return createClient({
    provider: async () => (await pickProvider())(),
  });
}

const FogondContext = createContext<FogondClient | null>(null);
const StarterContext = createContext<FogondStarter | null>(null);

/** Gives the screens the client of `fogond` and connects it. */
export function FogondProvider({
  client,
  start,
  children,
}: {
  client: FogondClient;
  /** Starts the daemon when none is live; defaults to the shell's command, and is none outside the shell. */
  start?: FogondStarter | null;
  children: ReactNode;
}) {
  // The app connects at start (N1: the first call of the provider), whatever screen it opens on.
  useEffect(() => {
    void client.connect();
  }, [client]);
  const starter = start === undefined ? pickStarter() : start;
  return (
    <FogondContext.Provider value={client}>
      <StarterContext.Provider value={starter}>{children}</StarterContext.Provider>
    </FogondContext.Provider>
  );
}

/** The client of `fogond`. */
export function useFogond(): FogondClient {
  const client = useContext(FogondContext);
  if (client === null) {
    throw new Error("useFogond needs a FogondProvider");
  }
  return client;
}

/** Starts the daemon, or null where the app cannot (a browser). */
export function useFogondStarter(): FogondStarter | null {
  return useContext(StarterContext);
}

/** The connection state, re-rendering on change. It never carries the token. */
export function useConnectionState(): ClientState {
  const client = useFogond();
  return useSyncExternalStore(client.subscribe, client.state);
}

/**
 * Why the kitchen's destinations are off, or `null` while they work. They need a running fogond out of setup;
 * while the app is still looking for it they stay live, so a normal start does not flash them off.
 */
export function useKitchenClosed(): string | null {
  const state = useConnectionState();
  if (state.kind === "connected") {
    return state.setupMode ? "Set up the kitchen first" : null;
  }
  return state.kind === "connecting" ? null : "Start fogond first";
}
