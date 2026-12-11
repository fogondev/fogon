import { Ember, type EmberState, kitchenEmberState } from "@fogon/brand";
import { buildPath, type components, keys } from "@fogon/fogond-client";
import { Tooltip } from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { NavLink } from "react-router";
import { useConnectionState, useFogond, useKitchenClosed } from "./connection.tsx";

type KitchenState = components["schemas"]["KitchenState"];

/** What the footer says for each state of the kitchen's Ember. */
function caption(state: EmberState, kitchen: KitchenState | undefined): string {
  switch (state) {
    case "blocked":
      return "A task is blocked";
    case "waiting":
      return "Waiting on you at the pass";
    case "working":
      return `${kitchen?.agents_active ?? 0} cooking`;
    default:
      return "Kitchen is quiet";
  }
}

/**
 * The sidebar footer: the kitchen's Ember and one line about it, live from `GET /v1/kitchen/state`
 * (`kitchen.changed` refreshes it). It links to the line, where the stations are. On the rail (`compact`) the Ember
 * stands alone and its line is the tooltip; the line stays in the link for assistive technology.
 */
export function KitchenEmber({ compact = false }: { compact?: boolean }) {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const closed = useKitchenClosed();
  const kitchen = useQuery({
    queryKey: keys.kitchenState(),
    queryFn: () => client.get<KitchenState>(buildPath(["kitchen", "state"])),
    enabled: ready,
  });
  const open = ready && kitchen.data !== undefined;
  const state: EmberState = open
    ? kitchenEmberState(kitchen.data, null, Date.now(), false)
    : "idle";
  const text = open ? caption(state, kitchen.data) : "Kitchen closed";
  const link = (
    <NavLink
      // Open, it leads to the stations; closed, to the screen that says how to open the kitchen.
      to={closed === null ? "/line" : "/welcome"}
      // One treatment on every page: "The line" in the nav already says where you are.
      className="flex h-10 items-center gap-2.5 rounded-control px-1.5 transition-colors hover:bg-surface-raised focus-visible:outline-offset-[-2px]"
    >
      <span aria-hidden className="grid size-7 shrink-0 place-items-center">
        <Ember state={state} face={open ? undefined : "sleepy"} size={24} label="" />
      </span>
      <span
        className={compact ? "sr-only" : "min-w-0 truncate text-body-sm text-ink-muted"}
        role="status"
      >
        {text}
      </span>
    </NavLink>
  );
  return compact ? (
    <Tooltip content={text} side="right">
      {link}
    </Tooltip>
  ) : (
    link
  );
}
