import {
  AVATAR_SIZES,
  Button,
  formatCost,
  formatDuration,
  formatTokens,
  IssueLink,
  issueStatusLabel,
  Kbd,
  List,
  ListGroup,
  ListRow,
  ListSkeleton,
  Monogram,
  StationAvatar,
  StatusBadge,
  StatusDot,
  stationName,
  Timestamp,
} from "@fogon/ui";
import { STATUS_KEYS } from "@fogon/ui-tokens/status";
import { type ReactNode, useState } from "react";

/** Whether a fixture is shown alone (overlays open by themselves then, and stay closed in the full page). */
export interface FixtureContext {
  alone: boolean;
}

/** The gallery's clock and zone: fixed, so the relative times and their captures never change. */
export const NOW = "2026-12-10T17:00:00Z";
export const ZONE = "UTC";

/** `minutes` before the gallery's clock, as the daemon sends it. */
export function minutesAgo(minutes: number): string {
  return new Date(Date.parse(NOW) - minutes * 60_000).toISOString();
}

function Pair({ raw, shown }: { raw: string; shown: ReactNode }) {
  return (
    <>
      <dt className="font-mono text-label text-ink-faint">{raw}</dt>
      <dd className="text-body-sm text-ink-foreground tabular-nums">{shown}</dd>
    </>
  );
}

/** The five stations and two the kit has no color for. */
export const GALLERY_STATIONS = [
  "chief-of-staff",
  "architect",
  "developer",
  "devops",
  "ciso",
  "qa",
  "release-manager",
] as const;

/** Issues on the service board, as the gallery's rows show them. */
const RAIL = [
  {
    key: "FOGO-4",
    title: "Waitlist confirmation email copy",
    station: "chief-of-staff",
    waited: 12,
  },
  { key: "FOGO-5", title: "Deploy preview for every pull request", station: "devops", waited: 95 },
  {
    key: "FOGO-6",
    title: "Rate-limit the waitlist API per address so a burst of signups cannot flood it",
    station: "architect",
    waited: 1440 * 2,
  },
] as const;

const BURNERS = [
  {
    station: "developer",
    status: "cooking",
    issue: "FOGO-2",
    title: "Landing page hero",
    since: 40,
  },
  { station: "ciso", status: "cooking", issue: "FOGO-3", title: "Security review", since: 7 },
  { station: "chief-of-staff", status: "waiting", issue: "FOGO-1", title: "Pricing", since: 180 },
  { station: "architect", status: "idle", issue: null, title: null, since: null },
] as const;

function StationPicker() {
  const [value, setValue] = useState("developer");
  return (
    <List label="Stations" value={value} onValueChange={setValue} className="max-w-xs">
      {GALLERY_STATIONS.slice(0, 5).map((station) => (
        <ListRow
          key={station}
          value={station}
          title={stationName(station)}
          leading={<StationAvatar station={station} size="xs" />}
          disabled={station === "devops"}
        />
      ))}
    </List>
  );
}

