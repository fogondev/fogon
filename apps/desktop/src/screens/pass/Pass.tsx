import { buildPath, type components, isIssueKey, keys } from "@fogon/fogond-client";
import {
  Breadcrumb,
  issueStatus,
  issueStatusLabel,
  ListSkeleton,
  Page,
  PageHeader,
  Skeleton,
  StatusBadge,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { useParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice } from "../../app/errors.tsx";
import { routerLink } from "../../app/links.tsx";
import { SafeText } from "../chat/SafeText.tsx";
import { Approvals } from "./Approvals.tsx";
import { Checks } from "./Checks.tsx";
import { Decisions } from "./Decisions.tsx";
import { PASS_ERRORS } from "./errors.tsx";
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

/** Where the issue stands in the workflow, under its title (its key is in the breadcrumb above). */
function IssueMeta({ pass }: { pass: Pass }) {
  const status = pass.issue.status;
  return <StatusBadge size="sm" status={issueStatus(status)} label={issueStatusLabel(status)} />;
}

/**
 * The facts first: the pull requests and what each gate's station checked side by side when the page is wide, one
 * column when it is not; the approvals the stations wait for under them.
 */
function Body({ pass, issueKey, ready }: { pass: Pass; issueKey: string; ready: boolean }) {
  return (
    <div className="@container">
      <div className="grid grid-cols-1 gap-8 @min-[56rem]:grid-cols-[minmax(0,1fr)_24rem]">
        <div className="flex min-w-0 flex-col gap-8">
          <PullRequests pass={pass} />
          <Approvals issue={issueKey} ready={ready} />
        </div>
        <Checks pass={pass} />
      </div>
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
  const title = pass?.issue.title ? <SafeText text={pass.issue.title} /> : "The pass";
  // The decision bar is the page's pinned footer: it stays at the bottom of the window while the facts scroll.
  return (
    <Page
      header={
        <PageHeader
          breadcrumb={<Back issueKey={key} />}
          title={title}
          description={pass === undefined ? undefined : <IssueMeta pass={pass} />}
        />
      }
      footer={pass === undefined ? undefined : <Decisions pass={pass} />}
    >
      {body}
    </Page>
  );
}
