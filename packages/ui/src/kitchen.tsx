import { type RoleKey, stationRole } from "@fogon/ui-tokens/roles";
import { STATUSES, type StatusKey } from "@fogon/ui-tokens/status";
import { ConciergeBell } from "lucide-react";
import {
  type ButtonHTMLAttributes,
  type CSSProperties,
  type HTMLAttributes,
  type ReactNode,
  type Ref,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import { StationAvatar } from "./avatar.tsx";
import { useChangeFlash } from "./change-flash.ts";
import { cn } from "./lib/cn.ts";
import { StatusBadge } from "./status.tsx";

/*
 * The kitchen's own pieces, drawn from Andrew's KitchenV2 and LiveLine boards (design/critique/reference-study.md,
 * section 5.4): the rail with its paper tickets, the burners with each station's character standing on its stove, the
 * pass under the lamps, and the terminal tail of a station's last actions. Tokens only, both themes.
 */

/** Each role's ink, so a burner's lit petals and its name wear the station's colour. Static, so Tailwind sees them. */
const ROLE_INK: Readonly<Record<RoleKey, string>> = {
  "chief-of-staff": "text-role-chief-of-staff",
  developer: "text-role-developer",
  qa: "text-role-qa",
  "ci-gate": "text-role-ci-gate",
  architect: "text-role-architect",
  devops: "text-role-devops",
  ciso: "text-role-ciso",
  unknown: "text-ink-muted",
};

/** A station's ink class (`text-role-developer`): its name on the burner and on the line wears it. */
export function roleInk(station: string, agent?: string): string {
  return ROLE_INK[stationRole(station, agent)];
}

/**
 * Which of a list's items arrived after it first showed: a ticket fired onto the rail, a new action line, an order
 * up. Those rise in once (`fogon-rise`); what was there on the first render never moves, so a screen loads still.
 */
export function useArrivals(
  ids: readonly (string | number)[] | undefined,
): ReadonlySet<string | number> {
  const seen = useRef<Set<string | number> | null>(null);
  if (ids === undefined) {
    return EMPTY;
  }
  if (seen.current === null) {
    seen.current = new Set(ids);
    return EMPTY;
  }
  const known = seen.current;
  return new Set(ids.filter((id) => !known.has(id)));
}

const EMPTY: ReadonlySet<string | number> = new Set();

/** Props of {@link Rail}. */
export interface RailProps extends HTMLAttributes<HTMLUListElement> {
  /** The list's accessible name ("The rail"). */
  label: string;
  ref?: Ref<HTMLUListElement>;
}

/**
 * Whether a sideways scroller hides content past its end: true while it can still scroll right. Measured on scroll,
 * whenever its box or an item changes size, and when items come or go.
 */
function useHiddenEnd(): [boolean, (node: HTMLElement | null) => void] {
  const [hidden, setHidden] = useState(false);
  const [node, setNode] = useState<HTMLElement | null>(null);
  const measure = useCallback((el: HTMLElement) => {
    setHidden(el.scrollLeft + el.clientWidth < el.scrollWidth - 1);
  }, []);
  useEffect(() => {
    if (node === null) {
      return;
    }
    measure(node);
    const onScroll = () => measure(node);
    node.addEventListener("scroll", onScroll, { passive: true });
    const observer =
      typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => measure(node));
    const watchChildren = () => {
      observer?.disconnect();
      observer?.observe(node);
      for (const child of node.children) {
        observer?.observe(child);
      }
      measure(node);
    };
    watchChildren();
    // A ticket fired onto the rail (or taken off it) changes what overflows without resizing the rail.
    const tickets =
      typeof MutationObserver === "undefined" ? null : new MutationObserver(watchChildren);
    tickets?.observe(node, { childList: true });
    return () => {
      node.removeEventListener("scroll", onScroll);
      observer?.disconnect();
      tickets?.disconnect();
    };
  }, [node, measure]);
  return [hidden, setNode];
}

