import { Ember, type EmberFace, type EmberState } from "@fogon/brand";
import type { components } from "@fogon/fogond-client";
import { issueStatusLabel, pullRequests } from "@fogon/ui";

type Pass = components["schemas"]["Pass"];

/** The status the human decides at (D91: after QA's gate). */
const READY = "ready_for_human";

/** The moment of the pass in words and on Ember's face. */
export interface PassMoment {
  /** The call, at the hero's display size ("Order up: ready to taste"). */
  call: string;
  /** One line under it: the pull requests and what to do. */
  lede: string;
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
      face: "focused",
      state: "working",
    };
  }
  if (pass.github !== "available") {
    return {
      call: "Order up: GitHub is out of reach",
      lede: "The pull requests show up here once GitHub answers again.",
      face: "curious",
      state: "waiting",
    };
  }
  const open = pass.prs.filter((pr) => pr.state === "open");
  if (open.length === 0) {
    return {
      call: "Order up: nothing to merge yet",
      lede: "No open pull request is linked to the issue.",
      face: "curious",
      state: "waiting",
    };
  }
  const linked = `${pullRequests(open.length)} linked.${open.length > 1 ? " Merge them together." : ""}`;
  if (open.some((pr) => pr.ci === "failing")) {
    return {
      call: "Order up: a check is failing",
      lede: linked,
      face: "worried",
      state: "blocked",
    };
  }
  if (open.some((pr) => pr.ci === "pending")) {
    return {
      call: "Order up: CI is still running",
      lede: linked,
      face: "curious",
      state: "waiting",
    };
  }
  return { call: "Order up: ready to taste", lede: linked, face: "happy", state: "waiting" };
}

/**
 * The pass's moment under the bar (Andrew's pass hero): Ember at 104 px wearing the moment, the call at the display
 * size and the lede. No kicker over it: the issue is the bar's title, the call is the hero's.
 */
export function Hero({ pass }: { pass: Pass }) {
  const moment = passMoment(pass);
  return (
    <div data-pass-hero className="flex min-w-0 items-center gap-6">
      <span className="hidden shrink-0 @min-[32rem]:block">
        <Ember face={moment.face} state={moment.state} size={104} label="" />
      </span>
      <div className="flex min-w-0 flex-col gap-2">
        <p
          role="status"
          className="text-display font-bold tracking-display text-balance text-ink-foreground"
        >
          {moment.call}
        </p>
        <p className="text-body-lg text-ink-muted">{moment.lede}</p>
      </div>
    </div>
  );
}
