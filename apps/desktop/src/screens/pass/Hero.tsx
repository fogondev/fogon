import { Ember, type EmberFace, type EmberState } from "@fogon/brand";
import type { components } from "@fogon/fogond-client";
import { issueStatusLabel, PageTitle, pullRequests, StatusDot } from "@fogon/ui";
import type { StatusKey } from "@fogon/ui-tokens/status";
import { SafeText } from "../chat/SafeText.tsx";

type Pass = components["schemas"]["Pass"];

/** The status the human decides at (D91: after QA's gate). */
const READY = "ready_for_human";

/** The moment of the pass in words and on Ember's face. */
export interface PassMoment {
  /** The call, the hero's status line under the issue ("Order up: ready to taste"). */
  call: string;
  /** After the call: the pull requests and what to do. */
  lede: string;
  /** The call's dot, in the one status vocabulary. */
  tone: StatusKey;
  face: EmberFace;
  state: EmberState;
}

/**
 * What the pass says at the top, from what fogond serves only: the issue's status, GitHub, the pull requests' CI.
 * Ember is happy when everything is green, curious while CI runs or GitHub is out of reach, worried when a check
 * fails, and still at work when the issue is not at the pass yet.
 */
export function passMoment(pass: Pass): PassMoment {
  const status = pass.issue.status;
  if (status !== READY) {
    return {
      call: "Not at the pass yet",
      lede: `It is ${issueStatusLabel(status).toLowerCase()}: you taste it once the brigade sends it up.`,
      tone: "cooking",
      face: "focused",
      state: "working",
    };
  }
  if (pass.github !== "available") {
    return {
      call: "Order up: GitHub is out of reach",
      lede: "The pull requests show up here once GitHub answers again.",
      tone: "blocked",
      face: "curious",
      state: "waiting",
    };
  }
  const open = pass.prs.filter((pr) => pr.state === "open");
  if (open.length === 0) {
    return {
      call: "Order up: nothing to merge yet",
      lede: "No open pull request is linked to the issue.",
      tone: "waiting",
      face: "curious",
      state: "waiting",
    };
  }
  const linked = `${pullRequests(open.length)} linked.${open.length > 1 ? " Merge them together." : ""}`;
  if (open.some((pr) => pr.ci === "failing")) {
    return {
      call: "Order up: a check is failing",
      lede: linked,
      tone: "failed",
      face: "worried",
      state: "blocked",
    };
  }
  if (open.some((pr) => pr.ci === "pending")) {
    return {
      call: "Order up: CI is still running",
      lede: linked,
      tone: "cooking",
      face: "curious",
      state: "waiting",
    };
  }
  return {
    call: "Order up: ready to taste",
    lede: linked,
    tone: "done",
    face: "happy",
    state: "waiting",
  };
}

/**
 * The pass's hero under the bar (Andrew's pass hero, PS-1): Ember at 104 px wearing the moment, then the page's one
 * headline at the display size, the issue itself (its key, quieter, then its title), and under it the call as the
 * status line with its dot and the lede. No kicker over the headline; the bar keeps only the way back and the status.
 */
export function Hero({ pass }: { pass: Pass }) {
  const moment = passMoment(pass);
  return (
    <div data-pass-hero className="flex min-w-0 items-center gap-6">
      <span className="hidden shrink-0 @min-[32rem]:block">
        <Ember face={moment.face} state={moment.state} size={104} label="" />
      </span>
      <div className="flex min-w-0 flex-col gap-3">
        <PageTitle className="text-display leading-tight tracking-display text-balance">
          <span className="text-ink-faint">{pass.issue.key}</span>{" "}
          {pass.issue.title ? <SafeText text={pass.issue.title} /> : "Untitled issue"}
        </PageTitle>
        <p role="status" className="flex min-w-0 items-start gap-2.5 text-body-lg leading-6">
          <StatusDot status={moment.tone} decorative className="mt-2" />
          <span className="min-w-0">
            <span className="font-semibold text-ink-foreground">{moment.call}</span>{" "}
            <span className="text-ink-muted">{moment.lede}</span>
          </span>
        </p>
      </div>
    </div>
  );
}
