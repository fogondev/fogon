import {
  Button,
  Card,
  CellValue,
  Chip,
  CodeBlock,
  CodeSnippet,
  DataTable,
  type DataTableColumn,
  DaySeparator,
  dayLabel,
  EmptyState,
  HOVER_GROUP,
  HoverTime,
  InlineCode,
  InlineWarning,
  KeyValue,
  List,
  ListColumns,
  ListRow,
  MasterDetail,
  OutsideLink,
  Page,
  PageHeader,
  PathText,
  ProfileHeader,
  Section,
  SidePanel,
  Skeleton,
  StationAvatar,
  StatusBadge,
  StatusPill,
  Step,
  Steps,
  stationName,
  stationStateLabel,
  stationStatus,
  Tabs,
  TabsList,
  TabsTrigger,
  Tag,
  Textarea,
} from "@fogon/ui";
import { GitPullRequest } from "lucide-react";
import { type ReactNode, useState } from "react";
import { openOutside } from "../../app/links.tsx";
import { type FixtureContext, minutesAgo, NOW, ZONE } from "./DataFixtures.tsx";
import {
  AnswerOptionFixture,
  BubbleFixture,
  BurnerCardFixture,
  BurnerFixture,
  OrderUpFixture,
  PassLampFixture,
  QuickReplyFixture,
  RailFixture,
  TerminalTailFixture,
  TicketJourneyFixture,
  TicketLogFixture,
  TicketPaperFixture,
} from "./KitchenFixtures.tsx";

const CONFIG = JSON.stringify(
  {
    model: "claude-opus",
    permissions: { allow: ["Bash(pnpm test:*)", "Bash(cargo test:*)"], deny: ["Bash(git push:*)"] },
    env: {},
  },
  null,
  2,
);

interface Gate {
  gate: string;
  median: string | null;
  rejections: number | null;
}

const GATES: Gate[] = [
  { gate: "Integration", median: "12m 4s", rejections: 1 },
  { gate: "QA review", median: null, rejections: 0 },
  { gate: "Security review", median: "3m 40s", rejections: null },
];

const GATE_COLUMNS: DataTableColumn<Gate>[] = [
  { key: "gate", header: "Gate", cell: (g) => g.gate, grow: true },
  { key: "median", header: "Median", cell: (g) => <CellValue value={g.median} />, align: "end" },
  {
    key: "rejections",
    header: "Rejections",
    cell: (g) => <CellValue value={g.rejections === null ? null : String(g.rejections)} />,
    align: "end",
    priority: "low",
  },
];

/**
 * The pieces the screens built first and the system took in: links, page slots, code, panels and the smaller
 * patterns of the chat, the line, the pass and the welcome. One entry per component, with its variants.
 */
const BURNER_STATES = ["idle", "cooking", "waiting_on_human", "blocked"] as const;

/** Two burners and a button that moves one along: the changed row takes the ember fill, the other stays quiet. */
function RowChanged() {
  const [step, setStep] = useState(0);
  const state = BURNER_STATES[step % BURNER_STATES.length] ?? "idle";
  return (
    <div className="flex max-w-xl flex-col items-start gap-3">
      <Button size="sm" onClick={() => setStep((n) => n + 1)}>
        Change the developer's state
      </Button>
      <Card padding="list" className="w-full">
        <List label="Burners">
          <ListRow
            leading={<StationAvatar station="developer" />}
            title="Developer"
            trailing={
              <StatusBadge
                status={stationStatus(state)}
                label={stationStateLabel(state)}
                size="sm"
              />
            }
            highlightKey={state}
          />
          <ListRow
            leading={<StationAvatar station="qa" />}
            title="QA"
            trailing={<StatusBadge status="idle" label="Idle" size="sm" />}
            highlightKey="idle"
          />
        </List>
      </Card>
    </div>
  );
}