/**
 * The ticket rail: a steel bar the {@link RailTicket}s hang from, oldest first. It shows every ticket a wide window
 * holds and scrolls sideways inside itself when they do not fit (never the page); while tickets hide past its end,
 * its last 32 px fade out, so a ticket cut by the edge reads as "more this way", not as a clipping bug.
 */
export function Rail({ label, className, children, ref, ...props }: RailProps) {
  const [more, track] = useHiddenEnd();
  const refs = useCallback(
    (node: HTMLUListElement | null) => {
      track(node);
      if (typeof ref === "function") {
        ref(node);
      } else if (ref) {
        ref.current = node;
      }
    },
    [ref, track],
  );
  return (
    <div data-rail className={cn("relative min-w-0", className)}>
      {/* The bar: the clips hang from it, so it is drawn first, behind them. */}
      <div aria-hidden className="absolute inset-x-0 top-1 h-2 rounded-full bg-line-control" />
      <ul
        ref={refs}
        aria-label={label}
        data-more={more ? "end" : undefined}
        // Room under the paper for its shadow and its tilt; the scrollbar sits under the shadow.
        className="fogon-rail-scroller relative flex min-w-0 gap-3 overflow-x-auto px-2 pb-6"
        {...props}
      >
        {children}
      </ul>
    </div>
  );
}

/** The tilt of the tickets by position, a fixed sequence (static: reduced motion keeps it), from the reference. */
const TILTS = [-1.2, 0.8, -0.4, 1.1, -0.9, 0.5, -0.6, 1] as const;

/** Props of {@link RailTicket}. */
export interface RailTicketProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "title"> {
  /** The issue's key, printed big on the paper (`FOGO-12`). */
  issueKey: string;
  /** The issue's title; two lines at most. */
  title: ReactNode;
  /** The corner of the paper: when it was fired (a `Timestamp`). */
  meta?: ReactNode;
  /** Under the dashed rule: where it goes ("for fogondev/fogon"). */
  footer?: ReactNode;
  /** The ticket's position on the rail: picks its tilt. */
  index?: number;
  /** The ticket whose detail is open. */
  selected?: boolean;
  /** It was just fired onto the rail (see {@link useArrivals}): it drops onto its clip and swings once. */
  arriving?: boolean;
  /** Opens the ticket; without it the paper is not a button. */
  onSelect?: () => void;
}

/**
 * One ticket on the rail: paper hanging from a clip, the key in mono heavy type, the title, when it was fired and
 * where it goes. Tilted a little by its position from 1100 px (flat on a narrow window, where the rail is short). A
 * button when it opens something: the data attributes go to it.
 */
export function RailTicket({
  issueKey,
  title,
  meta,
  footer,
  index = 0,
  selected = false,
  arriving = false,
  onSelect,
  className,
  ...props
}: RailTicketProps) {
  const tilt = { "--fogon-ticket-tilt": `${TILTS[index % TILTS.length]}deg` } as CSSProperties;
  const paper = cn(
    "flex w-50 flex-col gap-1.5 rounded-paper border-t-2 border-dashed border-line-paper bg-surface-paper px-3.5 pt-3 pb-3 text-left text-ink-on-paper shadow-paper transition-transform duration-(--fogon-duration-base) rail:rotate-(--fogon-ticket-tilt)",
    onSelect !== undefined && "cursor-pointer hover:-translate-y-0.5 rail:hover:rotate-0",
    selected && "-translate-y-1 outline-2 outline-offset-2 outline-fire-flame rail:rotate-0",
    className,
  );
  const body = (
    <>
      <span className="flex items-baseline justify-between gap-2 font-mono text-label text-ink-on-paper/70">
        <span className="text-body-lg font-extrabold tracking-tight text-ink-on-paper">
          {issueKey}
        </span>
        {meta}
      </span>
      <span className="line-clamp-2 min-h-10 text-body font-semibold">{title}</span>
      {footer === undefined ? null : (
        <span className="truncate border-t border-dashed border-line-paper pt-1.5 font-mono text-label text-ink-on-paper/70">
          {footer}
        </span>
      )}
    </>
  );
  return (
    <li
      data-rail-ticket
      className={cn(
        "relative flex shrink-0 flex-col items-center pt-1.5",
        arriving && "fogon-hang",
      )}
    >
      {onSelect === undefined ? (
        <div className={paper} style={tilt}>
          {body}
        </div>
      ) : (
        <button
          type="button"
          aria-current={selected ? "true" : undefined}
          onClick={onSelect}
          className={paper}
          style={tilt}
          {...props}
        >
          {body}
        </button>
      )}
      {/* The clip that holds the paper on the bar, over the paper's top edge. */}
      <span
        aria-hidden
        className="absolute top-0 left-1/2 h-3 w-7 -translate-x-1/2 rounded-paper bg-ink-quiet"
      />
    </li>
  );
}

