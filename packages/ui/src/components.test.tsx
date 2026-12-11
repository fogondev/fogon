import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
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
} from "./index.ts";

const HEIGHTS = { xs: "24", sm: "28", default: "32", lg: "36", xl: "48" } as const;

describe("AC8: sizes and variants", () => {
  it("sets every control height only through the size prop", () => {
    for (const size of CONTROL_SIZES) {
      const { unmount } = render(
        <>
          <Button size={size}>b</Button>
          <Input size={size} aria-label="i" />
        </>,
      );
      for (const element of [screen.getByRole("button"), screen.getByRole("textbox")]) {
        expect(element.className).toContain(`--fogon-control-height-${size}`);
      }
      unmount();
    }
    expect(Object.keys(HEIGHTS)).toEqual([...CONTROL_SIZES]);
  });

  it("reads a control at body size (14 px) from 28 px up, and one step down only at 24 px", () => {
    const expected = {
      xs: "text-body-sm",
      sm: "text-body",
      default: "text-body",
      lg: "text-body",
      xl: "text-body-lg",
    };
    for (const size of CONTROL_SIZES) {
      const { unmount } = render(<Button size={size}>b</Button>);
      expect(screen.getByRole("button").className.split(" ")).toContain(expected[size]);
      unmount();
    }
  });

  it("renders every button variant, icon button, chip tone, card, skeleton and textarea", () => {
    render(
      <>
        {BUTTON_VARIANTS.map((variant) => (
          <Button key={variant} variant={variant}>
            {variant}
          </Button>
        ))}
        {CHIP_TONES.map((tone) => (
          <Chip key={tone} tone={tone}>
            {tone}
          </Chip>
        ))}
        <Card>card</Card>
        <Skeleton />
        <Textarea aria-label="notes" size="lg" />
        <ScrollArea className="h-10">scrolls</ScrollArea>
      </>,
    );
    expect(screen.getAllByRole("button")).toHaveLength(BUTTON_VARIANTS.length);
    expect(screen.getByText("primary").className).toContain("bg-primary");
    expect((screen.getByRole("textbox") as HTMLTextAreaElement).className).toContain(
      "--fogon-control-height-lg",
    );
    expect(screen.getByText("scrolls")).toBeTruthy();
  });

  it("keeps a conflicting class from the caller and the type scale together", () => {
    render(<Button className="text-caption text-ink-muted">x</Button>);
    const classes = screen.getByRole("button").className;
    expect(classes).toContain("text-caption");
    expect(classes).toContain("text-ink-muted");
  });

  it("renders a button as another element with asChild", () => {
    render(
      <Button asChild>
        <a href="https://example.com">Open the service page</a>
      </Button>,
    );
    expect(screen.getByRole("link", { name: "Open the service page" }).className).toContain(
      "rounded-control",
    );
  });
});

