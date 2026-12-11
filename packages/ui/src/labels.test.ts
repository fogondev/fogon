import { describe, expect, it } from "vitest";
import {
  billingLabel,
  checkStateLabel,
  ciLabel,
  criterionLabel,
  formatAbsoluteTime,
  formatClockTime,
  formatCost,
  formatCount,
  formatDuration,
  formatRelativeTime,
  formatTokens,
  githubProblem,
  issueStatus,
  issueStatusLabel,
  mergeabilityLabel,
  mergeLabel,
  problemKindLabel,
  prStateLabel,
  pullRequests,
  refusalReasonLabel,
  reviewLabel,
  runStatus,
  stationCharacterState,
  stationName,
  stationStatus,
  verdictLabel,
} from "./labels.ts";

describe("stationName", () => {
  it("names the five stations and the known extras as people read them", () => {
    expect(stationName("chief-of-staff")).toBe("Chief of Staff");
    expect(stationName("architect")).toBe("Architect");
    expect(stationName("developer")).toBe("Developer");
    expect(stationName("devops")).toBe("DevOps");
    expect(stationName("ciso")).toBe("CISO");
    expect(stationName("qa")).toBe("QA");
    expect(stationName("ci-gate")).toBe("CI gate");
  });

  it("never shows `unmapped` or an empty name: the run has no known station", () => {
    expect(stationName("unmapped")).toBe("No station");
    expect(stationName("")).toBe("No station");
    expect(stationName(null)).toBe("No station");
    expect(stationName(undefined)).toBe("No station");
  });

  it("turns an unknown slug into words instead of showing the slug", () => {
    expect(stationName("release-manager")).toBe("Release manager");
    expect(stationName("data_steward")).toBe("Data steward");
  });
});

describe("issue statuses", () => {
  it("labels every status key of the brigade workflow", () => {
    expect(issueStatusLabel("backlog")).toBe("Backlog");
    expect(issueStatusLabel("todo")).toBe("To do");
    expect(issueStatusLabel("in_dev")).toBe("In development");
    expect(issueStatusLabel("integration")).toBe("Integration");
    expect(issueStatusLabel("qa_review")).toBe("QA review");
    expect(issueStatusLabel("security_review")).toBe("Security review");
    expect(issueStatusLabel("ready_for_human")).toBe("At the pass");
    expect(issueStatusLabel("blocked")).toBe("Blocked");
    expect(issueStatusLabel("done")).toBe("Done");
    expect(issueStatusLabel("cancelled")).toBe("Cancelled");
  });

  it("turns an unknown key into words, never the raw key", () => {
    expect(issueStatusLabel("design_review")).toBe("Design review");
    expect(issueStatusLabel("")).toBe("No status");
  });

  it("maps each key into the status vocabulary", () => {
    expect(issueStatus("backlog")).toBe("idle");
    expect(issueStatus("todo")).toBe("idle");
    expect(issueStatus("in_dev")).toBe("cooking");
    expect(issueStatus("integration")).toBe("cooking");
    expect(issueStatus("qa_review")).toBe("cooking");
    expect(issueStatus("security_review")).toBe("cooking");
    expect(issueStatus("ready_for_human")).toBe("waiting");
    expect(issueStatus("blocked")).toBe("blocked");
    expect(issueStatus("done")).toBe("done");
    expect(issueStatus("cancelled")).toBe("idle");
    expect(issueStatus("design_review")).toBe("idle");
  });
});

describe("station and run states", () => {
  it("maps the station states into the vocabulary", () => {
    expect(stationStatus("cooking")).toBe("cooking");
    expect(stationStatus("waiting_on_you")).toBe("waiting");
    expect(stationStatus("listening")).toBe("idle");
    expect(stationStatus("handed_off")).toBe("idle");
    expect(stationStatus("idle")).toBe("idle");
  });

  it("maps the run states into the vocabulary", () => {
    expect(runStatus("running")).toBe("cooking");
    expect(runStatus("waiting_on_you")).toBe("waiting");
    expect(runStatus("failed")).toBe("failed");
    expect(runStatus("completed")).toBe("done");
  });
});

