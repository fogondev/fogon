/**
 * Human labels for machine values: what a screen shows instead of `in_dev`, `unmapped`, `gh_signed_out`,
 * `1355100` micros or an ISO instant. Every screen formats through here, so one value reads the same everywhere.
 *
 * The inputs are the daemon's raw strings and numbers; nothing here imports the daemon's types, so a value the
 * daemon adds later still gets a readable label (its words) instead of breaking the screen.
 */
import { STATUSES, type StatusKey } from "@fogon/ui-tokens/status";

/** `release-manager` or `design_review` as words: "Release manager", "Design review". */
function words(key: string): string {
  const spaced = key.replace(/[-_]+/g, " ").trim();
  return spaced.charAt(0).toUpperCase() + spaced.slice(1);
}

const STATION_NAMES: Readonly<Record<string, string>> = {
  "chief-of-staff": "Chief of Staff",
  architect: "Architect",
  developer: "Developer",
  devops: "DevOps",
  ciso: "CISO",
  qa: "QA",
  "ci-gate": "CI gate",
};

/** A station's display name from its slug. A run the daemon could not map to a station has "No station". */
export function stationName(slug: string | null | undefined): string {
  if (slug === null || slug === undefined || slug === "" || slug === "unmapped") {
    return "No station";
  }
  return STATION_NAMES[slug] ?? words(slug);
}

const ISSUE_STATUSES: Readonly<Record<string, { label: string; status: StatusKey }>> = {
  backlog: { label: "Backlog", status: "idle" },
  todo: { label: "To do", status: "idle" },
  in_dev: { label: "In development", status: "cooking" },
  integration: { label: "Integration", status: "cooking" },
  qa_review: { label: "QA review", status: "cooking" },
  security_review: { label: "Security review", status: "cooking" },
  ready_for_human: { label: "At the pass", status: "waiting" },
  blocked: { label: "Blocked", status: "blocked" },
  done: { label: "Done", status: "done" },
  cancelled: { label: "Cancelled", status: "idle" },
};

/** The label of an issue's workflow status (also a gate's name: a gate is the status it guards). */
export function issueStatusLabel(key: string): string {
  if (key === "") {
    return "No status";
  }
  return ISSUE_STATUSES[key]?.label ?? words(key);
}

/** An issue's workflow status in the status vocabulary; an unknown key is `idle`. */
export function issueStatus(key: string): StatusKey {
  return ISSUE_STATUSES[key]?.status ?? "idle";
}

const STATION_STATES: Readonly<Record<string, StatusKey>> = {
  cooking: "cooking",
  waiting_on_you: "waiting",
  // Listening (the chat is open) and handed off rest like idle: the brand's Ember does the same.
  listening: "idle",
  handed_off: "idle",
  idle: "idle",
};

/** A station's state (`cooking`, `listening`, `waiting_on_you`, `handed_off`, `idle`) in the vocabulary. */
export function stationStatus(state: string): StatusKey {
  return STATION_STATES[state] ?? "idle";
}

/** The station states where the station is awake but not working: its character rests instead of dozing. */
const RESTING_STATES = new Set(["listening", "handed_off"]);

/**
 * A station's state for its character (`StationAvatar`'s `state`): the vocabulary's state, or `undefined` when it
 * listens (the chat is open) or handed off, so the character rests awake instead of sleeping like idle.
 */
export function stationCharacterState(state: string): StatusKey | undefined {
  return RESTING_STATES.has(state) ? undefined : stationStatus(state);
}

const RUN_STATES: Readonly<Record<string, StatusKey>> = {
  running: "cooking",
  waiting_on_you: "waiting",
  failed: "failed",
  completed: "done",
};

/**
 * The states that rest like Idle in the vocabulary but say more: the chat is open, or the station handed its work
 * on. They keep Idle's color with their own word.
 */
const STATION_STATE_WORDS: Readonly<Record<string, string>> = {
  listening: "Listening",
  handed_off: "Handed off",
};

/** A station's state in words for its badge: "Listening" and "Handed off", else the vocabulary's label. */
export function stationStateLabel(state: string): string {
  return STATION_STATE_WORDS[state] ?? STATUSES[stationStatus(state)].label;
}

/** A run's state (`running`, `waiting_on_you`, `failed`, `completed`) in the vocabulary. */
export function runStatus(state: string): StatusKey {
  return RUN_STATES[state] ?? "idle";
}

/** What is wrong with GitHub, and how to fix it: the `fix` may hold inline code in backticks. */
export interface GithubProblem {
  title: string;
  fix: string;
  /** A command that fixes it, for a `CodeSnippet`. */
  command: string | null;
}

