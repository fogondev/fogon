import { buildPath, type components, isIssueKey, keys } from "@fogon/fogond-client";
import {
  Breadcrumb,
  issueStatus,
  issueStatusLabel,
  ListSkeleton,
  Page,
  PageHeader,
  Section,
  Skeleton,
  StatusBadge,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { useParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice } from "../../app/errors.tsx";
import { routerLink } from "../../app/links.tsx";
import { useWindowAtLeast } from "../service/kitchen-pill.ts";
import { Approvals } from "./Approvals.tsx";
import { Checks } from "./Checks.tsx";
import { Decisions } from "./Decisions.tsx";
import { PASS_ERRORS } from "./errors.tsx";
import { Hero } from "./Hero.tsx";
import { PullRequests } from "./PullRequests.tsx";

type Pass = components["schemas"]["Pass"];

/** The way back: Service, the issue in Service's detail, then this page. */
function Back({ issueKey }: { issueKey: string }) {
  return (
    <Breadcrumb
      renderLink={routerLink}
      items={[
        { label: "Service", href: "/service" },
        ...(isIssueKey(issueKey)
          ? [{ label: issueKey, href: `/service?issue=${encodeURIComponent(issueKey)}` }]
          : []),
        { label: "The pass" },
      ]}
    />
  );
}

/** Where the issue stands in the workflow, beside the way back (the hero under the bar holds the issue). */
function IssueMeta({ pass }: { pass: Pass }) {
  const status = pass.issue.status;
  return <StatusBadge size="sm" status={issueStatus(status)} label={issueStatusLabel(status)} />;
}

/**
 * The moment first, then the facts: the pull requests, the approvals the stations wait for, and what each gate's
 * station checked. From 64 rem the lists share two columns, so their cards end on the same edges.
 */
function Body({ pass, issueKey, ready }: { pass: Pass; issueKey: string; ready: boolean }) {
  return (
    <div className="@container flex min-w-0 flex-col gap-8">
      <Hero pass={pass} />
      <PullRequests pass={pass} />
      <Approvals issue={issueKey} ready={ready} />
      <Checks pass={pass} />
    </div>
  );
}

function Loading() {
  return (
    <div className="flex flex-col gap-8" aria-busy>
      <div className="flex flex-col gap-3">
        <Skeleton className="h-5 w-40" />
        <ListSkeleton label="Pull requests" rows={2} twoLine />
      </div>
      <div className="flex flex-col gap-3">
        <Skeleton className="h-5 w-56" />
        <ListSkeleton label="What each station checked" rows={2} twoLine />
      </div>
    </div>
  );
}

/** The pass: one issue's delivery. Checks, pull requests, and the human's decisions (D91: after QA's gate). */
export function Pass() {
  const { key = "" } = useParams();
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode && isIssueKey(key);
  const query = useQuery({
    queryKey: keys.pass(key),
    queryFn: () => client.get<Pass>(buildPath(["issues", key, "pass"])),
    enabled: ready,
  });
  const pass = query.isError ? undefined : query.data;

  let body: React.ReactNode;
  if (query.isError) {
    body = (
      <FogondErrorNotice
        error={query.error}
        onRetry={() => void query.refetch()}
        words={PASS_ERRORS}
      />
    );
  } else if (pass === undefined) {
    body = <Loading />;
  } else {
    body = <Body pass={pass} issueKey={key} ready={ready} />;
  }
  // From 1100 px the decision is "Your call", a card at the top of the aside beside the facts; below, the pinned bar
  // at the bottom of the window while the facts scroll. One of the two, never both.
  const wide = useWindowAtLeast(1100);
  const decision =
    pass === undefined
      ? {}
      : wide
        ? {
            aside: (
              <Section title="Your call">
                <Decisions pass={pass} layout="card" />
              </Section>
            ),
            asideLabel: "Your call",
            asideBelow: "hidden" as const,
          }
        : { footer: <Decisions pass={pass} /> };
  // A page about one issue: held at the focus measure and centred, with your call beside the facts as one frame.
  return (
    <Page
      width="focus"
      header={
        // The issue is the hero's headline (34 px): the bar keeps the way back and the status, no second title.
        // While it loads or fails there is no hero, so the bar says where this is.
        <PageHeader
          breadcrumb={<Back issueKey={key} />}
          {...(pass === undefined ? { title: "The pass" } : {})}
          status={pass === undefined ? undefined : <IssueMeta pass={pass} />}
        />
      }
      {...decision}
    >
      {body}
    </Page>
  );
}