describe("stationCharacterState", () => {
  it("is the vocabulary's state, except that a listening or handed-off station rests awake", () => {
    expect(stationCharacterState("cooking")).toBe("cooking");
    expect(stationCharacterState("waiting_on_you")).toBe("waiting");
    expect(stationCharacterState("idle")).toBe("idle");
    expect(stationCharacterState("listening")).toBeUndefined();
    expect(stationCharacterState("handed_off")).toBeUndefined();
    expect(stationCharacterState("something_new")).toBe("idle");
  });
});

describe("githubProblem", () => {
  it("says what is wrong and how to fix it, without the reason code", () => {
    expect(githubProblem("gh_signed_out")).toEqual({
      title: "Signed out of GitHub",
      fix: "Sign in with the GitHub CLI, then try again.",
      command: "gh auth login",
    });
    expect(githubProblem("gh_missing")).toEqual({
      title: "The GitHub CLI is not installed",
      fix: "Install `gh`, then sign in with `gh auth login`.",
      command: null,
    });
    expect(githubProblem("github_failed")).toEqual({
      title: "GitHub did not answer",
      fix: "Try again in a minute.",
      command: null,
    });
    expect(githubProblem(null)).toBeNull();
  });
});

describe("number formats", () => {
  it("formats a cost in millionths of a dollar as dollars and cents", () => {
    expect(formatCost(1_355_100)).toBe("$1.36");
    expect(formatCost(0)).toBe("$0.00");
    expect(formatCost(900)).toBe("<$0.01");
    expect(formatCost(1_234_500_000)).toBe("$1,234.50");
    expect(formatCost(null)).toBeNull();
    expect(formatCost(Number.NaN)).toBeNull();
  });

  it("formats a duration in seconds with its two largest units", () => {
    expect(formatDuration(744)).toBe("12m 24s");
    expect(formatDuration(0)).toBe("0s");
    expect(formatDuration(45.9)).toBe("45s");
    expect(formatDuration(3_600)).toBe("1h 0m");
    expect(formatDuration(7_530)).toBe("2h 5m");
    expect(formatDuration(273_600)).toBe("3d 4h");
    expect(formatDuration(-1)).toBeNull();
    expect(formatDuration(null)).toBeNull();
  });

  it("says a wait coarsely: whole minutes up to an hour, no zero tail", () => {
    expect(formatDuration(600, { coarse: true })).toBe("10m");
    expect(formatDuration(744, { coarse: true })).toBe("12m");
    expect(formatDuration(30, { coarse: true })).toBe("under 1m");
    expect(formatDuration(7_200, { coarse: true })).toBe("2h");
    expect(formatDuration(7_530, { coarse: true })).toBe("2h 5m");
    expect(formatDuration(507_600, { coarse: true })).toBe("5d 21h");
    expect(formatDuration(432_000, { coarse: true })).toBe("5d");
  });

  it("formats token counts compactly", () => {
    expect(formatTokens(999)).toBe("999");
    expect(formatTokens(1_000)).toBe("1k");
    expect(formatTokens(12_000)).toBe("12k");
    expect(formatTokens(99_400)).toBe("99.4k");
    expect(formatTokens(99_449)).toBe("99.4k");
    expect(formatTokens(1_250_000)).toBe("1.3M");
    expect(formatTokens(null)).toBeNull();
  });

  it("formats a count with thousands separators", () => {
    expect(formatCount(1_234)).toBe("1,234");
    expect(formatCount(0)).toBe("0");
    expect(formatCount(undefined)).toBeNull();
  });
});

describe("time formats", () => {
  const now = Date.parse("2026-12-10T17:00:00Z");
  const options = { now, timeZone: "UTC" };
  const ago = (seconds: number) => new Date(now - seconds * 1000).toISOString();

  it("says how long ago, in the largest unit that fits", () => {
    expect(formatRelativeTime(ago(10), options)).toBe("just now");
    expect(formatRelativeTime(ago(5 * 60), options)).toBe("5m ago");
    expect(formatRelativeTime(ago(59 * 60), options)).toBe("59m ago");
    expect(formatRelativeTime(ago(3 * 3600), options)).toBe("3h ago");
    expect(formatRelativeTime(ago(2 * 86_400), options)).toBe("2d ago");
  });

  it("gives the date after a week, with the year only when it is not this one", () => {
    expect(formatRelativeTime("2026-12-01T09:00:00Z", options)).toBe("Dec 1");
    expect(formatRelativeTime("2025-11-30T09:00:00Z", options)).toBe("Nov 30, 2025");
  });

  it("says when something is ahead", () => {
    expect(formatRelativeTime(new Date(now + 5 * 60_000), options)).toBe("in 5m");
  });

  it("formats the full date and the clock time", () => {
    expect(formatAbsoluteTime("2026-12-10T17:15:50Z", { timeZone: "UTC" })).toBe(
      "Dec 10, 2026, 5:15 PM",
    );
    expect(formatClockTime("2026-12-10T17:15:50Z", { timeZone: "UTC" })).toBe("5:15 PM");
  });

  it("gives nothing for a time it cannot read", () => {
    expect(formatRelativeTime("yesterday", options)).toBeNull();
    expect(formatAbsoluteTime("", options)).toBeNull();
  });
});

