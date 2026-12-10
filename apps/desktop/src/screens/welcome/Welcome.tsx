import { Ember, Wordmark } from "@fogon/brand";
import { Button, CodeSnippet, PageTitle } from "@fogon/ui";
import { type ReactNode, useCallback, useEffect, useRef, useState } from "react";
import { Navigate } from "react-router";
import { useConnectionState, useFogond, useFogondStarter } from "../../app/connection.tsx";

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

/** The command that sets up the kitchen: Multica, the sign-in and factory.yaml. */
export const INIT_COMMAND = "fogon init";

interface FrameProps {
  /** Ember, in the face of the moment. */
  media: ReactNode;
  title: string;
  /** What it means, in one or two short lines. */
  description?: ReactNode;
  children?: ReactNode;
}

/**
 * The first screen a person sees: one centered column (480 px) with Ember, what is going on and the one way
 * forward, and the wordmark quietly at the foot. Centered in the pane, it scrolls when the window is short.
 */
function Frame({ media, title, description, children }: FrameProps) {
  return (
    <main className="flex min-h-full flex-col items-center px-(--fogon-page-gutter)">
      <div className="flex w-full max-w-120 flex-1 flex-col items-center justify-center gap-6 py-12 text-center">
        <div className="flex shrink-0">{media}</div>
        <div className="flex flex-col items-center gap-2">
          <PageTitle className="text-balance">{title}</PageTitle>
          {description === undefined ? null : (
            <div className="text-body text-pretty text-ink-muted">{description}</div>
          )}
        </div>
        {children === undefined ? null : (
          <div className="flex w-full flex-col items-center gap-4">{children}</div>
        )}
      </div>
      <footer className="flex shrink-0 justify-center pb-8 text-ink-faint">
        <Wordmark size={64} />
      </footer>
    </main>
  );
}

/** A command to run, with what it is for above it. */
function Command({ lead, code, copyLabel }: { lead: string; code: string; copyLabel: string }) {
  return (
    <div className="flex w-full max-w-sm flex-col gap-2 text-left">
      <p className="text-body-sm text-ink-muted">{lead}</p>
      <CodeSnippet code={code} copyLabel={copyLabel} />
    </div>
  );
}

/** One step of a short setup: its number, what to do, and the command for it. */
function Step({ number, lead, children }: { number: number; lead: string; children?: ReactNode }) {
  return (
    <li className="flex gap-3">
      <span
        aria-hidden
        className="grid size-5 shrink-0 place-items-center rounded-full bg-surface-raised text-caption font-medium text-ink-muted tabular-nums"
      >
        {number}
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <p className="text-body-sm text-ink-muted">{lead}</p>
        {children}
      </div>
    </li>
  );
}

/** A line that says the screen keeps looking on its own, so nobody reloads it. */
function Watching() {
  return (
    <p className="text-label text-ink-faint">
      This screen connects on its own as soon as fogond answers.
    </p>
  );
}

/** The welcome screen: looking for the daemon, not running (with the command), or an incompatible daemon. */
export function Welcome() {
  const client = useFogond();
  const state = useConnectionState();
  const starter = useFogondStarter();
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
    return <Navigate to="/chat" replace />;
  }
  if (state.kind === "connected") {
    return (
      <Frame
        media={<Ember station="chief-of-staff" face="sleepy" size={88} />}
        title="Fogón has no kitchen set up yet"
        description="One command connects Multica, signs you in and writes factory.yaml."
      >
        <ol className="flex w-full max-w-sm flex-col gap-4 text-left">
          <Step number={1} lead="In a terminal, set up the kitchen:">
            <CodeSnippet code={INIT_COMMAND} copyLabel="Copy the command" />
          </Step>
          <Step number={2} lead="Then restart fogond: it reads the kitchen when it starts." />
        </ol>
      </Frame>
    );
  }
  if (state.kind === "incompatible") {
    return (
      <Frame
        media={<Ember station="chief-of-staff" face="worried" size={88} />}
        title={`This fogond speaks API ${state.contractVersion}; this app needs 1.x`}
        description="Update Fogón and its daemon to matching versions."
      />
    );
  }
  if (state.kind === "not_running" && starting) {
    return (
      <Frame
        media={<Ember state="working" size={88} />}
        title="Starting fogond…"
        description="The kitchen opens as soon as it is ready."
      />
    );
  }
  if (state.kind === "not_running") {
    return (
      <Frame
        media={<Ember station="chief-of-staff" face="worried" size={88} />}
        title="Fogón needs its daemon"
        description={<p>{reasonText(startReason ?? state.reason)}</p>}
      >
        {starter !== null && (
          <Button variant="primary" onClick={() => void startDaemon()}>
            Start fogond
          </Button>
        )}
        {startReason !== null && (
          <Command lead="Its output is in" code={FOGOND_LOG} copyLabel="Copy the log path" />
        )}
        <Command
          lead={starter === null ? "Start it in a terminal:" : "Or start it in a terminal:"}
          code={FOGOND_COMMAND}
          copyLabel="Copy"
        />
        <Watching />
      </Frame>
    );
  }
  return (
    <Frame
      media={<Ember face="sleepy" size={88} />}
      title="Welcome to Fogón"
      description="Lighting the stove…"
    />
  );
}