export const PATTERN_FIXTURES: Record<string, (context: FixtureContext) => ReactNode> = {
  "row-changed": () => <RowChanged />,
  "master-detail": () => (
    <div className="h-80 overflow-hidden rounded-card border border-line-divider">
      <MasterDetail
        title="Brigade"
        description="4 stations"
        label="Roster"
        master={
          <List label="Stations">
            <ListRow title="Developer" description="claude-code" selected />
            <ListRow title="QA" description="claude-code" />
          </List>
        }
      >
        <p className="p-6 text-body-sm text-ink-muted">The picked station's profile.</p>
      </MasterDetail>
    </div>
  ),
  "profile-header": () => (
    <Tabs defaultValue="recipe">
      <ProfileHeader
        title="Developer"
        titleAs="h2"
        station="developer"
        media={<StationAvatar station="developer" agent="developer" size="hero" />}
        status={<StatusBadge status="cooking" />}
        description="Implements a spec against its contract, with tests, on its own branch."
        meta={<Tag>claude-code</Tag>}
        tabs={
          <TabsList variant="header" aria-label="Profile">
            <TabsTrigger value="recipe">Recipe</TabsTrigger>
            <TabsTrigger value="permissions">Permissions</TabsTrigger>
          </TabsList>
        }
      />
    </Tabs>
  ),
  "page-footer": () => (
    <div className="grid grid-cols-2 gap-4">
      <div className="h-72 overflow-hidden rounded-card border border-surface-border bg-surface-background">
        <Page
          as="div"
          width="reading"
          fill
          footerEdge="fade"
          footer={
            <Textarea aria-label="Message" placeholder="Message the Chief of Staff" rows={2} />
          }
          header={<PageHeader title="Chief of Staff" />}
        >
          <div className="flex flex-col gap-3">
            {[0, 1, 2, 3].map((line) => (
              <Skeleton key={line} className="h-10 w-full" />
            ))}
          </div>
        </Page>
      </div>
      <div className="h-72 overflow-hidden rounded-card border border-surface-border bg-surface-background">
        <Page
          as="div"
          header={<PageHeader title="The pass" />}
          footer={
            <div className="flex flex-wrap items-center gap-x-4 gap-y-3">
              <p className="min-w-0 flex-1 text-body text-ink-foreground">
                Merges 2 pull requests at the heads shown.
              </p>
              <div className="flex shrink-0 gap-2">
                <Button>Send back</Button>
                <Button variant="primary">Merge</Button>
              </div>
            </div>
          }
        >
          <Skeleton className="h-40 w-full" />
        </Page>
      </div>
    </div>
  ),
  "page-aside": () => (
    <div className="h-96 overflow-hidden rounded-card border border-surface-border bg-surface-background">
      <Page
        as="div"
        width="full"
        header={
          <PageHeader
            title="Service"
            status={<StatusPill status="cooking">Kitchen is hot · 2 burners on</StatusPill>}
            actions={<Button size="lg">Talk to the Chief of Staff</Button>}
          />
        }
        aside={
          <Card variant="panel" className="flex flex-col gap-3">
            <p className="text-body font-bold">Order up!</p>
            <p className="text-body-sm text-ink-muted">FOGO-1 · Waitlist API</p>
            <Button variant="primary" size="lg" className="w-full">
              Taste it
            </Button>
          </Card>
        }
        asideLabel="The pass"
      >
        <Section title="The line" count={2}>
          <div className="grid grid-cols-[repeat(auto-fill,minmax(11.5rem,1fr))] gap-3">
            <Card variant="panel" selected>
              <Skeleton className="h-24 w-full" />
            </Card>
            <Card variant="panel">
              <Skeleton className="h-24 w-full" />
            </Card>
          </div>
        </Section>
      </Page>
    </div>
  ),
  "page-focus": () => (
    <div className="h-96 overflow-hidden rounded-card border border-surface-border bg-surface-background">
      <Page
        as="div"
        width="focus"
        header={<PageHeader title="FOGO-1 Waitlist API" />}
        aside={
          <Section title="Your call">
            <Card variant="panel" className="flex flex-col gap-3">
              <p className="text-body-sm text-ink-muted">
                Merges 2 pull requests at the heads shown.
              </p>
              <Button variant="primary" size="lg" className="w-full">
                Merge
              </Button>
              <Button size="lg" className="w-full">
                Send back
              </Button>
            </Card>
          </Section>
        }
        asideLabel="Your call"
      >
        <Section title="Pull requests" count={2}>
          <div className="grid grid-cols-2 gap-3">
            <Card variant="panel">
              <Skeleton className="h-20 w-full" />
            </Card>
            <Card variant="panel">
              <Skeleton className="h-20 w-full" />
            </Card>
          </div>
        </Section>
      </Page>
    </div>
  ),
  "page-fill": () => (
    <div className="h-72 overflow-hidden rounded-card border border-surface-border bg-surface-background">
      <Page as="div" width="reading" fill>
        <EmptyState
          variant="page"
          title="No projects yet"
          description="Open a folder with your project's git clone."
          action={<Button variant="primary">Open a folder…</Button>}
        />
      </Page>
    </div>
  ),
  "code-block": () => (
    <div className="flex max-w-2xl flex-col gap-4">
      <CodeBlock code={CONFIG} height="bounded" copy copyLabel="Copy the config" />
      <CodeBlock
        lineNumbers
        code={
          "Read .fogon/contracts/auth.yaml\nEdit src/auth/google.ts\nRun pnpm test auth\n19 passing"
        }
      />
      <CodeBlock
        wrap
        code="Run `pnpm --filter desktop e2e` before the pull request; a long line wraps in the chat's column instead of pushing it wider."
      />
    </div>
  ),
  "side-panel": () => (
    <div className="flex h-80 overflow-hidden rounded-card border border-surface-border bg-surface-background">
      <div className="min-w-0 flex-1 p-4 text-body text-ink-muted">
        The list stays usable beside the panel.
      </div>
      <SidePanel
        label="FOGO-2"
        title="Waitlist API"
        description="With the Developer"
        actions={<Button size="sm">Open the pass</Button>}
        onClose={() => {}}
      >
        <KeyValue
          items={[
            {
              label: "Status",
              value: <StatusBadge size="sm" status="cooking" label="In development" />,
            },
            { label: "Branch", value: <span className="font-mono">fogo-2-waitlist-api</span> },
          ]}
        />
      </SidePanel>
    </div>
  ),
  "list-row-body": () => (
    <Card padding="list" className="max-w-3xl">
      <List label="Pull requests">
        <ListRow
          leading={
            <GitPullRequest aria-hidden size={16} strokeWidth={1.75} className="text-ink-muted" />
          }
          title={<span className="font-medium">Waitlist API: double opt-in endpoint</span>}
          description="fogondev/fogon #41 · 9c41e0b"
          trailing={
            <>
              <StatusBadge size="sm" status="done" label="CI passing" />
              <OutsideLink href="https://github.com/fogondev/fogon/pull/41" onOpen={openOutside}>
                Open on GitHub
              </OutsideLink>
            </>
          }
          body={null}
        />
        <ListRow
          leading={
            <GitPullRequest aria-hidden size={16} strokeWidth={1.75} className="text-ink-muted" />
          }
          title={<span className="font-medium">Confirmation email template and copy</span>}
          description="fogondev/fogon #42 · e73b5a9"
          trailing={<StatusBadge size="sm" status="cooking" label="CI running" />}
          body={<InlineWarning>Changed after the checks: the gates approved 9c41e0b</InlineWarning>}
        />
        <ListRow
          title="A row without a leading item"
          description="Its body lines up with the title"
          trailing={
            <>
              <Button size="sm">Deny</Button>
              <Button size="sm">Allow always</Button>
            </>
          }
          body={<CodeSnippet code="fogon permissions install developer" className="max-w-sm" />}
        />
      </List>
    </Card>
  ),
  "list-columns": () => (
    <Card padding="none" className="max-w-2xl">
      <ListColumns
        leading="w-7"
        title="Station"
        columns={[
          { label: "Provider", width: "w-28" },
          { label: "Runtime", width: "w-20" },
        ]}
        chevron
      />
      <List label="Stations" className="p-1">
        {(["developer", "ciso"] as const).map((station) => (
          <ListRow
            key={station}
            href={`#${station}`}
            leading={<StationAvatar station={station} size="lg" />}
            title={stationName(station)}
            description={station === "developer" ? "Writes the code" : "Guards the kitchen"}
            trailing={
              <>
                <span className="flex w-28">
                  <Chip size="sm">claude-code</Chip>
                </span>
                <span className="flex w-20">
                  <Chip size="sm">host</Chip>
                </span>
              </>
            }
            chevron
          />
        ))}
      </List>
    </Card>
  ),
  "data-table-title": () => (
    <div className="grid max-w-4xl gap-x-8 gap-y-6 md:grid-cols-2">
      <DataTable
        label="Time per gate"
        title="Time per gate"
        columns={GATE_COLUMNS}
        rows={GATES}
        rowKey={(gate) => gate.gate}
      />
      <div className="w-80">
        <DataTable
          label="Time per gate, in a side panel"
          title="In a side panel: rejections from 24rem"
          columns={GATE_COLUMNS}
          rows={GATES}
          rowKey={(gate) => gate.gate}
          hideBelow={{ low: "24rem" }}
        />
      </div>
    </div>
  ),
  "inline-warning": () => (
    <div className="flex max-w-xl flex-col gap-3">
      <InlineWarning>
        <span className="font-medium text-ink-foreground">This can run code.</span> It runs the
        repository's build scripts.
      </InlineWarning>
      <InlineWarning className="text-ink-foreground">
        Changed after the checks: the gates approved 9c41e0b
      </InlineWarning>
      <div className="flex flex-col gap-0.5">
        <p className="text-body text-ink-foreground">Merges 2 pull requests at the heads shown.</p>
        <InlineWarning size="sm">1 of 2 changed after the checks</InlineWarning>
      </div>
    </div>
  ),
  "day-separator": () => (
    <ol className="flex max-w-xl flex-col gap-4">
      <DaySeparator
        as="li"
        label={dayLabel(minutesAgo(26 * 60), { now: NOW, timeZone: ZONE }) ?? ""}
      />
      <li className="text-body text-ink-muted">A message from yesterday.</li>
      <DaySeparator as="li" label={dayLabel(minutesAgo(30), { now: NOW, timeZone: ZONE }) ?? ""} />
      <li className="text-body text-ink-muted">A message from today.</li>
    </ol>
  ),
  "hover-time": () => (
    <div className="flex max-w-xl flex-col gap-1">
      {["Ready when you are.", "Hover this line to see its time."].map((text, index) => (
        <div
          key={text}
          className={`${HOVER_GROUP} flex items-baseline justify-between gap-3 rounded-control px-2 py-1 hover:bg-surface-raised/50`}
        >
          <span className="text-body text-ink-foreground">{text}</span>
          {/* The second one is drawn as it shows on hover, for the capture. */}
          <HoverTime
            at={minutesAgo(10 - index)}
            timeZone={ZONE}
            className={index === 1 ? "opacity-100" : undefined}
          />
        </div>
      ))}
    </div>
  ),
  "path-text": () => (
    <div className="flex max-w-xs flex-col gap-2">
      <PathText path="site/src/components/Hero.astro" className="text-label text-ink-foreground" />
      <PathText
        path="crates/fogon-waitlist/src/infrastructure/postgres/waitlist_store_repository.rs"
        className="text-label text-ink-muted"
      />
    </div>
  ),
  steps: () => (
    <Steps className="max-w-sm">
      <Step title="In a terminal, set up the kitchen:">
        <CodeSnippet code="fogon init" copyLabel="Copy the command" />
      </Step>
      <Step title="Then restart fogond: it reads the kitchen when it starts." />
    </Steps>
  ),
  "station-state": () => (
    <div className="flex flex-wrap gap-2">
      {["cooking", "waiting_on_you", "listening", "handed_off", "idle"].map((state) => (
        <StatusBadge key={state} status={stationStatus(state)} label={stationStateLabel(state)} />
      ))}
    </div>
  ),
  "inline-code": () => (
    <div className="flex max-w-md flex-col gap-2 text-body text-ink-muted">
      <p>
        <InlineCode text="Run `gh auth login`, then try again." />
      </p>
      <p>
        <InlineCode text="The stations are in `factory.yaml`; each project keeps its own `.fogon/`." />
      </p>
    </div>
  ),
  "outside-link": () => (
    <div className="flex flex-col items-start gap-2">
      <OutsideLink href="https://github.com/fogondev/fogon/pull/12" onOpen={openOutside}>
        Open on GitHub
      </OutsideLink>
      <OutsideLink href="https://fogon.dev/devlog" onOpen={openOutside}>
        Read the devlog
      </OutsideLink>
    </div>
  ),
  rail: () => <RailFixture />,
  "ticket-paper": () => <TicketPaperFixture />,
  "ticket-log": () => <TicketLogFixture />,
  burner: () => <BurnerFixture />,
  "burner-card": () => <BurnerCardFixture />,
  "pass-lamp": () => <PassLampFixture />,
  "order-up": () => <OrderUpFixture />,
  "ticket-journey": () => <TicketJourneyFixture />,
  "terminal-tail": () => <TerminalTailFixture />,
  bubble: () => <BubbleFixture />,
  "answer-option": () => <AnswerOptionFixture />,
  "quick-reply": () => <QuickReplyFixture />,
};