describe("pass labels", () => {
  it("names a pull request's CI, review and state in the status vocabulary", () => {
    expect(ciLabel("passing")).toEqual({ label: "CI passing", status: "done" });
    expect(ciLabel("pending")).toEqual({ label: "CI running", status: "cooking" });
    expect(ciLabel("weird")).toEqual({ label: "CI unknown", status: "idle" });
    expect(reviewLabel(null)).toBeNull();
    expect(reviewLabel("changes_requested")).toEqual({
      label: "Changes requested",
      status: "blocked",
    });
    expect(prStateLabel("open")).toBeNull();
    expect(prStateLabel("merged")).toEqual({ label: "Merged", status: "done" });
    expect(prStateLabel("draft")).toEqual({ label: "Not open", status: "idle" });
  });

  it("names the final check's verdict, checks, criteria and conflict, and a merge's result", () => {
    expect(verdictLabel("pass")).toEqual({ label: "Check passed", status: "done" });
    expect(verdictLabel("fail")).toEqual({ label: "Needs a fix", status: "failed" });
    expect(verdictLabel("pending")).toEqual({ label: "Check running", status: "cooking" });
    expect(verdictLabel("something")).toEqual({ label: "Unclear", status: "idle" });
    expect(checkStateLabel("failing")).toEqual({ label: "Failing", status: "failed" });
    expect(checkStateLabel("missing")).toEqual({ label: "Not reported", status: "waiting" });
    expect(checkStateLabel("odd")).toEqual({ label: "Unknown", status: "idle" });
    expect(criterionLabel("passed")).toEqual({ label: "Passed", status: "done" });
    expect(criterionLabel("not_run")).toEqual({ label: "You confirm", status: "waiting" });
    expect(criterionLabel("invalid")).toEqual({ label: "No evidence", status: "failed" });
    expect(criterionLabel("odd")).toEqual({ label: "Unknown", status: "idle" });
    expect(mergeabilityLabel("conflict")).toEqual({
      label: "Conflict with the base",
      status: "failed",
    });
    expect(mergeabilityLabel("clean").status).toBe("done");
    expect(mergeabilityLabel("odd")).toEqual({ label: "Unknown", status: "idle" });
    expect(mergeLabel("already_merged")).toEqual({ label: "Already merged", status: "done" });
    expect(mergeLabel("nope")).toEqual({ label: "Unknown", status: "idle" });
    expect(pullRequests(1)).toBe("1 pull request");
    expect(pullRequests(2)).toBe("2 pull requests");
  });
});

describe("guard and billing labels", () => {
  it("says why a station's guard refused a command, an unknown reason as its words", () => {
    expect(refusalReasonLabel("command_not_allowed")).toBe("Not on the station's list of commands");
    expect(refusalReasonLabel("structural")).toBe("The command's shape is not allowed");
    expect(refusalReasonLabel("too_many_pipes")).toBe("Too many pipes");
  });

  it("names how a model is billed", () => {
    expect(billingLabel("api")).toBe("API");
    expect(billingLabel("subscription")).toBe("Subscription");
    expect(billingLabel("enterprise_plan")).toBe("Enterprise plan");
  });
});

describe("problemKindLabel", () => {
  it("names the kinds an agent can report, an unknown one as its words", () => {
    expect(problemKindLabel("credential")).toBe("Credential");
    expect(problemKindLabel("missing_file")).toBe("Missing file");
    expect(problemKindLabel("tool_failure")).toBe("Tool failing");
    expect(problemKindLabel("task_unclear")).toBe("Task unclear");
    expect(problemKindLabel("disk_full")).toBe("Disk full");
  });
});
