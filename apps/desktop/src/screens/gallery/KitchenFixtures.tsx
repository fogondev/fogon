import {
  AnswerOption,
  Bubble,
  Burner,
  BurnerCard,
  Button,
  IssueLink,
  OrderUp,
  PassLamp,
  QuickReply,
  Rail,
  RailTicket,
  stationName,
  TerminalTail,
  TicketLog,
  TicketPaper,
  Timestamp,
} from "@fogon/ui";
import type { StatusKey } from "@fogon/ui-tokens/status";
import { NOW, ZONE } from "./DataFixtures.tsx";

// The kitchen's pieces (packages/ui/src/kitchen.tsx) with the gallery's fixed clock, for `PatternFixtures.tsx`.

const at = (minutesAgo: number) => Date.parse(NOW) - minutesAgo * 60_000;

const TICKETS = [
  { key: "FOGO-4", title: "Rate-limit the waitlist endpoint", ago: 2 * 24 * 60 },
  { key: "FOGO-5", title: "Devlog RSS feed", ago: 26 * 60 },
  { key: "FOGO-6", title: "Privacy notice for the waitlist form with a long title", ago: 90 },
  { key: "FOGO-9", title: "Move DNS", ago: 12 },
];

/** The rail with four tickets, the second one's detail open. */
export function RailFixture() {
  return (
    <div className="max-w-4xl">
      <Rail label="The rail">
        {TICKETS.map((ticket, index) => (
          <RailTicket
            key={ticket.key}
            index={index}
            issueKey={ticket.key}
            title={ticket.title}
            meta={
              <span>
                fired <Timestamp at={at(ticket.ago)} now={Date.parse(NOW)} timeZone={ZONE} />
              </span>
            }
            footer="for fogondev/fogon"
            selected={index === 1}
            onSelect={() => undefined}
          />
        ))}
      </Rail>
    </div>
  );
}

const BURNERS: {
  agent: string;
  role: string;
  state?: StatusKey;
  status: StatusKey;
  issue?: string;
}[] = [
  { agent: "developer", role: "developer", state: "cooking", status: "cooking", issue: "FOGO-2" },
  { agent: "ci-gate", role: "devops", state: "waiting", status: "waiting", issue: "FOGO-8" },
  { agent: "qa", role: "qa", state: "blocked", status: "blocked", issue: "FOGO-7" },
  { agent: "chief-of-staff", role: "chief-of-staff", status: "idle" },
  { agent: "architect", role: "architect", state: "failed", status: "failed", issue: "FOGO-9" },
];

/** A burner per state: cooking, waiting on you, blocked, resting and failed. */
export function BurnerCardFixture() {
  return (
    <div className="flex flex-col gap-6">
      <ul className="grid max-w-5xl grid-cols-[repeat(auto-fill,minmax(184px,1fr))] gap-3">
        {BURNERS.map((burner) => (
          <BurnerCard
            key={burner.agent}
            station={burner.role}
            agent={burner.agent}
            name={stationName(burner.agent)}
            state={burner.state}
            status={burner.status}
            issue={
              burner.issue === undefined ? (
                "Nothing on the burner"
              ) : (
                <IssueLink
                  issueKey={burner.issue}
                  title="Landing page hero and pricing copy"
                  wrap
                />
              )
            }
            time={
              burner.issue === undefined ? undefined : (
                <>
                  lit <Timestamp at={at(40)} now={Date.parse(NOW)} timeZone={ZONE} />
                </>
              )
            }
            {...(burner.issue === undefined ? {} : { onSelect: () => undefined })}
            selected={burner.agent === "qa"}
          />
        ))}
      </ul>
      {/* An ultrawide's card (320 px): the stove and the character grow by 30 %. */}
      <ul aria-label="A wide burner" className="grid w-80 grid-cols-1">
        <BurnerCard
          station="developer"
          agent="developer"
          name="Developer"
          state="cooking"
          issue={<IssueLink issueKey="FOGO-2" title="Landing page hero and pricing copy" wrap />}
        />
      </ul>
    </div>
  );
}

/** The lamp on and off. */
export function PassLampFixture() {
  return (
    <div className="grid max-w-xl grid-cols-2 gap-4">
      {/* The lamp hangs from the panel's top edge: up through its padding, as in the service board's aside. */}
      <div className="rounded-card bg-surface-aside p-4">
        <PassLamp lit className="-mt-4" />
      </div>
      <div className="rounded-card bg-surface-aside p-4">
        <PassLamp lit={false} className="-mt-4" />
      </div>
    </div>
  );
}

