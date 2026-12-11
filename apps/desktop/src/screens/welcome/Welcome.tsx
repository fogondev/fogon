import { Ember, FogonMark, Wordmark } from "@fogon/brand";
import { Button, CodeSnippet, InlineCode, PageTitle, SectionHeading, Step, Steps } from "@fogon/ui";
import { Check, CircleDashed, X } from "lucide-react";
import {
  type CSSProperties,
  type ReactNode,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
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

/** One line of "Checking your stove": what is checked, how it is, in words. */
export interface StoveCheck {
  name: string;
  status: "ok" | "missing" | "pending";
  text: string;
}

interface FrameProps {
  /** Ember, in the face of the moment. */
  media: ReactNode;
  title: string;
  /** What it means, in one or two short lines. */
  description?: ReactNode;
  /** The stove's checks, from the connection: the daemon, then the kitchen. */
  checks: readonly StoveCheck[];
  /** The one way forward (a button), over the card. */
  action?: ReactNode;
  /** What to do, inside the card under the checks: the steps and commands. */
  children?: ReactNode;
}

/** Where the sparks start (percent of the hearth's width) and their rhythm: fixed, so the hearth never reshuffles. */
const SPARKS = [
  { left: 18, bottom: 14, delay: 0, duration: 7 },
  { left: 34, bottom: 8, delay: 2.4, duration: 6.2 },
  { left: 52, bottom: 18, delay: 4.1, duration: 7.6 },
  { left: 67, bottom: 10, delay: 1.2, duration: 6.6 },
  { left: 81, bottom: 16, delay: 3.3, duration: 8 },
] as const;

/**
 * The hearth (Andrew's welcome, left half): the mark flickering in its glow, the wordmark, the line, and a few sparks
 * drifting up (still under reduced motion, like the flame). Below 1100 px it is the band above the content.
 */
function Hearth() {
  return (
    <div className="relative flex flex-col items-center justify-center gap-5 overflow-hidden bg-surface-sidebar px-(--fogon-page-gutter) py-10 rail:gap-8 rail:py-12">
      {SPARKS.map((spark) => (
        <span
          key={spark.left}
          aria-hidden
          data-spark
          className="fogon-spark absolute size-1 rounded-full bg-fire-core"
          style={
            {
              left: `${spark.left}%`,
              bottom: `${spark.bottom}%`,
              "--fogon-spark-delay": `${spark.delay}s`,
              "--fogon-spark-duration": `${spark.duration}s`,
            } as CSSProperties
          }
        />
      ))}
      <div className="relative grid place-items-center">
        <div
          aria-hidden
          className="fogon-lamp-glow absolute size-72 bg-(image:--fogon-glow-hearth) rail:size-96"
        />
        <span className="relative rail:hidden">
          <FogonMark animated size={120} />
        </span>
        <span className="relative hidden rail:block">
          <FogonMark animated size={220} />
        </span>
      </div>
      <div className="relative flex flex-col items-center gap-3 text-ink-foreground">
        <span className="hidden rail:block">
          <Wordmark size={186} />
        </span>
        <p className="text-body-lg text-balance text-ink-muted rail:text-body-lg">
          One agent per project. Cooking on your machine.
        </p>
      </div>
    </div>
  );
}

const CHECK_ICON = {
  ok: { Icon: Check, tone: "text-status-success", word: "Ready" },
  missing: { Icon: X, tone: "text-status-failed", word: "Missing" },
  pending: { Icon: CircleDashed, tone: "text-ink-faint", word: "Waiting" },
} as const;

/** "Checking your stove": the daemon and the kitchen, each with its state in words, then what to do. */
function Stove({ checks, children }: { checks: readonly StoveCheck[]; children?: ReactNode }) {
  return (
    <section
      aria-labelledby="stove-title"
      className="flex w-full flex-col gap-4 rounded-panel border border-surface-border bg-surface-card p-5"
    >
      <SectionHeading id="stove-title">Checking your stove</SectionHeading>
      <ul aria-label="Checking your stove" className="flex flex-col">
        {checks.map((check) => {
          const { Icon, tone, word } = CHECK_ICON[check.status];
          return (
            <li
              key={check.name}
              data-check={check.status}
              className="grid grid-cols-[1rem_7rem_minmax(0,1fr)] items-center gap-3 border-b border-line-divider py-2.5 last:border-b-0"
            >
              <Icon aria-label={word} role="img" size={16} strokeWidth={2} className={tone} />
              <span className="font-mono text-body-sm font-semibold text-ink-foreground">
                {check.name}
              </span>
              <span className="text-body text-ink-muted">{check.text}</span>
            </li>
          );
        })}
      </ul>
      {children === undefined ? null : (
        <div className="flex flex-col gap-4 border-t border-line-divider pt-4">{children}</div>
      )}
    </section>
  );
}

/**
 * The first screen a person sees, in two halves from 1100 px (Andrew's welcome): the hearth on the left; on the right,
 * Ember in the face of the moment, what is going on at the display size, the one way forward and the stove's checks
 * with what to do. Narrower, one column: the hearth as a band, then the rest. It scrolls when the window is short.
 */
function Frame({ media, title, description, checks, action, children }: FrameProps) {
  return (
    <main className="grid min-h-full grid-cols-1 rail:grid-cols-2">
      <Hearth />
      <div className="flex justify-center px-(--fogon-page-gutter) py-10 rail:items-center rail:py-12">
        <div className="flex w-full max-w-110 flex-col gap-6">
          {/* One mascot at a time: stacked under the hearth's band (below 1100 px), the moment's face would sit
              right under the mark; it shows beside the hearth only. */}
          <div data-welcome-face className="hidden shrink-0 rail:flex">
            {media}
          </div>
          <div className="flex flex-col gap-3">
            <PageTitle className="text-display leading-tight tracking-display text-balance">
              {title}
            </PageTitle>
            {description === undefined ? null : (
              <div className="text-body-lg text-pretty text-ink-muted">{description}</div>
            )}
          </div>
          {action === undefined ? null : <div className="flex flex-col gap-3">{action}</div>}
          <Stove checks={checks}>{children}</Stove>
          <p className="text-body-sm text-ink-faint">
            fogond runs on this machine, and the app talks only to it.
          </p>
        </div>
      </div>
    </main>
  );
}

/** A command to run, with what it is for above it. */
function Command({ lead, code, copyLabel }: { lead: string; code: string; copyLabel: string }) {
  return (
    <div className="flex w-full flex-col gap-2 text-left">
      <p className="text-body text-ink-muted">{lead}</p>
      <CodeSnippet code={code} copyLabel={copyLabel} />
    </div>
  );
}

/** The kitchen's line while there is no daemon to read it from. */
const KITCHEN_UNREAD: StoveCheck = {
  name: "factory.yaml",
  status: "pending",
  text: "Read once fogond answers",
};

/** The reasons the title already says: "Fogón needs its daemon" and nothing more to add. */
const SAID_BY_THE_TITLE = new Set(["missing_file", "no_shell"]);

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
        media={<Ember station="chief-of-staff" face="sleepy" size={72} />}
        title="Fogón has no kitchen set up yet"
        description={
          <InlineCode text="One command connects Multica, signs you in and writes `factory.yaml`." />
        }
        checks={[
          { name: "fogond", status: "ok", text: "Local daemon running" },
          { name: "factory.yaml", status: "missing", text: "No kitchen set up yet" },
        ]}
      >
        <Steps className="w-full">
          <Step title="In a terminal, set up the kitchen:">
            <CodeSnippet code={INIT_COMMAND} copyLabel="Copy the command" />
          </Step>
          <Step title="Then restart fogond: it reads the kitchen when it starts." />
        </Steps>
      </Frame>
    );
  }
  if (state.kind === "incompatible") {
    return (
      <Frame
        media={<Ember station="chief-of-staff" face="worried" size={72} />}
        title={`This fogond speaks API ${state.contractVersion}; this app needs 2.x`}
        description="Update Fogón and its daemon to matching versions."
        checks={[
          {
            name: "fogond",
            status: "missing",
            text: `Running, but speaks API ${state.contractVersion}`,
          },
          KITCHEN_UNREAD,
        ]}
      />
    );
  }
  if (state.kind === "not_running" && starting) {
    return (
      <Frame
        media={<Ember state="working" size={72} />}
        title="Starting fogond…"
        description="The kitchen opens as soon as it is ready."
        checks={[{ name: "fogond", status: "pending", text: "Starting…" }, KITCHEN_UNREAD]}
      />
    );
  }
  if (state.kind === "not_running") {
    return (
      <Frame
        media={<Ember station="chief-of-staff" face="worried" size={72} />}
        title="Fogón needs its daemon"
        description={
          startReason === null && SAID_BY_THE_TITLE.has(state.reason) ? undefined : (
            <p>{reasonText(startReason ?? state.reason)}</p>
          )
        }
        checks={[{ name: "fogond", status: "missing", text: "Not running" }, KITCHEN_UNREAD]}
        action={
          starter === null ? undefined : (
            <Button
              variant="primary"
              size="xl"
              className="w-full"
              onClick={() => void startDaemon()}
            >
              Start fogond
            </Button>
          )
        }
      >
        {startReason !== null && (
          <Command lead="Its output is in" code={FOGOND_LOG} copyLabel="Copy the log path" />
        )}
        {/* The same steps as setup: what to run, then that the screen does the rest. */}
        <Steps label="Start the daemon" className="w-full">
          <Step title={starter === null ? "Start it in a terminal:" : "Or start it in a terminal:"}>
            <CodeSnippet code={FOGOND_COMMAND} copyLabel="Copy" />
          </Step>
          <Step title="Then wait here: this screen connects on its own as soon as fogond answers." />
        </Steps>
      </Frame>
    );
  }
  return (
    <Frame
      media={<Ember face="sleepy" size={72} />}
      title="Welcome to Fogón"
      description="Lighting the stove…"
      checks={[{ name: "fogond", status: "pending", text: "Looking for it…" }, KITCHEN_UNREAD]}
    />
  );
}