/** Props of {@link TicketPaper}. */
export interface TicketPaperProps extends Omit<HTMLAttributes<HTMLDivElement>, "title"> {
  /** The issue's key, printed big on the paper (`FOGO-12`). */
  issueKey: string;
  /** The issue's title, at the panel's heading size. */
  title: ReactNode;
  /** The paper's corner: how old the ticket is where it stands ("fired 10:42", "lit 40m ago"). */
  meta?: ReactNode;
  /** Under the dashed rule: where it goes ("for fogondev/fogon"). */
  footer?: ReactNode;
  /**
   * The key and the title are already a heading elsewhere (the panel's, for screen readers): hide them here, so they
   * are not read twice. The corner and the footer stay readable.
   */
  titleHidden?: boolean;
}

/**
 * One issue's ticket taken off the rail, at the size of a panel's head: the same paper, clip and dashed tear line as
 * a {@link RailTicket}, the key in mono heavy type, the title at the heading size, how old it is and where it goes.
 * Slightly tilted (static: reduced motion keeps it), so it reads as the paper the rail holds, not as a card.
 */
export function TicketPaper({
  issueKey,
  title,
  meta,
  footer,
  titleHidden = false,
  className,
  ...props
}: TicketPaperProps) {
  return (
    <div
      data-ticket-paper
      // A ticket stays ticket-sized (28 rem at most): in a full-width sheet it does not stretch into a banner.
      className={cn("relative flex w-full max-w-md min-w-0 flex-col pt-1.5", className)}
      {...props}
    >
      <div
        className="flex min-w-0 flex-col gap-2 rounded-paper border-t-2 border-dashed border-line-paper bg-surface-paper px-5 pt-4 pb-4 text-ink-on-paper shadow-paper rotate-(--fogon-ticket-tilt)"
        style={{ "--fogon-ticket-tilt": "-0.6deg" } as CSSProperties}
      >
        <span className="flex min-w-0 items-baseline justify-between gap-3 font-mono text-label text-ink-on-paper/70">
          <span
            aria-hidden={titleHidden || undefined}
            className="text-body-lg font-extrabold tracking-tight text-ink-on-paper"
          >
            {issueKey}
          </span>
          {meta === undefined ? null : <span className="min-w-0 truncate">{meta}</span>}
        </span>
        <span
          aria-hidden={titleHidden || undefined}
          className="line-clamp-3 text-title leading-7 font-bold tracking-title text-balance"
        >
          {title}
        </span>
        {footer === undefined ? null : (
          <span className="truncate border-t border-dashed border-line-paper pt-2 font-mono text-label text-ink-on-paper/70">
            {footer}
          </span>
        )}
      </div>
      {/* The clip that held it on the rail, over the paper's top edge. */}
      <span
        aria-hidden
        className="absolute top-0 left-1/2 h-3 w-9 -translate-x-1/2 rounded-paper bg-ink-quiet"
      />
    </div>
  );
}