const GITHUB_PROBLEMS: Readonly<Record<string, GithubProblem>> = {
  gh_signed_out: {
    title: "Signed out of GitHub",
    fix: "Sign in with the GitHub CLI, then try again.",
    command: "gh auth login",
  },
  gh_missing: {
    title: "The GitHub CLI is not installed",
    fix: "Install `gh`, then sign in with `gh auth login`.",
    command: null,
  },
  github_failed: {
    title: "GitHub did not answer",
    fix: "Try again in a minute.",
    command: null,
  },
};

/** The daemon's `github_reason` in words; null when GitHub is fine. */
export function githubProblem(reason: string | null | undefined): GithubProblem | null {
  if (reason === null || reason === undefined) {
    return null;
  }
  return GITHUB_PROBLEMS[reason] ?? GITHUB_PROBLEMS.github_failed ?? null;
}

function finite(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value);
}

const DOLLARS = new Intl.NumberFormat("en-US", {
  style: "currency",
  currency: "USD",
  minimumFractionDigits: 2,
  maximumFractionDigits: 2,
});

/** A cost in millionths of a dollar (the daemon's unit) as "$1.36"; under a cent, "<$0.01". */
export function formatCost(micros: unknown): string | null {
  if (!finite(micros)) {
    return null;
  }
  if (micros > 0 && micros < 5_000) {
    return "<$0.01";
  }
  return DOLLARS.format(micros / 1_000_000);
}

/**
 * A duration in seconds with its two largest units: "45s", "12m 24s", "2h 5m", "3d 4h". `coarse` says a wait the way
 * a person does ("waiting 12m"): whole minutes below an hour ("under 1m" before the first), and no zero tail
 * ("2h", "5d").
 */
export function formatDuration(
  seconds: unknown,
  options: { coarse?: boolean } = {},
): string | null {
  if (!finite(seconds) || seconds < 0) {
    return null;
  }
  const s = Math.floor(seconds);
  const pair = (big: number, bigUnit: string, small: number, smallUnit: string): string =>
    options.coarse && small === 0 ? `${big}${bigUnit}` : `${big}${bigUnit} ${small}${smallUnit}`;
  if (s < 60) {
    return options.coarse ? "under 1m" : `${s}s`;
  }
  if (s < 3_600) {
    return options.coarse ? `${Math.floor(s / 60)}m` : `${Math.floor(s / 60)}m ${s % 60}s`;
  }
  if (s < 86_400) {
    return pair(Math.floor(s / 3_600), "h", Math.floor((s % 3_600) / 60), "m");
  }
  return pair(Math.floor(s / 86_400), "d", Math.floor((s % 86_400) / 3_600), "h");
}

/** One decimal, without a trailing ".0". */
function oneDecimal(value: number): string {
  return (Math.round(value * 10) / 10).toString();
}

/** A token count, compact: "999", "12k", "99.4k", "1.3M". */
export function formatTokens(count: unknown): string | null {
  if (!finite(count)) {
    return null;
  }
  if (Math.abs(count) < 1_000) {
    return String(Math.round(count));
  }
  if (Math.abs(count) < 1_000_000) {
    return `${oneDecimal(count / 1_000)}k`;
  }
  return `${oneDecimal(count / 1_000_000)}M`;
}

const COUNT = new Intl.NumberFormat("en-US");

/** A count with thousands separators: "1,234". */
export function formatCount(count: unknown): string | null {
  return finite(count) ? COUNT.format(count) : null;
}

/** A moment the formatters read: a `Date`, epoch milliseconds or an RFC 3339 string. */
export type Instant = Date | number | string;

/** Options of the time formats: a fixed clock and zone (tests and the gallery); now and local by default. */
export interface TimeFormatOptions {
  now?: Instant;
  timeZone?: string;
}

/** Epoch milliseconds of an instant, or null when it cannot be read. */
export function toEpoch(at: Instant | null | undefined): number | null {
  if (at === null || at === undefined || at === "") {
    return null;
  }
  const ms = at instanceof Date ? at.getTime() : typeof at === "number" ? at : Date.parse(at);
  return Number.isFinite(ms) ? ms : null;
}

function format(ms: number, timeZone: string | undefined, options: Intl.DateTimeFormatOptions) {
  return new Intl.DateTimeFormat("en-US", { ...options, timeZone }).format(ms);
}

function yearIn(ms: number, timeZone: string | undefined): string {
  return format(ms, timeZone, { year: "numeric" });
}