/** The first order up (ringing, the primary) and the next one. */
export function OrderUpFixture() {
  return (
    <div className="flex max-w-sm flex-col gap-3 rounded-card bg-surface-aside p-4">
      <PassLamp lit />
      <OrderUp
        title="Order up!"
        ringing
        lit
        issue={<IssueLink issueKey="FOGO-1" title="Waitlist API with double opt-in" wrap />}
        onSelect={() => undefined}
        action={
          <Button variant="primary" size="lg" className="w-full">
            Taste it
          </Button>
        }
      >
        2 PRs ready to taste · up 5d ago
      </OrderUp>
      <OrderUp
        title="Order up!"
        issue={<IssueLink issueKey="FOGO-8" title="Status badge in the README" wrap />}
        action={
          <Button size="lg" className="w-full">
            Taste it
          </Button>
        }
      >
        1 PR ready to taste · up 1h ago
      </OrderUp>
    </div>
  );
}

const ACTIONS = [
  "Read site/src/pages/index.astro",
  "Grep pricing",
  "Edit site/src/components/Hero.astro",
  "Bash pnpm --filter site test",
  "Edit site/src/components/Pricing.astro",
];

/** A card's last three actions, and a station's numbered log while it cooks. */
export function TerminalTailFixture() {
  return (
    <div className="grid max-w-4xl grid-cols-2 gap-4">
      <TerminalTail
        label="Last actions"
        lines={ACTIONS.slice(-3).map((text, i) => ({ id: i, text }))}
      />
      <TerminalTail
        label="Log"
        numbered
        live
        lines={ACTIONS.map((text, i) => ({ id: i, text, failed: i === 3 }))}
      />
    </div>
  );
}

/** The chat's own pieces: the human's bubble, the Chief of Staff's answer options, the quick replies. */
export function BubbleFixture() {
  return (
    <div className="flex max-w-xl flex-col items-end gap-2">
      <Bubble>Add Google sign-in to the waitlist</Bubble>
      <Bubble>
        Everyone, and keep the email login as it is. Two lines, so the bubble wraps its text.
      </Bubble>
    </div>
  );
}

export function AnswerOptionFixture() {
  return (
    <div className="flex flex-wrap gap-2">
      <AnswerOption>Free and Pro</AnswerOption>
      <AnswerOption>Free, Pro and Team</AnswerOption>
      <AnswerOption disabled>Answered elsewhere</AnswerOption>
    </div>
  );
}

export function QuickReplyFixture() {
  return (
    <div className="flex flex-wrap gap-2">
      <QuickReply>What is blocking FOGO-14?</QuickReply>
      <QuickReply>Summarize yesterday</QuickReply>
      <QuickReply disabled>Sending…</QuickReply>
    </div>
  );
}

/** The ticket panel's head: the paper taken off the rail, in a panel's width on the aside surface. */
export function TicketPaperFixture() {
  return (
    <div className="flex w-96 flex-col gap-6 rounded-card bg-surface-aside p-5">
      <TicketPaper
        issueKey="FOGO-2"
        title="Landing page hero and pricing copy"
        meta={
          <>
            lit <Timestamp at={at(40)} now={Date.parse(NOW)} timeZone={ZONE} />
          </>
        }
        footer="for fogondev/fogon"
      />
      <TicketPaper
        issueKey="FOGO-6"
        title="Privacy notice for the waitlist form, with a title long enough to need a third line"
        meta="waiting 5d 13h"
      />
    </div>
  );
}

/** A ticket's runs, newest first: one cooking, one done, one failed, one with no station. */
export function TicketLogFixture() {
  const when = (minutesAgo: number) => (
    <Timestamp at={at(minutesAgo)} now={Date.parse(NOW)} timeZone={ZONE} />
  );
  return (
    <div className="w-96 rounded-card bg-surface-aside p-5">
      <TicketLog
        label="Runs"
        entries={[
          {
            id: "4",
            station: "qa",
            agent: "qa",
            name: "QA",
            status: "cooking",
            at: when(3),
            detail: "3m · 8.1k tokens",
          },
          {
            id: "3",
            station: "developer",
            agent: "developer",
            name: "Developer",
            status: "done",
            at: when(40),
            detail: "34m · 99.4k tokens",
          },
          {
            id: "2",
            station: "devops",
            agent: "ci-gate",
            name: "CI gate",
            status: "failed",
            at: when(90),
            detail: "2m",
          },
          { id: "1", station: "unmapped", name: "No station", status: "failed", at: when(300) },
        ]}
      />
    </div>
  );
}

/** The stove on its own (the ticket panel's burner), per state. */
export function BurnerFixture() {
  return (
    <div className="flex flex-wrap gap-6">
      <Burner station="developer" agent="developer" state="cooking" />
      <Burner station="devops" agent="ci-gate" state="waiting" />
      <Burner station="qa" agent="qa" />
    </div>
  );
}