/** One entry of a {@link TicketLog}: a station's turn on the ticket. */
export interface TicketLogEntry {
  /** Stable across renders (the run's id). */
  id: string;
  /** The station's role slug: its character and its colour. */
  station: string;
  /** The agent's name (the CI gate is found by it). */
  agent?: string;
  /** The station's name, in its role's colour. */
  name: string;
  /** How the turn went, in the one vocabulary (`runStatus`); the character wears it. */
  status: StatusKey;
  /** A finer word for the badge. */
  statusLabel?: string;
  /** When it started (a `Timestamp`). */
  at?: ReactNode;
  /** One quiet line of figures: how long, how many tokens. */
  detail?: ReactNode;
}

/** Props of {@link TicketLog}. */
export interface TicketLogProps extends HTMLAttributes<HTMLOListElement> {
  /** The list's accessible name ("Runs"). */
  label: string;
  entries: readonly TicketLogEntry[];
}

/**
 * Who did what on a ticket, as the reference's ticket log: each turn is the station's character wearing how it went
 * (cooking while it runs, gold when done, ash when it failed), its name in its colour, the state in words, when, and
 * a quiet line of figures; the turns are joined by a hairline, newest first.
 */
export function TicketLog({ label, entries, className, ...props }: TicketLogProps) {
  return (
    <ol
      aria-label={label}
      data-ticket-log
      className={cn("flex min-w-0 flex-col", className)}
      {...props}
    >
      {entries.map((entry, index) => (
        <li key={entry.id} className="relative flex min-w-0 gap-3 pb-4 last:pb-0">
          {index < entries.length - 1 ? (
            <span
              aria-hidden
              className="absolute top-10 bottom-1 left-4 w-px -translate-x-1/2 bg-line-divider"
            />
          ) : null}
          <StationAvatar
            station={entry.station}
            agent={entry.agent}
            state={entry.status}
            size="lg"
          />
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <div className="flex min-h-8 min-w-0 items-center gap-3">
              <span
                className={cn(
                  "min-w-0 flex-1 truncate text-body font-semibold",
                  roleInk(entry.station, entry.agent),
                )}
              >
                {entry.name}
              </span>
              {entry.at === undefined ? null : (
                <span className="shrink-0 text-label text-ink-faint">{entry.at}</span>
              )}
            </div>
            <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
              <StatusBadge
                status={entry.status}
                label={entry.statusLabel ?? STATUSES[entry.status].label}
                size="sm"
              />
              {entry.detail === undefined ? null : (
                <span className="font-mono text-label text-ink-faint tabular-nums">
                  {entry.detail}
                </span>
              )}
            </div>
          </div>
        </li>
      ))}
    </ol>
  );
}

/** How many of the burner's eight petals burn, and in which ink, per state. */
type Flame = { lit: readonly number[]; ink: "role" | "core" };

/** Cooking lights every petal in the role's colour; waiting on you keeps three low ones in Core; the rest are off. */
function flameOf(state: StatusKey | undefined): Flame {
  if (state === "cooking") {
    return { lit: [0, 1, 2, 3, 4, 5, 6, 7], ink: "role" };
  }
  if (state === "waiting") {
    return { lit: [3, 4, 5], ink: "core" };
  }
  return { lit: [], ink: "role" };
}

/** A petal: a drop pointing out from the burner's centre. */
const PETAL = "M0 -9 C 4.5 -3.5, 4.5 3, 0 6 C -4.5 3, -4.5 -3.5, 0 -9 Z";

/** Props of {@link Burner}. */
export interface BurnerProps {
  /** The station's role slug: its character, its colour. */
  station: string;
  /** The agent's name (the CI gate is found by it). */
  agent?: string;
  /** The character's state: it lights the petals and wakes the character. None: the station rests, awake. */
  state?: StatusKey;
  className?: string;
}

/**
 * The stove seen from above, with the station's character standing on it: rings, a cap and eight flame petals lit
 * by the state (all of them in the role's colour while cooking, three low ones in Core while waiting on you, none
 * otherwise). A warm glow sits under a lit burner. 120 px; inside a container wider than 16 rem (an ultrawide's
 * burner card) 30 % bigger. Decorative: whatever holds it says the state in words.
 */