/**
 * How long ago (or ahead) a moment is: "just now", "5m ago", "3h ago", "2d ago", "in 5m"; past a week, the date
 * ("Dec 1", with the year when it is not this year's). Null when the moment cannot be read.
 */
export function formatRelativeTime(at: Instant, options: TimeFormatOptions = {}): string | null {
  const ms = toEpoch(at);
  const now = toEpoch(options.now ?? Date.now());
  if (ms === null || now === null) {
    return null;
  }
  const seconds = Math.round((now - ms) / 1000);
  const ahead = seconds < 0;
  const s = Math.abs(seconds);
  const say = (amount: string) => (ahead ? `in ${amount}` : `${amount} ago`);
  if (s < 45) {
    return "just now";
  }
  if (s < 3_600) {
    return say(`${Math.max(1, Math.round(s / 60))}m`);
  }
  if (s < 86_400) {
    return say(`${Math.floor(s / 3_600)}h`);
  }
  if (s < 7 * 86_400) {
    return say(`${Math.floor(s / 86_400)}d`);
  }
  const sameYear = yearIn(ms, options.timeZone) === yearIn(now, options.timeZone);
  return format(ms, options.timeZone, {
    month: "short",
    day: "numeric",
    ...(sameYear ? {} : { year: "numeric" }),
  });
}

/** The full date and time: "Dec 10, 2026, 5:15 PM". */
export function formatAbsoluteTime(at: Instant, options: TimeFormatOptions = {}): string | null {
  const ms = toEpoch(at);
  return ms === null
    ? null
    : format(ms, options.timeZone, {
        month: "short",
        day: "numeric",
        year: "numeric",
        hour: "numeric",
        minute: "2-digit",
      });
}

/** The time of day: "5:15 PM". */
export function formatClockTime(at: Instant, options: TimeFormatOptions = {}): string | null {
  const ms = toEpoch(at);
  return ms === null ? null : format(ms, options.timeZone, { hour: "numeric", minute: "2-digit" });
}

/** The date alone: "Dec 10", with the year when it is not this year's. */
export function formatDay(at: Instant, options: TimeFormatOptions = {}): string | null {
  const ms = toEpoch(at);
  const now = toEpoch(options.now ?? Date.now());
  if (ms === null || now === null) {
    return null;
  }
  const sameYear = yearIn(ms, options.timeZone) === yearIn(now, options.timeZone);
  return format(ms, options.timeZone, {
    month: "short",
    day: "numeric",
    ...(sameYear ? {} : { year: "numeric" }),
  });
}

