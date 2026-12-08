import {
  BUTTON_VARIANTS,
  Button,
  Card,
  CHIP_TONES,
  Chip,
  CONTROL_SIZES,
  Dialog,
  DialogClose,
  DialogContent,
  DialogFooter,
  DialogTrigger,
  EmptyState,
  FieldError,
  IconButton,
  Input,
  Notice,
  PageTitle,
  ScrollArea,
  SectionHeading,
  Skeleton,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  Textarea,
  ToastProvider,
  Tooltip,
  TooltipProvider,
  useToast,
} from "@fogon/ui";
import { Plus, Settings, Trash2 } from "lucide-react";
import { type ReactNode, useEffect } from "react";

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

/** Whether a fixture is shown alone (the dialogs open by themselves then, and stay closed in the full page). */
interface Context {
  alone: boolean;
}

/** Every fixture of `packages/ui`: one entry per component, each showing all of its variants and sizes. */
const FIXTURES: Record<string, (context: Context) => ReactNode> = {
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
      <Textarea aria-label="Notes" placeholder="Textarea" />
    </div>
  ),
  chips: () => (
    <Row>
      {CHIP_TONES.map((tone) => (
        <Chip key={tone} tone={tone}>
          {tone}
        </Chip>
      ))}
    </Row>
  ),
  cards: () => (
    <Card className="max-w-sm">
      <SectionHeading>Station: grill</SectionHeading>
      <p className="mt-1 text-body-sm text-ink-muted">A card groups related content.</p>
    </Card>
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
      <DialogContent title="Rename station" description="Pick a name the brigade will recognize.">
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
    <EmptyState
      className="max-w-md"
      title="No orders on the pass"
      description="The kitchen is quiet. Fire the first one."
      action={<Button variant="primary">New order</Button>}
    />
  ),
  feedback: () => (
    <div className="flex max-w-md flex-col gap-4">
      <Notice title="fogond is not running" action={<Button size="sm">Retry</Button>}>
        Start it with the fogond command.
      </Notice>
      <Notice tone="warning" title="The connection is slow" />
      <div>
        <Input
          aria-label="Port"
          aria-invalid="true"
          aria-describedby="port-error"
          defaultValue="0"
        />
        <FieldError id="port-error">Use a number from 1 to 65535.</FieldError>
      </div>
    </div>
  ),
  headings: () => (
    <div>
      <PageTitle>Service</PageTitle>
      <SectionHeading className="mt-4">Stations</SectionHeading>
    </div>
  ),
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