export function Burner({ station, agent, state, className }: BurnerProps) {
  const flame = flameOf(state);
  const lit = new Set(flame.lit);
  return (
    <div
      aria-hidden
      data-burner
      data-burner-state={state ?? "resting"}
      data-lit={flame.lit.length}
      className={cn(
        // A wide card gets a stove and a character 30 % bigger from 16 rem inside, 60 % from 24 rem (a row of an
        // ultrawide's board): the room goes to what the human wants to see. `zoom` scales the drawing and its layout
        // box together.
        "relative grid size-30 shrink-0 place-items-center @min-[16rem]:[zoom:1.3] @min-[24rem]:[zoom:1.6]",
        roleInk(station, agent),
        className,
      )}
    >
      {flame.lit.length === 0 ? null : (
        <div
          className="absolute -inset-3 rounded-full opacity-60"
          style={{
            background:
              flame.ink === "core"
                ? "radial-gradient(closest-side, var(--fogon-color-fire-tint), transparent)"
                : "radial-gradient(closest-side, color-mix(in srgb, currentColor 28%, transparent), transparent)",
          }}
        />
      )}
      <svg
        aria-hidden="true"
        viewBox="-60 -60 120 120"
        className="absolute inset-0 size-full overflow-visible"
      >
        {/* The steel rings: `line-steel` is a step darker than a control's edge in the light theme, so the stove
            keeps its metal on a light card instead of washing out. */}
        <circle r="56" className="fill-surface-sidebar stroke-surface-border" strokeWidth="1.5" />
        <circle r="45" className="fill-none stroke-line-steel" strokeWidth="3" />
        <circle r="29" className="fill-none stroke-line-steel/60" strokeWidth="2" />
        {Array.from({ length: 8 }, (_, i) => {
          const on = lit.has(i);
          return (
            // biome-ignore lint/suspicious/noArrayIndexKey: a petal is its position around the cap.
            <g key={i} transform={`rotate(${i * 45 + 180}) translate(0 37)`}>
              <path
                d={PETAL}
                data-petal={on ? "lit" : "off"}
                transform="rotate(180)"
                className={cn(
                  on
                    ? [
                        flame.ink === "core" ? "fill-fire-core" : "fill-current",
                        state === "cooking" && "fogon-petal-lit",
                      ]
                    : "fill-line-control",
                )}
                style={{ "--fogon-petal": i } as CSSProperties}
              />
            </g>
          );
        })}
        <circle r="13" className="fill-surface-raised stroke-line-steel" strokeWidth="2" />
      </svg>
      {/* The character stands on the cap, its feet on the burner's centre. */}
      <StationAvatar
        station={station}
        agent={agent}
        state={state}
        size="2xl"
        variant="bare"
        className="absolute top-3.5 left-1/2 -translate-x-1/2"
      />
    </div>
  );
}

/** Props of {@link BurnerCard}. */
export interface BurnerCardProps extends HTMLAttributes<HTMLLIElement> {
  /** The station's role slug: its character, its colour. */
  station: string;
  /** The agent's name (the CI gate is found by it). */
  agent?: string;
  /** The station's name, in its role's colour under the burner. */
  name: string;
  /** The character's state: it lights the burner and wakes the character. None: the station rests, awake. */
  state?: StatusKey;
  /** The state in the one vocabulary for the badge on top (`stationStatus`); the character's state by default. */
  status?: StatusKey;
  /** A finer word for the badge ("Listening"), in its state's colour. */
  statusLabel?: string;
  /** What is on the burner: an `IssueLink`, or words when nothing is. */
  issue: ReactNode;
  /** How long it has been on the burner ("on the burner 22m"). */
  time?: ReactNode;
  /** Opens what is on the burner; the whole card is the button. Without it the card is not interactive. */
  onSelect?: () => void;
  /** The burner whose issue is open. */
  selected?: boolean;
  /** The station's state: when it changes the card takes the ember fill once (as a changed row does). */
  highlightKey?: string;
  /**
   * The key of a ticket that just landed on this burner (see {@link useArrivals}, never on a first render): a scrap of
   * paper with the key drops onto the stove, settles and fades, and the petals catch one after another.
   */
  landing?: string;
  /** Props of the card's button (`data-*`, an `aria-label`). */
  buttonProps?: ButtonHTMLAttributes<HTMLButtonElement> & Record<`data-${string}`, string>;
}