/** The calendar day of a moment in a zone, as a key ("2026-12-10"). */
function dayKey(ms: number, timeZone: string | undefined): string {
  return new Intl.DateTimeFormat("en-CA", {
    timeZone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).format(ms);
}

/** A day as a thread says it: "Today", "Yesterday", or the date ("Dec 8", with the year when it is not this year's). */
export function dayLabel(at: Instant, options: TimeFormatOptions = {}): string | null {
  const ms = toEpoch(at);
  const now = toEpoch(options.now ?? Date.now());
  if (ms === null || now === null) {
    return null;
  }
  const day = dayKey(ms, options.timeZone);
  if (day === dayKey(now, options.timeZone)) {
    return "Today";
  }
  // Noon of today, less a day: yesterday's date in this zone whatever the hour or a daylight-saving change.
  const today = dayKey(now, options.timeZone);
  const yesterday = dayKey(Date.parse(`${today}T12:00:00Z`) - 86_400_000, "UTC");
  if (day === yesterday) {
    return "Yesterday";
  }
  return formatDay(ms, options);
}

/** What a cell or a value shows when the daemon does not have one: a dash, so nothing never reads as a zero. */
export const MISSING = "—";

// The pass: a pull request's CI, review and state, a gate's verdict and a merge result.

/** A label and the state it shows as (a badge's words and color). */
export interface Labeled {
  label: string;
  status: StatusKey;
}

const unknown = (label: string): Labeled => ({ label, status: "idle" });

const CI: Readonly<Record<string, Labeled>> = {
  passing: { label: "CI passing", status: "done" },
  failing: { label: "CI failing", status: "failed" },
  pending: { label: "CI running", status: "cooking" },
  none: { label: "No CI", status: "idle" },
};

/** A pull request's CI rollup. */
export function ciLabel(ci: string): Labeled {
  return CI[ci] ?? unknown("CI unknown");
}

const REVIEWS: Readonly<Record<string, Labeled>> = {
  approved: { label: "Review approved", status: "done" },
  changes_requested: { label: "Changes requested", status: "blocked" },
  review_required: { label: "Review required", status: "waiting" },
};

/** A pull request's review decision; null when nobody reviewed it. */
export function reviewLabel(decision: string | null): Labeled | null {
  return decision === null ? null : (REVIEWS[decision] ?? unknown("Reviewed"));
}

const STATES: Readonly<Record<string, Labeled>> = {
  merged: { label: "Merged", status: "done" },
  closed: { label: "Closed", status: "idle" },
};

/** A pull request's state, shown only when it is not open (open is what the pass expects). */
export function prStateLabel(state: string): Labeled | null {
  return state === "open" ? null : (STATES[state] ?? unknown("Not open"));
}

const VERDICTS: Readonly<Record<string, Labeled>> = {
  pass: { label: "Check passed", status: "done" },
  fail: { label: "Needs a fix", status: "failed" },
  pending: { label: "Check running", status: "cooking" },
};

/** The final check's verdict of a pull request (`fogon check`, D102): `pass`, `fail` or `pending`. */
export function verdictLabel(verdict: string): Labeled {
  return VERDICTS[verdict] ?? unknown("Unclear");
}

const CHECK_STATES: Readonly<Record<string, Labeled>> = {
  passing: { label: "Passing", status: "done" },
  failing: { label: "Failing", status: "failed" },
  pending: { label: "Running", status: "cooking" },
  missing: { label: "Not reported", status: "waiting" },
};

/** One required check of the head in the final check. */
export function checkStateLabel(state: string): Labeled {
  return CHECK_STATES[state] ?? unknown("Unknown");
}

const CRITERIA: Readonly<Record<string, Labeled>> = {
  passed: { label: "Passed", status: "done" },
  failed: { label: "Failed", status: "failed" },
  missing: { label: "Did not run", status: "failed" },
  pending: { label: "Waiting", status: "cooking" },
  unverified: { label: "Not verified", status: "blocked" },
  not_run: { label: "You confirm", status: "waiting" },
  invalid: { label: "No evidence", status: "failed" },
};

/** What the evidence of one criterion showed in the final check. */
export function criterionLabel(result: string): Labeled {
  return CRITERIA[result] ?? unknown("Unknown");
}

const MERGEABILITY: Readonly<Record<string, Labeled>> = {
  clean: { label: "No conflict", status: "done" },
  conflict: { label: "Conflict with the base", status: "failed" },
  unknown: { label: "GitHub is checking", status: "cooking" },
};

/** Whether the head merges cleanly into the base. */
export function mergeabilityLabel(state: string): Labeled {
  return MERGEABILITY[state] ?? unknown("Unknown");
}

const MERGES: Readonly<Record<string, Labeled>> = {
  merged: { label: "Merged", status: "done" },
  already_merged: { label: "Already merged", status: "done" },
  failed: { label: "Not merged", status: "failed" },
  not_tried: { label: "Not tried", status: "idle" },
};

/** What happened to one pull request of a merge. */
export function mergeLabel(result: string): Labeled {
  return MERGES[result] ?? unknown("Unknown");
}

/** `2 pull requests`, `1 pull request`. */
export function pullRequests(count: number): string {
  return `${count} pull request${count === 1 ? "" : "s"}`;
}

// Approvals: why a station's guard refused a command.

const REFUSAL_REASONS: Readonly<Record<string, string>> = {
  command_not_allowed: "Not on the station's list of commands",
  multica_subcommand_not_allowed: "A Multica command not on the station's list",
  structural: "The command's shape is not allowed",
};

/** Why the guard refused a command, as the start of a sentence; an unknown reason reads as its words. */
export function refusalReasonLabel(reason: string): string {
  return REFUSAL_REASONS[reason] ?? words(reason);
}

// Stats: how a model is billed.

const BILLINGS: Readonly<Record<string, string>> = {
  api: "API",
  subscription: "Subscription",
};

/** How a model's use is billed: "API" (per token) or "Subscription". */
export function billingLabel(billing: string): string {
  return BILLINGS[billing] ?? words(billing);
}

// Problems: what an unattended agent reported as broken.

const PROBLEM_KINDS: Readonly<Record<string, string>> = {
  credential: "Credential",
  missing_file: "Missing file",
  tool_failure: "Tool failing",
  environment: "Environment",
  task_unclear: "Task unclear",
  other: "Other",
};

/** The kind of a problem an agent reported, in words; an unknown kind reads as its words. */
export function problemKindLabel(kind: string): string {
  return PROBLEM_KINDS[kind] ?? words(kind);
}
