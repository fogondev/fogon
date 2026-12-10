import { Ember } from "@fogon/brand";
import { Button, Notice, PageTitle } from "@fogon/ui";
import { type ReactNode, useCallback, useEffect, useRef, useState } from "react";
import { Navigate } from "react-router";
import { useConnectionState, useFogond, useFogondStarter } from "../../app/connection.tsx";
import { DEFAULT_PROJECT } from "../../app/params.ts";

/** How often the welcome screen asks again while there is no daemon. */
export const RETRY_MS = 2000;

/** The command that starts the daemon. */
export const FOGOND_COMMAND = "fogond";

/** Where the daemon's output goes when the app starts it. */
export const FOGOND_LOG = "~/.fogon/fogond.log";

/** The reasons for which the app may start the daemon: there is none, or the last one is gone. */
const STARTABLE = new Set(["missing_file", "stale_connection_file"]);

/** The reason codes of `fogond_connection` (and of the client) in plain words. */
export function reasonText(reason: string): string {
  switch (reason) {
    case "missing_file":
    case "no_shell":
      return "Fogón's daemon is not running.";
    case "stale_connection_file":
      return "The last daemon is gone, or the connection file does not belong to it.";
    case "unsafe_file":
    case "too_large":
    case "bad_schema":
    case "bad_url":
    case "bad_token":
    case "unreadable":
      return "The daemon's connection file looks wrong, so the app did not use it.";
    case "unauthorized":
      return "The daemon did not accept the app's session.";
    case "binary_not_found":
      return "The app did not find fogond in ~/.cargo/bin, /opt/homebrew/bin or /usr/local/bin.";
    case "untrusted_binary":
      return "The app found fogond but did not start it: it must be a file of yours that nobody else can write.";
    case "start_failed":
      return "The app started fogond and it stopped right away.";
    case "start_timeout":
      return "The app started fogond and it did not get ready in time.";
    default:
      return "The app cannot reach the daemon.";
  }
}

function Frame({ children }: { children: ReactNode }) {
  return (
    <main className="mx-auto flex max-w-lg flex-col items-center gap-4 p-12 text-center">
      <PageTitle>Welcome to Fogón</PageTitle>
      {children}
    </main>
  );
}

/** The welcome screen: looking for the daemon, not running (with the command), or an incompatible daemon. */
export function Welcome() {
  const client = useFogond();
  const state = useConnectionState();
  const starter = useFogondStarter();
  const [copied, setCopied] = useState(false);
  const [starting, setStarting] = useState(false);
  const [startReason, setStartReason] = useState<string | null>(null);
  const autoTried = useRef(false);
  const searching = state.kind !== "connected" && state.kind !== "incompatible";

  useEffect(() => {
    if (!searching) {
      return;
    }
    const retry = () => void client.connect();
    const timer = window.setInterval(retry, RETRY_MS);
    window.addEventListener("focus", retry);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", retry);
    };
  }, [client, searching]);

  const startDaemon = useCallback(async () => {
    if (starter === null) {
      return;
    }
    setStarting(true);
    setStartReason(null);
    try {
      const result = await starter();
      if (result.status === "ok") {
        await client.connect();
      } else {
        setStartReason(result.reason);
      }
    } catch {
      setStartReason("start_failed");
    } finally {
      setStarting(false);
    }
  }, [client, starter]);

  // Once per launch, when there is no live daemon, the app lights it: the user opens the app and it works.
  const startable = state.kind === "not_running" && STARTABLE.has(state.reason);
  useEffect(() => {
    if (startable && starter !== null && !autoTried.current) {
      autoTried.current = true;
      void startDaemon();
    }
  }, [startable, starter, startDaemon]);

  if (state.kind === "connected" && !state.setupMode) {
    return <Navigate to={`/chat/${DEFAULT_PROJECT}`} replace />;
  }
  if (state.kind === "connected") {
    return (
      <Frame>
        <p className="text-ink-muted">Fogón has no kitchen set up yet. The checks come next.</p>
      </Frame>
    );
  }
  if (state.kind === "incompatible") {
    return (
      <Frame>
        <Notice title={`This fogond speaks API ${state.contractVersion}; this app needs 1.x`}>
          Update Fogón and its daemon to matching versions.
        </Notice>
      </Frame>
    );
  }
  if (state.kind === "not_running" && starting) {
    return (
      <Frame>
        <Ember face="sleepy" size={72} />
        <p className="text-ink-muted">Starting fogond…</p>
      </Frame>
    );
  }
  if (state.kind === "not_running") {
    return (
      <Frame>
        <Ember station="chief-of-staff" face="worried" size={72} />
        <p>{reasonText(startReason ?? state.reason)}</p>
        {startReason !== null && (
          <p className="text-ink-muted">
            Its output is in <code className="font-mono">{FOGOND_LOG}</code>.
          </p>
        )}
        {starter !== null && (
          <Button size="sm" onClick={() => void startDaemon()}>
            Start fogond
          </Button>
        )}
        <p className="text-ink-muted">Or start it in a terminal:</p>
        <div className="flex items-center gap-2">
          <code className="rounded-control bg-surface-raised px-3 py-1 font-mono">
            {FOGOND_COMMAND}
          </code>
          <Button
            size="sm"
            onClick={() => {
              void navigator.clipboard.writeText(FOGOND_COMMAND).then(() => setCopied(true));
            }}
          >
            {copied ? "Copied" : "Copy"}
          </Button>
        </div>
      </Frame>
    );
  }
  return (
    <Frame>
      <Ember face="sleepy" size={72} />
      <p className="text-ink-muted">Lighting the stove…</p>
    </Frame>
  );
}