/**
 * One burner of the line on the service board: a panel card with the station's state, its stove with the character
 * standing on it, its name in its colour, what it is cooking and for how long. A list item of a grid that adds
 * columns as the window widens (`repeat(auto-fit, minmax(184px, 1fr))`); a card wider than 16 rem inside draws
 * its stove and character 30 % bigger, wider than 24 rem (an ultrawide's row) 60 %.
 */
export function BurnerCard({
  station,
  agent,
  name,
  state,
  status = state,
  statusLabel,
  issue,
  time,
  onSelect,
  selected = false,
  highlightKey,
  landing,
  buttonProps,
  className,
  ...props
}: BurnerCardProps) {
  const { className: flash, ...changed } = useChangeFlash(highlightKey);
  return (
    <li
      data-burner-card
      data-selected={selected ? "true" : undefined}
      data-landing={landing}
      {...changed}
      className={cn(
        "@container relative flex min-w-0 flex-col items-center gap-3 rounded-panel border px-3 pt-4 pb-4 text-center transition-colors",
        selected
          ? "border-primary bg-surface-raised"
          : "border-surface-border bg-surface-card has-[button:hover]:border-line-control has-[button:hover]:bg-surface-raised",
        flash,
        className,
      )}
      {...props}
    >
      {status === undefined ? null : (
        <StatusBadge status={status} label={statusLabel ?? STATUSES[status].label} size="sm" />
      )}
      <Burner station={station} agent={agent} state={state} />
      {landing === undefined ? null : (
        // The ticket's key on a scrap of paper, landing on the stove; `fogon-land` centres it and fades it out.
        <span
          aria-hidden
          className="fogon-land pointer-events-none absolute top-20 left-1/2 rounded-paper bg-surface-paper px-2.5 py-1 font-mono text-label font-extrabold text-ink-on-paper shadow-paper"
        >
          {landing}
        </span>
      )}
      <div className="flex w-full min-w-0 flex-col items-center gap-1">
        <span
          className={cn("max-w-full truncate text-body font-semibold", roleInk(station, agent))}
        >
          {name}
        </span>
        {onSelect === undefined ? (
          <span className="line-clamp-2 max-w-full text-body-sm text-ink-muted">{issue}</span>
        ) : (
          <button
            type="button"
            aria-current={selected ? "true" : undefined}
            onClick={onSelect}
            {...buttonProps}
            // The button is the card: its area covers the whole panel, its text is the issue.
            className="line-clamp-2 max-w-full cursor-pointer rounded-control text-body-sm text-ink-muted after:absolute after:inset-0 after:rounded-panel after:content-['']"
          >
            {issue}
          </button>
        )}
        {time === undefined ? null : (
          <span className="font-mono text-label text-ink-faint tabular-nums">{time}</span>
        )}
      </div>
    </li>
  );
}

/** Props of {@link PassLamp}. */
export interface PassLampProps extends HTMLAttributes<HTMLDivElement> {
  /** Something is at the pass: the lamp is on and its light breathes. Off, the bulb is dark and nothing moves. */
  lit: boolean;
}

/**
 * The lamp over the pass: a shade hanging from its cord, which starts at the top of the lamp's box (place it so that
 * edge is the aside's ceiling), and the warm light it throws (`--fogon-glow-lamp`), centred on the bulb so the shade
 * hides its upper half and the light falls on what is under it. The light breathes while an order is up (the `lamp`
 * curve, 2.8 s; still under reduced motion). Decorative.
 */
