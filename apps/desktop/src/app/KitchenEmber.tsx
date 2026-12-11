import { Ember, type EmberState, kitchenEmberState } from "@fogon/brand";
import { buildPath, type components, keys } from "@fogon/fogond-client";
import { Tooltip } from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { NavLink } from "react-router";
import { useConnectionState, useFogond, useKitchenClosed } from "./connection.tsx";

type KitchenState = components["schemas"]["KitchenState"];

/** The card's two lines: the kitchen's state, then what it means right now. */
interface EmberLines {
  title: string;
  detail: string;
}

/** What the card says for each state of the kitchen's Ember, from `GET /v1/kitchen/state` only. */
function lines(state: EmberState, kitchen: KitchenState): EmberLines {
  switch (state) {
    case "blocked":
      return { title: "Blocked", detail: "A task is blocked" };
    case "waiting":
      return { title: "Order up", detail: "Waiting on you at the pass" };
    case "working": {
      const count = kitchen.agents_active;
      return { title: "Cooking", detail: `${count} ${count === 1 ? "agent" : "agents"} at work` };
    }
    default:
      return { title: "Quiet", detail: "Nothing on the burners" };
  }
}

/** The kitchen's state as fogond serves it, refreshed by `kitchen.changed`; shared with the sidebar's nav. */
export function useKitchenState() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  return useQuery({
    queryKey: keys.kitchenState(),
    queryFn: () => client.get<KitchenState>(buildPath(["kitchen", "state"])),
    enabled: ready,
  });
}

/**
 * The sidebar footer: the kitchen's Ember card, as in Andrew's sidebar. A 56 px Ember and two lines ("Cooking", "3
 * agents at work"), live from `GET /v1/kitchen/state`. It links to the line, where the stations are; while the
 * kitchen is closed, to the screen that says how to open it. On the rail (`compact`) the Ember stands alone at 32 px
 * and its lines are the tooltip; they stay in the link for assistive technology.
 */
export function KitchenEmber({ compact = false }: { compact?: boolean }) {
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const closed = useKitchenClosed();
  const kitchen = useKitchenState();
  const open = ready && kitchen.data !== undefined;
  const state: EmberState = open
    ? kitchenEmberState(kitchen.data, null, Date.now(), false)
    : "idle";
  const text: EmberLines =
    open && kitchen.data !== undefined
      ? lines(state, kitchen.data)
      : { title: "Kitchen closed", detail: closed ?? "Looking for fogond" };
  const ember = (
    <Ember state={state} face={open ? undefined : "sleepy"} size={compact ? 32 : 56} label="" />
  );
  const words = (
    <span role="status" className={compact ? "sr-only" : "min-w-0 flex-1"}>
      <span className="block truncate text-body font-semibold text-ink-foreground">
        {text.title}
      </span>{" "}
      {/* Two lines at most: the detail wraps in a narrow sidebar rather than losing its end. */}
      <span className="line-clamp-2 block text-label text-ink-faint">{text.detail}</span>
    </span>
  );
  const link = (
    <NavLink
      data-ember-card
      // Open, it leads to the stations; closed, to the screen that says how to open the kitchen.
      to={closed === null ? "/line" : "/welcome"}
      // One treatment on every page: "The line" in the nav already says where you are.
      className={
        compact
          ? "grid size-10 place-items-center rounded-item transition-colors hover:bg-surface-raised focus-visible:outline-offset-[-2px]"
          : "flex items-center gap-3 rounded-card border border-surface-border bg-surface-card py-3 pr-3.5 pl-2.5 transition-colors hover:border-line-control hover:bg-surface-raised"
      }
    >
      <span aria-hidden className="grid shrink-0 place-items-center">
        {ember}
      </span>
      {words}
    </NavLink>
  );
  return compact ? (
    <Tooltip content={`${text.title} · ${text.detail}`} side="right">
      {link}
    </Tooltip>
  ) : (
    link
  );
}
