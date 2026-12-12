import { Ember } from "@fogon/brand";
import {
  Breadcrumb,
  BUTTON_VARIANTS,
  Button,
  Card,
  CHIP_TONES,
  Checkbox,
  Chip,
  CONTROL_SIZES,
  type DateRange,
  DateRangePicker,
  Dialog,
  DialogClose,
  DialogContent,
  DialogFooter,
  DialogTrigger,
  EmptyState,
  FieldError,
  FieldHint,
  githubProblem,
  IconButton,
  Input,
  Notice,
  Page,
  PageHeader,
  PageTitle,
  PerspectivesRow,
  ScrollArea,
  SearchInput,
  Section,
  SectionHeading,
  SegmentedControl,
  Select,
  Skeleton,
  StatusPill,
  TAG_TONES,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  Tag,
  Textarea,
  ToastProvider,
  Toolbar,
  Tooltip,
  TooltipProvider,
  useToast,
} from "@fogon/ui";
import { Download, Plus, Search, Settings, Trash2 } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { DATA_FIXTURES, type FixtureContext } from "./DataFixtures.tsx";
import { PATTERN_FIXTURES } from "./PatternFixtures.tsx";

function Row({ children }: { children: ReactNode }) {
  return <div className="flex flex-wrap items-end gap-3">{children}</div>;
}

function ToastOnMount() {
  const toast = useToast();
  // Stable ids: React StrictMode runs this effect twice in dev, and the second call replaces the first.
  useEffect(() => {
    toast({ id: "shipped", title: "Order up!", description: "FOGO-154 shipped" });
    toast({
      id: "closed",
      title: "The pass is closed",
      description: "Try again in a minute.",
      tone: "failure",
    });
  }, [toast]);
  return <p className="text-body-sm text-ink-muted">Toasts appear in the bottom-right corner.</p>;
}

/** The gallery's "today": fixed, so the date pickers and their captures do not change from day to day. */
const TODAY = "2026-12-10";

const STATUS_FILTER = [
  { value: "all", label: "All" },
  { value: "cooking", label: "Cooking", count: 2 },
  { value: "waiting", label: "Waiting on you", count: 1 },
  { value: "failed", label: "Failed", count: 0 },
];

const STATIONS = [
  { value: "all", label: "All stations" },
  { value: "agent", label: "Agent" },
  { value: "architecture", label: "Architecture" },
  { value: "frontend", label: "Frontend" },
  { value: "infra", label: "Infra" },
  { value: "security", label: "Security" },
];

function StatusFilter({ size }: { size?: "sm" | "default" }) {
  const [value, setValue] = useState("all");
  return (
    <SegmentedControl
      label="Status"
      size={size}
      value={value}
      onValueChange={setValue}
      options={STATUS_FILTER}
    />
  );
}

function StationSelect({ open, size }: { open?: boolean; size?: "sm" | "default" }) {
  const [value, setValue] = useState("all");
  return (
    <Select
      label="Station"
      size={size}
      value={value}
      onValueChange={setValue}
      options={STATIONS}
      defaultOpen={open}
      className="w-44"
    />
  );
}

function IssueSearch({ initial = "", size }: { initial?: string; size?: "sm" | "default" }) {
  const [value, setValue] = useState(initial);
  return (
    <SearchInput
      label="Issue"
      placeholder="Issue"
      size={size}
      value={value}
      onValueChange={setValue}
      fieldClassName="w-48"
    />
  );
}

function Dates({
  initial = { since: null, until: null },
  open,
  size,
}: {
  initial?: DateRange;
  open?: boolean;
  size?: "sm" | "default";
}) {
  const [value, setValue] = useState<DateRange>(initial);
  return (
    <DateRangePicker
      label="Dates"
      today={TODAY}
      max={TODAY}
      size={size}
      value={value}
      onChange={setValue}
      defaultOpen={open}
    />
  );
}