describe("AC9: accessibility", () => {
  it("gives an icon button its label as the accessible name", () => {
    render(<IconButton label="Close panel">x</IconButton>);
    expect(screen.getByRole("button", { name: "Close panel" })).toBeTruthy();
  });

  it("fails an icon button without an accessible name", () => {
    const silence = (event: ErrorEvent) => event.preventDefault();
    window.addEventListener("error", silence);
    try {
      expect(() => render(<IconButton label="">x</IconButton>)).toThrow(/accessible name/);
      expect(() =>
        // @ts-expect-error a missing label is a type error as well as a runtime one
        render(<IconButton>x</IconButton>),
      ).toThrow(/accessible name/);
    } finally {
      window.removeEventListener("error", silence);
    }
  });

  it("traps focus in a dialog, closes it on Escape and returns focus to the trigger", async () => {
    const user = userEvent.setup();
    render(
      <Dialog>
        <DialogTrigger asChild>
          <Button>Open</Button>
        </DialogTrigger>
        <DialogContent title="Rename station" description="Pick a new name.">
          <Input aria-label="Name" />
          <DialogFooter>
            <DialogClose asChild>
              <Button>Cancel</Button>
            </DialogClose>
          </DialogFooter>
        </DialogContent>
      </Dialog>,
    );
    const trigger = screen.getByRole("button", { name: "Open" });
    await user.click(trigger);
    const dialog = await screen.findByRole("dialog", { name: "Rename station" });
    expect(dialog.getAttribute("aria-describedby")).toBeTruthy();
    for (let press = 0; press < 8; press += 1) {
      await user.tab();
      expect(dialog.contains(document.activeElement)).toBe(true);
    }
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(document.activeElement).toBe(trigger);
  });

  it("starts on the first field of a dialog that holds one, even a confirm dialog", async () => {
    const user = userEvent.setup();
    render(
      <Dialog>
        <DialogTrigger asChild>
          <Button>Send back</Button>
        </DialogTrigger>
        <DialogContent confirm title="Send this issue back?">
          <Textarea aria-label="Comment" />
          <DialogFooter>
            <DialogClose asChild>
              <Button>Cancel</Button>
            </DialogClose>
            <Button variant="destructive">Send it back</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>,
    );
    await user.click(screen.getByRole("button", { name: "Send back" }));
    await screen.findByRole("dialog", { name: "Send this issue back?" });
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Comment" })),
    );
  });

  it("starts on Cancel in a confirm dialog without fields, the safe answer first", async () => {
    const user = userEvent.setup();
    render(
      <Dialog>
        <DialogTrigger asChild>
          <Button>Merge</Button>
        </DialogTrigger>
        <DialogContent confirm title="Merge this issue?">
          <p>Two pull requests.</p>
          <DialogFooter>
            <DialogClose asChild>
              <Button>Cancel</Button>
            </DialogClose>
            <Button variant="destructive">Merge</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>,
    );
    await user.click(screen.getByRole("button", { name: "Merge" }));
    await screen.findByRole("dialog", { name: "Merge this issue?" });
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("button", { name: "Cancel" })),
    );
  });

  it("draws a text area without the native resize grip", () => {
    render(<Textarea aria-label="Comment" />);
    expect(screen.getByRole("textbox", { name: "Comment" }).className).toContain("resize-none");
  });

  it("moves between tabs with the arrow keys", async () => {
    const user = userEvent.setup();
    render(
      <Tabs defaultValue="one">
        <TabsList aria-label="Views">
          <TabsTrigger value="one">One</TabsTrigger>
          <TabsTrigger value="two">Two</TabsTrigger>
        </TabsList>
        <TabsContent value="one">first</TabsContent>
        <TabsContent value="two">second</TabsContent>
      </Tabs>,
    );
    await user.click(screen.getByRole("tab", { name: "One" }));
    await user.keyboard("{ArrowRight}");
    expect(screen.getByRole("tab", { name: "Two" }).getAttribute("aria-selected")).toBe("true");
    expect(screen.getByText("second")).toBeTruthy();
    await user.keyboard("{ArrowLeft}");
    expect(screen.getByRole("tab", { name: "One" }).getAttribute("aria-selected")).toBe("true");
  });

  it("describes an element with a tooltip on focus", async () => {
    const user = userEvent.setup();
    render(
      <TooltipProvider>
        <Tooltip content="Saves the draft">
          <Button>Save</Button>
        </Tooltip>
      </TooltipProvider>,
    );
    await user.tab();
    expect((await screen.findAllByText("Saves the draft")).length).toBeGreaterThan(0);
  });
});

function Fire() {
  const toast = useToast();
  return (
    <Button onClick={() => toast({ title: "Order up!", description: "FOGO-1 shipped" })}>
      Fire
    </Button>
  );
}

function Twice() {
  const toast = useToast();
  return (
    <Button
      onClick={() => {
        toast({ id: "shipped", title: "Order up!" });
        toast({ id: "shipped", title: "Order up!" });
        toast({ title: "No id" });
        toast({ title: "No id" });
      }}
    >
      Fire twice
    </Button>
  );
}