/** The data and display components of `packages/ui`, one fixture each. */
export const DATA_FIXTURES: Record<string, (context: FixtureContext) => ReactNode> = {
  timestamp: () => (
    <dl className="grid max-w-md grid-cols-[10rem_1fr] gap-x-4 gap-y-2">
      <Pair raw="40 s ago" shown={<Timestamp at={minutesAgo(0.66)} now={NOW} timeZone={ZONE} />} />
      <Pair raw="5 min ago" shown={<Timestamp at={minutesAgo(5)} now={NOW} timeZone={ZONE} />} />
      <Pair raw="3 h ago" shown={<Timestamp at={minutesAgo(180)} now={NOW} timeZone={ZONE} />} />
      <Pair
        raw="2 days ago"
        shown={<Timestamp at={minutesAgo(2 * 1440)} now={NOW} timeZone={ZONE} />}
      />
      <Pair
        raw="9 days ago"
        shown={<Timestamp at={minutesAgo(9 * 1440)} now={NOW} timeZone={ZONE} />}
      />
      <Pair
        raw='format="time"'
        shown={<Timestamp at={minutesAgo(5)} format="time" timeZone={ZONE} />}
      />
      <Pair
        raw='format="datetime"'
        shown={<Timestamp at={minutesAgo(5)} format="datetime" timeZone={ZONE} />}
      />
    </dl>
  ),
  "status-badge": () => (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        {STATUS_KEYS.map((status) => (
          <StatusBadge key={status} status={status} />
        ))}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {STATUS_KEYS.map((status) => (
          <StatusBadge key={status} status={status} size="sm" />
        ))}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <StatusBadge status="cooking" size="sm" label={issueStatusLabel("in_dev")} />
        <StatusBadge status="waiting" size="sm" label={issueStatusLabel("ready_for_human")} />
      </div>
    </div>
  ),
  "status-dot": () => (
    <div className="flex flex-wrap items-center gap-5">
      {STATUS_KEYS.map((status) => (
        <span key={status} className="inline-flex items-center gap-2 text-body-sm text-ink-muted">
          <StatusDot status={status} decorative />
          {status}
        </span>
      ))}
    </div>
  ),
  "station-avatar": () => (
    <div className="flex flex-col gap-4">
      {(["icon", "initials"] as const).map((variant) => (
        <div key={variant} className="flex flex-wrap items-center gap-3">
          {GALLERY_STATIONS.map((station) => (
            <StationAvatar
              key={station}
              station={station}
              variant={variant}
              label={stationName(station)}
            />
          ))}
        </div>
      ))}
      <div className="flex flex-wrap items-end gap-3">
        {AVATAR_SIZES.map((size) => (
          <StationAvatar key={size} station="developer" size={size} status="cooking" />
        ))}
        <StationAvatar station="chief-of-staff" size="lg" status="waiting" />
        <StationAvatar station="ciso" size="lg" status="idle" />
      </div>
      <ul className="flex max-w-xs flex-col gap-2">
        {GALLERY_STATIONS.slice(0, 5).map((station) => (
          <li key={station} className="flex items-center gap-2 text-body-sm text-ink-foreground">
            <StationAvatar station={station} size="xs" />
            {stationName(station)}
          </li>
        ))}
      </ul>
    </div>
  ),
  monogram: () => (
    <div className="flex flex-wrap items-center gap-3">
      <Monogram name="fogon" active />
      <Monogram name="fogon.dev" />
      <Monogram name="kitchen-sink" size="sm" />
      <Monogram name="Waitlist" size="default" />
      <Monogram name="api" size="lg" label="Project api" />
    </div>
  ),
  "issue-link": () => (
    <div className="flex max-w-sm flex-col gap-2 text-body-sm">
      <IssueLink issueKey="FOGO-2" title="Landing page hero and pricing copy" href="#issue" />
      <IssueLink
        issueKey="FOGO-153"
        title="The waitlist API answers 429 when a burst of signups arrives at once from one address"
        href="#issue"
      />
      <IssueLink issueKey="FOGO-7" href="#issue" />
      <IssueLink issueKey="FOGO-9" title="Plain text, no link" />
    </div>
  ),
  kbd: () => (
    <div className="flex flex-wrap items-center gap-4 text-body-sm text-ink-muted">
      <span className="inline-flex items-center gap-2">
        Search <Kbd keys={["⌘", "K"]} label="Command K" />
      </span>
      <span className="inline-flex items-center gap-2">
        Close <Kbd keys={["Esc"]} />
      </span>
      <span className="inline-flex items-center gap-2">
        New line <Kbd keys={["Shift", "Enter"]} />
      </span>
      <span className="inline-flex items-center gap-2">
        Collapse the sidebar <Kbd keys={["⌘", "\\"]} label="Command backslash" />
      </span>
    </div>
  ),
  list: () => (
    <div className="grid max-w-4xl grid-cols-1 gap-8 medium:grid-cols-2">
      <List label="The rail">
        <ListGroup title="The rail" count={RAIL.length}>
          {RAIL.map((issue, index) => (
            <ListRow
              key={issue.key}
              href={`#${issue.key}`}
              selected={index === 1}
              leading={<StationAvatar station={issue.station} size="xs" />}
              title={<IssueLink issueKey={issue.key} title={issue.title} />}
              trailing={<Timestamp at={minutesAgo(issue.waited)} now={NOW} timeZone={ZONE} />}
              actions={
                <Button size="xs" variant="ghost">
                  Pass
                </Button>
              }
            />
          ))}
        </ListGroup>
        <ListGroup title="On the burners" count={BURNERS.length}>
          {BURNERS.map((burner) => (
            <ListRow
              key={burner.station}
              href={`#${burner.station}`}
              leading={<StationAvatar station={burner.station} size="sm" />}
              title={stationName(burner.station)}
              description={
                burner.issue === null
                  ? "Nothing on the burner"
                  : `${burner.issue} · ${burner.title}`
              }
              trailing={
                <>
                  {burner.since !== null && (
                    <Timestamp at={minutesAgo(burner.since)} now={NOW} timeZone={ZONE} />
                  )}
                  <StatusBadge status={burner.status} size="sm" />
                </>
              }
            />
          ))}
        </ListGroup>
      </List>
      <div className="flex flex-col gap-8">
        <List label="The brigade">
          {GALLERY_STATIONS.slice(0, 3).map((station) => (
            <ListRow
              key={station}
              href={`#${station}`}
              chevron
              leading={<StationAvatar station={station} />}
              title={stationName(station)}
              description="claude-code · host"
            />
          ))}
        </List>
        <StationPicker />
      </div>
    </div>
  ),
  "list-skeleton": () => (
    <div className="grid max-w-3xl grid-cols-2 gap-8">
      <ListSkeleton label="The rail" rows={3} leading />
      <ListSkeleton label="On the burners" rows={3} twoLine leading />
    </div>
  ),
  labels: () => (
    <dl className="grid max-w-md grid-cols-[10rem_1fr] gap-x-4 gap-y-2">
      <Pair raw="in_dev" shown={issueStatusLabel("in_dev")} />
      <Pair raw="ready_for_human" shown={issueStatusLabel("ready_for_human")} />
      <Pair raw="chief-of-staff" shown={stationName("chief-of-staff")} />
      <Pair raw="unmapped" shown={stationName("unmapped")} />
      <Pair raw="1355100 (micros)" shown={formatCost(1_355_100)} />
      <Pair raw="744 (seconds)" shown={formatDuration(744)} />
      <Pair raw="99400 (tokens)" shown={formatTokens(99_400)} />
    </dl>
  ),
};