export function PassLamp({ lit, className, ...props }: PassLampProps) {
  return (
    <div
      aria-hidden
      data-pass-lamp
      data-lit={lit ? "true" : "false"}
      className={cn("relative flex h-24 justify-center", className)}
      {...props}
    >
      {lit ? (
        <>
          {/* 128 px tall from 8 px above the box: its centre is the bulb (56 px down), under the shade. */}
          <div className="fogon-lamp-glow absolute -top-2 left-1/2 h-32 w-72 -translate-x-1/2 bg-(image:--fogon-glow-lamp)" />
          {/* The beam: a cone from the bulb's mouth, soft at its sides (a conic gradient, no hard edge), widening
              down past the box to the first order, where it fades into the pool the card wears (`OrderUp lit`). */}
          <div
            data-lamp-beam
            className="fogon-lamp-glow pointer-events-none absolute top-14 left-1/2 h-28 w-80 -translate-x-1/2 bg-(image:--fogon-glow-beam) [mask-image:linear-gradient(to_bottom,black_35%,transparent)]"
          />
        </>
      ) : null}
      <svg aria-hidden="true" viewBox="0 0 220 80" className="relative h-20 w-55">
        <line x1="110" y1="0" x2="110" y2="26" className="stroke-line-control" strokeWidth="3" />
        <path
          d="M80 52 L94 26 H126 L140 52 Z"
          className="fill-surface-raised stroke-line-control"
        />
        <rect x="72" y="51" width="76" height="6" rx="3" className="fill-line-control" />
        <rect
          x="82"
          y="57"
          width="56"
          height="4"
          rx="2"
          className={lit ? "fill-fire-core" : "fill-ink-quiet"}
        />
      </svg>
    </div>
  );
}

/** Props of {@link OrderUp}. */
export interface OrderUpProps extends Omit<HTMLAttributes<HTMLElement>, "title"> {
  /** The call ("Order up!"), the card's heading. */
  title: ReactNode;
  /** What is up: the issue (a button that opens it, or its key and title). */
  issue: ReactNode;
  /** One line about it: how many pull requests, how long it has waited. */
  children?: ReactNode;
  /** The one thing to do: taste it at the pass. */
  action?: ReactNode;
  /** The bell rings (the `ring` curve, 2.4 s) for the first order only; still under reduced motion. */
  ringing?: boolean;
  /**
   * Right under the lit lamp (the first order): the lamp's beam lands on its top edge as a warm pool of light, the
   * same in both themes and under reduced motion (it does not move).
   */
  lit?: boolean;
  /** It just came up (see {@link useArrivals}): it rises in under the lamp once, from further down than a row. */
  arriving?: boolean;
  /** Opens the issue's detail: the issue is then a button. */
  onSelect?: () => void;
  /** The order whose detail is open. */
  selected?: boolean;
  /** Props of the issue's button (`data-*`, an `aria-label`). */
  buttonProps?: ButtonHTMLAttributes<HTMLButtonElement> & Record<`data-${string}`, string>;
}

/**
 * An order up at the pass, under the lamps: the hot card (raised, the warm `line-hot` edge), a bell, the call, the
 * issue, a line about it and its action. One per issue waiting for the human.
 */