describe("AC9b: feedback and headings", () => {
  it("shows a toast for a finished action, which can be dismissed", async () => {
    const user = userEvent.setup();
    render(
      <ToastProvider>
        <Fire />
      </ToastProvider>,
    );
    await user.click(screen.getByRole("button", { name: "Fire" }));
    expect(await screen.findByText("Order up!")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Dismiss" }));
    await waitFor(() => expect(screen.queryByText("Order up!")).toBeNull());
  });

  it("replaces a toast that has the same id instead of stacking a copy", async () => {
    const user = userEvent.setup();
    render(
      <ToastProvider>
        <Twice />
      </ToastProvider>,
    );
    await user.click(screen.getByRole("button", { name: "Fire twice" }));
    expect(await screen.findAllByText("Order up!")).toHaveLength(1);
    expect(screen.getAllByText("No id")).toHaveLength(2);
  });

  it("needs a provider to toast", () => {
    const silence = (event: ErrorEvent) => event.preventDefault();
    window.addEventListener("error", silence);
    try {
      expect(() => render(<Fire />)).toThrow(/ToastProvider/);
    } finally {
      window.removeEventListener("error", silence);
    }
  });

  it("announces a failure notice as an alert and a warning as a status", () => {
    render(
      <>
        <Notice title="fogond is not running">Start it with fogond.</Notice>
        <Notice tone="warning" title="Slow connection" action={<Button>Retry</Button>} />
      </>,
    );
    expect(screen.getByRole("alert").textContent).toContain("fogond is not running");
    expect(screen.getByRole("status").textContent).toContain("Slow connection");
    expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
  });

  it("puts a field error under its field", () => {
    render(
      <>
        <Input aria-label="Port" aria-invalid="true" aria-describedby="port-error" />
        <FieldError id="port-error">Use a number from 1 to 65535.</FieldError>
      </>,
    );
    const input = screen.getByRole("textbox", { name: "Port" });
    expect(document.getElementById(input.getAttribute("aria-describedby") ?? "")?.textContent).toBe(
      "Use a number from 1 to 65535.",
    );
  });

  it("renders the shared empty state with its one action", () => {
    render(
      <EmptyState
        title="No orders yet"
        description="The kitchen is quiet."
        action={<Button>New order</Button>}
      />,
    );
    expect(screen.getByText("No orders yet")).toBeTruthy();
    expect(screen.getByRole("button", { name: "New order" })).toBeTruthy();
  });

  it("renders one page title (h1) and section headings (h2)", () => {
    render(
      <>
        <PageTitle>Service</PageTitle>
        <SectionHeading>Stations</SectionHeading>
      </>,
    );
    expect(screen.getByRole("heading", { level: 1, name: "Service" })).toBeTruthy();
    expect(screen.getByRole("heading", { level: 2, name: "Stations" })).toBeTruthy();
  });
});

describe("AC10: destructive styling only inside a confirm dialog", () => {
  it("renders the destructive button neutral outside a confirm dialog", () => {
    render(<Button variant="destructive">Delete</Button>);
    const classes = screen.getByRole("button", { name: "Delete" }).className;
    expect(classes).not.toContain("bg-status-destructive");
    expect(classes).toContain("bg-surface-raised");
  });

  it("renders it neutral in a dialog that is not a confirm dialog", async () => {
    render(
      <Dialog defaultOpen>
        <DialogContent title="Details">
          <Button variant="destructive">Delete</Button>
        </DialogContent>
      </Dialog>,
    );
    const button = await screen.findByRole("button", { name: "Delete" });
    expect(button.className).not.toContain("bg-status-destructive");
  });

  it("turns destructive inside a confirm dialog, and the icon button too", async () => {
    render(
      <Dialog defaultOpen>
        <DialogContent confirm title="Delete station?">
          <Button variant="destructive">Delete</Button>
          <IconButton label="Remove" variant="destructive">
            x
          </IconButton>
        </DialogContent>
      </Dialog>,
    );
    expect((await screen.findByRole("button", { name: "Delete" })).className).toContain(
      "bg-status-destructive",
    );
    expect(screen.getByRole("button", { name: "Remove" }).className).toContain(
      "bg-status-destructive",
    );
  });
});