/** The run filters of Activity, built from the shared pieces: what a screen's toolbar looks like. */
function RunFilters() {
  return (
    <Toolbar
      label="Run filters"
      actions={
        <Button size="sm">
          <Download aria-hidden size={16} strokeWidth={1.75} />
          Export
        </Button>
      }
    >
      <StatusFilter size="sm" />
      <StationSelect size="sm" />
      <IssueSearch size="sm" />
      <Dates size="sm" initial={{ since: "2026-12-03", until: TODAY }} />
    </Toolbar>
  );
}

const TRAIL = [{ label: "The line", href: "#line" }, { label: "Frontend" }];

/** Every fixture of `packages/ui`: one entry per component, each showing all of its variants and sizes. */
const FIXTURES: Record<string, (context: FixtureContext) => ReactNode> = {
  buttons: () => (
    <div className="flex flex-col gap-3">
      {BUTTON_VARIANTS.map((variant) => (
        <Row key={variant}>
          {CONTROL_SIZES.map((size) => (
            <Button key={size} variant={variant} size={size}>
              {variant} · {size}
            </Button>
          ))}
          <Button variant={variant} disabled>
            disabled
          </Button>
        </Row>
      ))}
      <p className="text-label text-ink-muted">
        Destructive stays neutral outside a confirm dialog (see the confirm dialog fixture).
      </p>
    </div>
  ),
  "icon-buttons": () => (
    <Row>
      {CONTROL_SIZES.map((size) => (
        <IconButton key={size} label={`Settings ${size}`} size={size}>
          <Settings aria-hidden size={16} strokeWidth={1.75} />
        </IconButton>
      ))}
      <IconButton label="Add" variant="secondary">
        <Plus aria-hidden size={16} strokeWidth={1.75} />
      </IconButton>
    </Row>
  ),
  inputs: () => (
    <div className="flex max-w-md flex-col gap-3">
      {CONTROL_SIZES.map((size) => (
        <Input
          key={size}
          size={size}
          aria-label={`Input ${size}`}
          placeholder={`Input · ${size}`}
        />
      ))}
      <Input aria-label="Disabled input" placeholder="Disabled" disabled />
      <Input
        aria-label="With slots"
        placeholder="Leading icon and trailing hint"
        leading={<Search aria-hidden size={16} strokeWidth={1.75} />}
        trailing={<span className="pr-2 text-label text-ink-faint">⌘K</span>}
      />
      <Textarea aria-label="Notes" placeholder="Textarea" />
    </div>
  ),
  checkbox: () => (
    <div className="flex max-w-md flex-col gap-3">
      <Checkbox label="mac-mini" description="Online" defaultChecked />
      <Checkbox label="vps" description="Online" />
      <Checkbox label="laptop" description="Offline" disabled />
    </div>
  ),
  chips: () => (
    <div className="flex flex-col gap-3">
      <Row>
        {CHIP_TONES.map((tone) => (
          <Chip key={tone} tone={tone}>
            {tone}
          </Chip>
        ))}
      </Row>
      <Row>
        <Chip>claude-code</Chip>
        <Chip>host</Chip>
        <Chip size="sm">12</Chip>
        <Chip size="sm">3 PRs</Chip>
      </Row>
      <div className="flex w-40 gap-2 overflow-hidden rounded-control border border-dashed border-surface-border p-2">
        <Chip>claude-code</Chip>
        <Chip>host</Chip>
      </div>
    </div>
  ),
  cards: () => (
    <div className="flex flex-col gap-3">
      <Row>
        <Card variant="panel" className="w-48">
          <SectionHeading>Grill · backend</SectionHeading>
          <p className="mt-2 text-body">panel: a grid card</p>
        </Card>
        <Card variant="panel" selected className="w-48">
          <SectionHeading>Sauté · frontend</SectionHeading>
          <p className="mt-2 text-body">panel, selected</p>
        </Card>
      </Row>
      <Card className="max-w-sm">
        <SectionHeading>Station: grill</SectionHeading>
        <p className="mt-1 text-body-sm text-ink-muted">A card groups related content.</p>
      </Card>
      <Card padding="sm" className="max-w-sm text-body-sm">
        padding sm: a compact group
      </Card>
      <Card padding="none" className="max-w-sm overflow-hidden">
        {["FOGO-1", "FOGO-2", "FOGO-3"].map((key) => (
          <p
            key={key}
            className="border-b border-surface-border px-3 py-2 text-body-sm last:border-b-0"
          >
            padding none: {key}, a list edge to edge
          </p>
        ))}
      </Card>
    </div>
  ),
  tabs: () => (
    <Tabs defaultValue="orders" className="max-w-md">
      <TabsList aria-label="Views">
        <TabsTrigger value="orders">Orders</TabsTrigger>
        <TabsTrigger value="history">History</TabsTrigger>
        <TabsTrigger value="notes">Notes</TabsTrigger>
      </TabsList>
      <TabsContent value="orders">Three orders on the pass.</TabsContent>
      <TabsContent value="history">Nothing cooked today.</TabsContent>
      <TabsContent value="notes">No notes.</TabsContent>
    </Tabs>
  ),
  "header-tabs": () => (
    <Tabs defaultValue="runs" className="max-w-xl">
      <TabsList variant="header" aria-label="Activity views">
        <TabsTrigger value="runs">Runs</TabsTrigger>
        <TabsTrigger value="stats">Stats</TabsTrigger>
      </TabsList>
      <TabsContent value="runs">The runs table.</TabsContent>
      <TabsContent value="stats">The stats.</TabsContent>
    </Tabs>
  ),
  tooltip: ({ alone }) => (
    <div className="pt-12">
      <TooltipProvider>
        <Tooltip content="Open the settings" defaultOpen={alone}>
          <IconButton label="Settings" variant="secondary">
            <Settings aria-hidden size={16} strokeWidth={1.75} />
          </IconButton>
        </Tooltip>
      </TooltipProvider>
    </div>
  ),
  dialog: ({ alone }) => (
    <Dialog defaultOpen={alone}>
      <DialogTrigger asChild>
        <Button>Rename station</Button>
      </DialogTrigger>
      <DialogContent title="Rename station" description="Pick a name the agent will recognize.">
        <Input aria-label="Name" defaultValue="Grill" />
        <DialogFooter>
          <DialogClose asChild>
            <Button variant="ghost">Cancel</Button>
          </DialogClose>
          <Button variant="primary">Save</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  ),
  "confirm-dialog": ({ alone }) => (
    <Dialog defaultOpen={alone}>
      <DialogTrigger asChild>
        <Button variant="destructive">
          <Trash2 aria-hidden size={16} strokeWidth={1.75} />
          Remove station
        </Button>
      </DialogTrigger>
      <DialogContent
        confirm
        title="Remove the grill station?"
        description="Its orders go back to the pass."
      >
        <DialogFooter>
          <DialogClose asChild>
            <Button>Keep it</Button>
          </DialogClose>
          <Button variant="destructive">Remove</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  ),
  toast: ({ alone }) => (
    <ToastProvider duration={600_000}>
      {alone ? (
        <ToastOnMount />
      ) : (
        <p className="text-body-sm text-ink-muted">Open this fixture alone.</p>
      )}
    </ToastProvider>
  ),
  "scroll-area": () => (
    <ScrollArea className="h-32 w-64 rounded-card border border-surface-border">
      <ul className="flex flex-col gap-1 p-3 text-body-sm">
        {Array.from({ length: 14 }, (_, index) => `Order ${index + 1}`).map((order) => (
          <li key={order}>{order}</li>
        ))}
      </ul>
    </ScrollArea>
  ),
  skeleton: () => (
    <div className="flex max-w-sm flex-col gap-2">
      <Skeleton className="h-4 w-1/2" />
      <Skeleton className="h-4 w-full" />
      <Skeleton className="h-16 w-full" />
    </div>
  ),
  "empty-state": () => (
    <div className="flex max-w-2xl flex-col gap-6">
      <Card padding="none">
        <EmptyState
          title="No memory database yet"
          description="The agent writes one when it records its first decision."
        />
      </Card>
      <Card padding="none" className="flex">
        <EmptyState
          variant="page"
          media={<Ember state="idle" perspective="agent" size={72} />}
          title="No projects yet"
          description="Open a folder with your project's git clone. Fogón loads its .fogon/, or creates it."
          action={<Button variant="primary">Open a folder…</Button>}
        />
      </Card>
    </div>
  ),
  feedback: () => (
    <div className="flex max-w-md flex-col gap-4">
      <Notice title="fogond is not running" action={<Button size="sm">Retry</Button>}>
        Start it with the fogond command.
      </Notice>
      <Notice tone="warning" title="The connection is slow" />
      <Notice
        title={githubProblem("gh_missing")?.title ?? ""}
        action={<Button size="sm">Retry</Button>}
      >
        {githubProblem("gh_missing")?.fix}
      </Notice>
      <div>
        <Input
          aria-label="Port"
          aria-invalid="true"
          aria-describedby="port-error"
          defaultValue="0"
        />
        <FieldError id="port-error">Use a number from 1 to 65535.</FieldError>
      </div>
      <div>
        <Textarea aria-label="Comment" aria-describedby="comment-hint" rows={3} />
        <FieldHint id="comment-hint">Required: say what to change.</FieldHint>
      </div>
    </div>
  ),
  headings: () => (
    <div>
      <PageTitle>Service</PageTitle>
      <SectionHeading className="mt-4">Stations</SectionHeading>
    </div>
  ),
  page: () => (
    <div className="h-[28rem] overflow-hidden rounded-card border border-surface-border bg-surface-background">
      <Page
        as="div"
        header={
          <PageHeader
            title="Activity"
            description="Every run of the service, newest first."
            actions={<Button size="lg">Ask in the chat</Button>}
            tabs={
              <Tabs defaultValue="runs">
                <TabsList variant="header" aria-label="Activity views">
                  <TabsTrigger value="runs">Runs</TabsTrigger>
                  <TabsTrigger value="stats">Stats</TabsTrigger>
                </TabsList>
              </Tabs>
            }
          />
        }
      >
        <RunFilters />
        <Section title="Today" count={3}>
          <Skeleton className="h-24 w-full" />
        </Section>
        <Section title="Yesterday" count={6}>
          <Skeleton className="h-40 w-full" />
        </Section>
      </Page>
    </div>
  ),
  "page-header": () => (
    <div className="flex flex-col gap-6 overflow-hidden rounded-card border border-surface-border bg-surface-background pb-6">
      <PageHeader
        title="Service"
        status={<StatusPill status="cooking">Kitchen is hot · 4 burners on</StatusPill>}
        actions={
          <>
            <Button size="lg">Talk to the agent</Button>
            <Button size="lg" variant="primary">
              <Plus aria-hidden size={16} strokeWidth={1.75} />
              Taste it
            </Button>
          </>
        }
      />
      <PageHeader
        title="The service"
        description="One agent per project, each with its provider and runtime."
        status={<StatusPill status="idle">Kitchen is quiet</StatusPill>}
      />
      <PageHeader
        breadcrumb={<Breadcrumb items={TRAIL} />}
        title="Frontend"
        description="Cooking FOGO-2 · Landing page hero and pricing copy"
        actions={<Button size="lg">Ask in the chat</Button>}
      />
    </div>
  ),
  "status-pill": () => (
    <div className="flex flex-col items-start gap-3">
      <StatusPill status="cooking">Kitchen is hot · 4 burners on</StatusPill>
      <StatusPill status="waiting">Order up · waiting on you at the pass</StatusPill>
      <StatusPill status="idle">Kitchen is quiet</StatusPill>
      <StatusPill status="blocked">A task is blocked</StatusPill>
      <StatusPill status="failed">A run failed</StatusPill>
      <StatusPill status="done">Served</StatusPill>
    </div>
  ),
  "perspectives-row": () => (
    <div className="flex flex-col gap-4">
      <Row>
        <PerspectivesRow />
      </Row>
      <Row>
        <PerspectivesRow lit={["security", "qa"]} />
      </Row>
    </div>
  ),
  tag: () => (
    <div className="flex flex-col gap-3">
      <Row>
        {TAG_TONES.map((tone) => (
          <Tag key={tone} tone={tone} perspective="agent">
            {tone === "perspective"
              ? "asks: agent"
              : tone === "hot"
                ? ".fogon/reviews/**"
                : "gh pr view"}
          </Tag>
        ))}
      </Row>
      <Row>
        <Tag>semgrep</Tag>
        <Tag>gitleaks</Tag>
        <Tag tone="hot">src/**</Tag>
        <Tag tone="perspective" perspective="frontend">
          next: frontend
        </Tag>
        <Tag tone="perspective" perspective="qa">
          verdict: pass
        </Tag>
      </Row>
    </div>
  ),
  breadcrumb: () => (
    <div className="flex flex-col gap-3">
      <Breadcrumb items={TRAIL} />
      <Breadcrumb items={[{ label: "Service", href: "#service" }, { label: "FOGO-1" }]} />
      <Breadcrumb
        items={[
          { label: "The service", href: "#service" },
          { label: "Frontend", href: "#developer" },
          { label: "Advanced" },
        ]}
      />
    </div>
  ),
  section: () => (
    <div className="flex max-w-2xl flex-col gap-8">
      <Section title="The rail" count={3} actions={<Button size="sm">Fire one</Button>}>
        <Skeleton className="h-16 w-full" />
      </Section>
      <Section
        title="Stats"
        description="Dec 3 – Dec 10"
        actions={
          <SegmentedControl
            label="Period"
            size="sm"
            value="7"
            onValueChange={() => {}}
            options={[
              { value: "7", label: "7 days" },
              { value: "30", label: "30 days" },
            ]}
          />
        }
      >
        <Skeleton className="h-16 w-full" />
      </Section>
    </div>
  ),
  toolbar: () => <RunFilters />,
  "segmented-control": () => (
    <div className="flex flex-col items-start gap-3">
      <StatusFilter />
      <StatusFilter size="sm" />
      <SegmentedControl
        label="Theme"
        value="dark"
        onValueChange={() => {}}
        options={[
          { value: "dark", label: "Dark" },
          { value: "light", label: "Light" },
          { value: "system", label: "System", disabled: true },
        ]}
      />
    </div>
  ),
  select: ({ alone }) => (
    <div className="flex flex-wrap items-start gap-3">
      <StationSelect open={alone} />
      <StationSelect size="sm" />
      <Select
        label="Provider"
        placeholder="Pick a provider"
        onValueChange={() => {}}
        options={[
          { value: "claude-code", label: "claude-code" },
          { value: "codex", label: "codex" },
        ]}
        className="w-44"
      />
      <Select
        label="Runtime"
        value="host"
        disabled
        onValueChange={() => {}}
        options={[{ value: "host", label: "Host" }]}
        className="w-36"
      />
    </div>
  ),
  "search-input": () => (
    <div className="flex flex-col items-start gap-3">
      <IssueSearch />
      <IssueSearch initial="FOGO-2" />
      <IssueSearch size="sm" />
    </div>
  ),
  "date-range-picker": ({ alone }) => (
    <div className="flex flex-col items-start gap-3 pb-80">
      <Dates open={alone} initial={{ since: "2026-12-03", until: TODAY }} />
      <Dates />
      <Dates size="sm" initial={{ since: "2025-12-29", until: "2026-01-04" }} />
    </div>
  ),
  ...DATA_FIXTURES,
  ...PATTERN_FIXTURES,
};

/** The fixture names, in the order the page shows them: the E2E suite opens each of them. */
export const FIXTURE_NAMES: readonly string[] = Object.keys(FIXTURES);

/** The base components of `packages/ui`: every fixture, or the one named by `?fixture=`. */
export function ComponentsPage({ fixture }: { fixture: string | null }) {
  const names = fixture !== null && fixture in FIXTURES ? [fixture] : FIXTURE_NAMES;
  return (
    <div className="mt-6 flex flex-col gap-8">
      {names.map((name) => (
        <section key={name} aria-label={name} data-fixture-name={name}>
          <p className="mb-3 font-mono text-caption text-ink-muted">{name}</p>
          {FIXTURES[name]?.({ alone: names.length === 1 })}
        </section>
      ))}
    </div>
  );
}