export function OrderUp({
  title,
  issue,
  children,
  action,
  ringing = false,
  lit = false,
  arriving = false,
  onSelect,
  selected = false,
  buttonProps,
  className,
  ...props
}: OrderUpProps) {
  return (
    <article
      data-order-up
      data-lit={lit ? "true" : undefined}
      className={cn(
        "flex min-w-0 flex-col gap-3 rounded-panel border bg-surface-raised p-4",
        selected ? "border-primary" : "border-line-hot",
        // The lamp's light on the card's top edge: a layer over its fill, under its content, still (it is light
        // that has landed; the beam above it is what breathes).
        lit && "bg-(image:--fogon-glow-pool) bg-size-[100%_9rem] bg-top bg-no-repeat",
        arriving && "fogon-rise-up",
        className,
      )}
      {...props}
    >
      <div className="flex min-w-0 items-start gap-3">
        <ConciergeBell
          aria-hidden
          size={32}
          strokeWidth={1.75}
          data-ringing={ringing ? "true" : "false"}
          className={cn("shrink-0 text-fire-highlight", ringing && "fogon-bell-ring")}
        />
        <div className="flex min-w-0 flex-1 flex-col">
          <h3 className="text-body-lg font-bold text-ink-foreground">{title}</h3>
          {onSelect === undefined ? (
            <div className="min-w-0 text-body-sm text-ink-muted">{issue}</div>
          ) : (
            <button
              type="button"
              aria-current={selected ? "true" : undefined}
              onClick={onSelect}
              {...buttonProps}
              className="-mx-1 min-w-0 cursor-pointer rounded-control px-1 text-left text-body-sm text-ink-muted transition-colors hover:bg-ui-hover hover:text-ink-foreground"
            >
              {issue}
            </button>
          )}
        </div>
      </div>
      {children === undefined ? null : <p className="text-body-sm text-ink-muted">{children}</p>}
      {action}
    </article>
  );
}

/** One line of a {@link TerminalTail}. */
export interface TerminalLine {
  /** Stable across renders (the run message's sequence number). */
  id: string | number;
  /** The action in words (a summary with its paths); one line, cut at the end unless the tail is `numbered`. */
  text: ReactNode;
  /** The action failed: its marker turns to the failure colour. */
  failed?: boolean;
  /** At the line's end, quiet: when it happened (a station's whole log on its page has room for it). */
  meta?: ReactNode;
}

/** Props of {@link TerminalTail}. */
export interface TerminalTailProps extends HTMLAttributes<HTMLOListElement> {
  /** The list's accessible name ("Last actions of developer"). */
  label: string;
  lines: readonly TerminalLine[];
  /** Number the lines (the Watching log) instead of the `›` prompt (a card's last three); long lines wrap. */
  numbered?: boolean;
  /** The station is cooking: a cursor blinks after the last line (still under reduced motion). */
  live?: boolean;
  ref?: Ref<HTMLOListElement>;
}

/**
 * The tail of a station's log in the well, as a terminal shows it: the last actions in mono, each after a `›` (or a
 * line number), oldest first, and a cursor while it cooks. Lines that arrive after it first showed rise in once.
 */
export function TerminalTail({
  label,
  lines,
  numbered = false,
  live = false,
  className,
  ref,
  ...props
}: TerminalTailProps) {
  const digits = Math.max(2, String(lines.length).length);
  const arrived = useArrivals(lines.map((line) => line.id));
  return (
    <ol
      ref={ref}
      aria-label={label}
      data-terminal-tail
      className={cn(
        "flex min-w-0 flex-col rounded-control border border-surface-border bg-surface-well px-3 py-2 font-mono text-body-sm leading-6 text-ink-muted",
        className,
      )}
      {...props}
    >
      {lines.map((line, index) => (
        <li
          key={line.id}
          className={cn("flex min-w-0 gap-2", arrived.has(line.id) && "fogon-rise")}
        >
          <span
            aria-hidden
            className={cn(
              "shrink-0 select-none tabular-nums",
              line.failed ? "text-status-failed" : "text-ink-quiet",
            )}
          >
            {numbered ? String(index + 1).padStart(digits, "0") : "›"}
          </span>
          <span className={cn("min-w-0 flex-1", numbered ? "break-words" : "truncate")}>
            {line.text}
            {live && index === lines.length - 1 ? (
              <span
                aria-hidden
                data-cursor
                className="fogon-cursor ml-1 inline-block h-4 w-2 translate-y-0.5 bg-fire-flame"
              />
            ) : null}
          </span>
          {line.meta === undefined ? null : (
            <span className="shrink-0 text-label leading-6 text-ink-faint tabular-nums">
              {line.meta}
            </span>
          )}
        </li>
      ))}
    </ol>
  );
}
