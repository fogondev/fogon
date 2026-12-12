import { FogonMark, Wordmark } from "@fogon/brand";
import { IconButton, Tooltip } from "@fogon/ui";
import {
  Activity,
  Bot,
  FolderPlus,
  KeyRound,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  Soup,
  Trash2,
} from "lucide-react";
import {
  type KeyboardEvent,
  type PointerEvent,
  type ReactElement,
  type ReactNode,
  type RefObject,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { NavLink, useLocation, useMatch } from "react-router";
import { useConversations } from "../screens/chat/conversations.ts";
import { pendingCount, useSecrets } from "../screens/secrets/data.ts";
import { useKitchenClosed } from "./connection.tsx";
import { KitchenEmber, useKitchenState } from "./KitchenEmber.tsx";
import { OpenFolderButton } from "./OpenFolder.tsx";
import { useOpenProblems } from "./problems.tsx";
import { type ProjectEntry, useProjects } from "./projects.tsx";
import { RemoveProjectDialog } from "./RemoveProject.tsx";
import { ScrollFade } from "./ScrollFade.tsx";
import {
  SIDEBAR_STEP,
  SIDEBAR_WIDTH,
  type SidebarLayout,
  sidebarShortcutLabel,
} from "./sidebar-layout.ts";
import { useWorkspaceScope } from "./workspace-scope.ts";
import { WorkspaceSelect } from "./workspaces.tsx";
import { ZoomMenu } from "./ZoomMenu.tsx";

const ICON = { size: 16, strokeWidth: 1.75, "aria-hidden": true } as const;

const SECTIONS: { to: string; label: string; icon: ReactNode }[] = [
  { to: "/service", label: "Service", icon: <Soup {...ICON} /> },
  { to: "/activity", label: "Activity", icon: <Activity {...ICON} /> },
  { to: "/agents", label: "Agents", icon: <Bot {...ICON} /> },
  { to: "/secrets", label: "Secrets", icon: <KeyRound {...ICON} /> },
];

// The icons sit 28 px from the window's edge in every mode (10 px of panel, 8 px of row, half of the 20 px box), the
// middle of the 56 px rail: collapsing moves nothing, it only takes the labels away.

/**
 * One row of the sidebar, as in Andrew's: 40 px, radius 10, 14 px, quiet until hovered, raised and 600 when it is the
 * current page; its icon is faint and turns to the foreground with it. The current page is read from `aria-current`
 * (NavLink sets it), not from a className function: a tooltip trigger merges classes as strings.
 */
const ROW =
  "group/row-link flex h-(--fogon-row-height) items-center gap-3 whitespace-nowrap rounded-item px-2 text-body text-ink-muted transition-colors hover:bg-surface-raised hover:text-ink-foreground focus-visible:outline-offset-[-2px] aria-[current=page]:bg-surface-raised aria-[current=page]:font-semibold aria-[current=page]:text-ink-foreground";

/** The icon box of a row: faint, the foreground on the current page and under the pointer. */
const ROW_ICON =
  "grid size-5 shrink-0 place-items-center text-ink-faint transition-colors group-hover/row-link:text-ink-foreground group-aria-[current=page]/row-link:text-ink-foreground";

/** A kitchen row that goes nowhere while the kitchen is closed: quiet ink, no hover fill, the reason in a tooltip. */
const ROW_OFF =
  "flex h-(--fogon-row-height) cursor-default items-center gap-3 whitespace-nowrap rounded-item px-2 text-body text-ink-quiet focus-visible:outline-offset-[-2px]";

/** On the rail an item's name is its tooltip; expanded, the name is on screen and needs none. */
function RailTip({
  rail,
  label,
  children,
}: {
  rail: boolean;
  label: ReactNode;
  children: ReactElement;
}) {
  return rail ? (
    <Tooltip content={label} side="right">
      {children}
    </Tooltip>
  ) : (
    children
  );
}

/**
 * The heading of a group as the reference's kicker (mono caps, tracked, faint), with an optional action on its
 * right; on the rail, a short rule between groups.
 */
function GroupLabel({
  children,
  action,
  rail,
}: {
  children: string;
  action?: ReactNode;
  rail: boolean;
}) {
  if (rail) {
    return (
      <div aria-hidden className="flex h-8 items-center px-2">
        <span className="h-px w-5 bg-line-divider" />
      </div>
    );
  }
  return (
    <div className="flex h-8 items-center justify-between whitespace-nowrap pr-0.5 pl-2">
      <span
        aria-hidden
        className="font-mono text-label font-medium uppercase tracking-kicker text-ink-faint"
      >
        {children}
      </span>
      {action}
    </div>
  );
}

/**
 * A project's mark: its initial on a small tile; the lit project (the open chat) burns in the fire color. On the
 * rail a project not synced yet carries the warning dot on its corner.
 */
function Monogram({ name, active, flag }: { name: string; active: boolean; flag: boolean }) {
  return (
    <span
      aria-hidden
      className={`relative grid size-5 shrink-0 place-items-center rounded-chip text-caption font-semibold uppercase transition-colors ${
        active
          ? "bg-primary text-primary-foreground"
          : "bg-surface-raised text-ink-muted ring-1 ring-surface-border ring-inset"
      }`}
    >
      {name.charAt(0)}
      {flag ? (
        <span className="absolute -top-0.5 -right-0.5 size-1.5 rounded-full bg-status-warning ring-2 ring-surface-sidebar" />
      ) : null}
    </span>
  );
}

const NOT_SYNCED = "Not synced yet: it has no chat";

/** The open project's conversations under its row, newest first; the open one is the current page. */
function ChatLinks({ project }: { project: string }) {
  const scope = useWorkspaceScope();
  const list = useConversations(scope.current, project, true);
  const chats = list.data ?? [];
  if (chats.length < 2) {
    return null;
  }
  return (
    <ul
      aria-label={`Conversations of ${project}`}
      className="mt-0.5 mb-1 flex flex-col gap-0.5 pl-9"
    >
      {chats.map((chat) => (
        <li key={chat.id}>
          <NavLink
            to={`/chat/${project}/${chat.id}`}
            className="block truncate rounded-control px-2 py-1 text-body-sm text-ink-muted aria-[current=page]:text-ink"
          >
            {chat.title}
          </NavLink>
        </li>
      ))}
    </ul>
  );
}

function ProjectRow({
  project,
  rail,
  onRemove,
}: {
  project: ProjectEntry;
  rail: boolean;
  onRemove: () => void;
}) {
  const removable = project.source === "folder" && !rail;
  const synced = project.chat;
  const open = useMatch({ path: `/chat/${project.name}`, end: false }) !== null;
  return (
    <li className="group/row relative">
      <RailTip
        rail={rail}
        label={
          synced ? (
            project.name
          ) : (
            <>
              {project.name} <span className="text-ink-muted">· not synced yet</span>
            </>
          )
        }
      >
        <NavLink to={`/chat/${project.name}`} className={removable ? `${ROW} pr-9` : ROW}>
          {({ isActive }) => (
            <>
              <Monogram name={project.name} active={isActive} flag={rail && !synced} />
              <span className={rail ? "sr-only" : "min-w-0 flex-1 truncate"}>{project.name}</span>
              {synced ? null : rail ? (
                <span className="sr-only"> not synced</span>
              ) : (
                <span className="grid size-4 shrink-0 place-items-center" title={NOT_SYNCED}>
                  <span className="size-1.5 rounded-full bg-status-warning" />
                  <span className="sr-only">not synced</span>
                </span>
              )}
            </>
          )}
        </NavLink>
      </RailTip>
      {rail || !open || !synced ? null : <ChatLinks project={project.name} />}
      {removable ? (
        <IconButton
          label={`Remove project ${project.name}`}
          size="xs"
          onClick={onRemove}
          className="absolute top-2 right-2 opacity-100 transition-opacity focus-visible:opacity-100 [@media(hover:hover)_and_(pointer:fine)]:opacity-0 [@media(hover:hover)_and_(pointer:fine)]:group-hover/row:opacity-100"
        >
          <Trash2 size={14} strokeWidth={1.75} aria-hidden />
        </IconButton>
      ) : null}
    </li>
  );
}

/** The toggle's tooltip: what it does and its shortcut. */
function ToggleTip({ children }: { children: string }) {
  return (
    <span className="flex items-center gap-2">
      {children}
      <kbd className="font-sans text-ink-faint">{sidebarShortcutLabel()}</kbd>
    </span>
  );
}

/**
 * Fogón's version and the commit it was built from, as `fogon --version` prints them ("2026.12.0 (7a53b88)", D137):
 * the last line of the footer, under the zoom. Not on the rail.
 */
function AppVersion() {
  const shown = `${__FOGON_VERSION__} (${__FOGON_COMMIT__})`;
  return (
    <p className="truncate px-2 font-mono text-label text-ink-faint tabular-nums">
      <span className="sr-only">Fogón version </span>
      <span>{shown}</span>
    </p>
  );
}

/**
 * The top of the sidebar. Expanded: the brand and, on the right, the collapse toggle. On the rail the brand mark is
 * the toggle: it turns into the "expand" icon under the pointer or the keyboard focus.
 */
function SidebarHeader({ layout, panelId }: { layout: SidebarLayout; panelId: string }) {
  const rail = layout.mode === "rail";
  const label = rail ? "Expand sidebar" : "Collapse sidebar";
  return (
    <div className="flex h-(--fogon-header-height) shrink-0 items-center gap-2 px-2.5">
      {rail ? null : (
        // Andrew's brand row: the 26 px mark and the mono wordmark with its spark over the o.
        <span className="flex min-w-0 flex-1 items-center gap-2 pl-1.5 text-ink-foreground">
          <span aria-hidden className="grid shrink-0 place-items-center">
            <FogonMark size={26} />
          </span>
          <span aria-hidden className="grid shrink-0 place-items-center">
            <Wordmark size={64} />
          </span>
          <span className="sr-only">Fogón</span>
        </span>
      )}
      <Tooltip content={<ToggleTip>{label}</ToggleTip>} side={rail ? "right" : "bottom"}>
        <IconButton
          ref={layout.toggleRef}
          label={label}
          title={undefined}
          size={rail ? "default" : "sm"}
          aria-expanded={!rail}
          aria-controls={panelId}
          onClick={layout.toggle}
          className={rail ? "group/toggle mx-auto" : "text-ink-faint"}
        >
          {rail ? (
            <span className="grid place-items-center">
              <span
                aria-hidden
                className="col-start-1 row-start-1 grid place-items-center transition-opacity group-hover/toggle:opacity-0 group-focus-visible/toggle:opacity-0"
              >
                <FogonMark size={20} />
              </span>
              <PanelLeftOpen
                {...ICON}
                className="col-start-1 row-start-1 opacity-0 transition-opacity group-hover/toggle:opacity-100 group-focus-visible/toggle:opacity-100"
              />
            </span>
          ) : (
            <PanelLeftClose {...ICON} />
          )}
        </IconButton>
      </Tooltip>
    </div>
  );
}

/**
 * The sidebar's right edge: drag it, or focus it and use the arrow keys (Home and End for the limits), to set the
 * width between 200 and 320 px. A double click puts it back to 240.
 */
function ResizeHandle({
  layout,
  dragging,
  onDragging,
}: {
  layout: SidebarLayout;
  dragging: boolean;
  onDragging: (dragging: boolean) => void;
}) {
  const drag = useRef<{ pointer: number; x: number; width: number } | null>(null);

  const onKeyDown = (event: KeyboardEvent<HTMLHRElement>) => {
    const next: Record<string, number> = {
      ArrowLeft: layout.width - SIDEBAR_STEP,
      ArrowRight: layout.width + SIDEBAR_STEP,
      Home: SIDEBAR_WIDTH.min,
      End: SIDEBAR_WIDTH.max,
    };
    const width = next[event.key];
    if (width !== undefined) {
      event.preventDefault();
      layout.resize(width, true);
    }
  };

  const onPointerDown = (event: PointerEvent<HTMLHRElement>) => {
    if (event.button !== 0) {
      return;
    }
    event.preventDefault();
    event.currentTarget.setPointerCapture?.(event.pointerId);
    drag.current = { pointer: event.pointerId, x: event.clientX, width: layout.width };
    onDragging(true);
  };

  const onPointerMove = (event: PointerEvent<HTMLHRElement>) => {
    const start = drag.current;
    if (start !== null && start.pointer === event.pointerId) {
      layout.resize(start.width + event.clientX - start.x, false);
    }
  };

  const onPointerEnd = (event: PointerEvent<HTMLHRElement>) => {
    const start = drag.current;
    if (start === null || start.pointer !== event.pointerId) {
      return;
    }
    drag.current = null;
    layout.resize(start.width + event.clientX - start.x, true);
    onDragging(false);
  };

  return (
    <hr
      aria-label="Resize sidebar"
      aria-orientation="vertical"
      aria-valuenow={layout.width}
      aria-valuemin={SIDEBAR_WIDTH.min}
      aria-valuemax={SIDEBAR_WIDTH.max}
      tabIndex={0}
      onKeyDown={onKeyDown}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerEnd}
      onPointerCancel={onPointerEnd}
      onDoubleClick={() => layout.resize(SIDEBAR_WIDTH.default, true)}
      data-dragging={dragging}
      // An 8 px grip over the border; its 2 px line shows under the pointer, in the fire color when focused or held.
      className="absolute inset-y-0 -right-1 m-0 h-auto w-2 cursor-col-resize touch-none border-0 after:absolute after:inset-y-0 after:left-1/2 after:w-0.5 after:-translate-x-1/2 after:transition-colors hover:after:bg-ink-quiet focus-visible:outline-none focus-visible:after:bg-primary data-[dragging=true]:after:bg-primary"
    />
  );
}

/**
 * The mark of an order up at the pass on Service's row (`waiting_at_pass` of the kitchen's state): a Flame dot at the
 * row's end, on the icon's corner on the rail. fogond serves no count, so it is a dot, not a number.
 */
function PassSignal({ rail }: { rail: boolean }) {
  return (
    <>
      <span
        aria-hidden
        className={
          rail
            ? "absolute top-2 right-2 size-2 rounded-full bg-primary ring-2 ring-surface-sidebar"
            : "ml-auto size-2 shrink-0 rounded-full bg-primary"
        }
      />
      <span className="sr-only">, order up at the pass</span>
    </>
  );
}

/**
 * Open problems the agents reported, on Service's row: a count in the warning color at the row's end, a dot on the
 * icon's corner on the rail.
 */
function ProblemsSignal({ rail, count }: { rail: boolean; count: number }) {
  return (
    <>
      <span
        aria-hidden
        className={
          rail
            ? "absolute bottom-2 right-2 size-2 rounded-full bg-status-warning ring-2 ring-surface-sidebar"
            : "ml-auto shrink-0 font-semibold text-status-warning tabular-nums"
        }
      >
        {rail ? null : count}
      </span>
      <span className="sr-only">{`, ${count} open ${count === 1 ? "problem" : "problems"} reported by the agents`}</span>
    </>
  );
}

/**
 * Secrets waiting for a runtime, on Secrets' row: a count in the warning color at the row's end, a dot on the icon's
 * corner on the rail.
 */
function PendingSecretsSignal({ rail, count }: { rail: boolean; count: number }) {
  return (
    <>
      <span
        aria-hidden
        className={
          rail
            ? "absolute bottom-2 right-2 size-2 rounded-full bg-status-warning ring-2 ring-surface-sidebar"
            : "ml-auto shrink-0 font-semibold text-status-warning tabular-nums"
        }
      >
        {rail ? null : count}
      </span>
      <span className="sr-only">{`, ${count} ${count === 1 ? "secret" : "secrets"} pending for a runtime`}</span>
    </>
  );
}

/** The kitchen's destinations; while the kitchen is closed they are off, with the reason in a tooltip. */
function KitchenNav({ rail, closed }: { rail: boolean; closed: string | null }) {
  const kitchen = useKitchenState();
  const orderUp = closed === null && kitchen.data?.waiting_at_pass === true;
  const problems = useOpenProblems();
  const open = closed === null ? (problems.data?.open ?? 0) : 0;
  const secrets = useSecrets().query.data?.secrets;
  const pendingSecrets = closed === null && secrets !== undefined ? pendingCount(secrets) : 0;
  return (
    <nav aria-label="Kitchen" className="flex shrink-0 flex-col px-2.5 pt-2">
      <ul className="flex flex-col gap-0.5">
        {SECTIONS.map((section) => {
          const content = (
            <>
              <span className={ROW_ICON}>{section.icon}</span>
              <span className={rail ? "sr-only" : "min-w-0 truncate"}>{section.label}</span>
              {open > 0 && section.to === "/service" ? (
                <ProblemsSignal rail={rail} count={open} />
              ) : null}
              {pendingSecrets > 0 && section.to === "/secrets" ? (
                <PendingSecretsSignal rail={rail} count={pendingSecrets} />
              ) : null}
              {orderUp && section.to === "/service" ? <PassSignal rail={rail} /> : null}
            </>
          );
          return (
            <li key={section.to}>
              {closed === null ? (
                <RailTip rail={rail} label={section.label}>
                  <NavLink to={section.to} className={`relative ${ROW}`}>
                    {content}
                  </NavLink>
                </RailTip>
              ) : (
                <Tooltip
                  content={rail ? `${section.label}: ${closed}` : closed}
                  side={rail ? "right" : "bottom"}
                >
                  {/* biome-ignore lint/a11y/useSemanticElements: a link that goes nowhere yet: no href (a raw <a> is not allowed in the app), announced as unavailable, focusable for its tooltip. */}
                  <span role="link" aria-disabled="true" tabIndex={0} className={ROW_OFF}>
                    {content}
                  </span>
                </Tooltip>
              )}
            </li>
          );
        })}
      </ul>
    </nav>
  );
}

/** Closes the overlay on Esc, on a press outside the sidebar and when the route changes. */
function useOverlayDismiss(layout: SidebarLayout, panel: RefObject<HTMLElement | null>) {
  const { mode, closeOverlay } = layout;
  const { pathname } = useLocation();

  // biome-ignore lint/correctness/useExhaustiveDependencies: runs when the route changes
  useEffect(() => {
    closeOverlay();
  }, [pathname, closeOverlay]);

  useEffect(() => {
    if (mode !== "overlay") {
      return;
    }
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented) {
        closeOverlay(true);
      }
    };
    const onPress = (event: globalThis.PointerEvent) => {
      const target = event.target;
      // A tooltip or dialog opened from the sidebar lives in a portal: a press there is not "outside".
      if (
        target instanceof Node &&
        (panel.current?.contains(target) ||
          (target instanceof Element &&
            target.closest("[data-radix-popper-content-wrapper], [role='dialog']") !== null))
      ) {
        return;
      }
      closeOverlay();
    };
    document.addEventListener("keydown", onKey);
    document.addEventListener("pointerdown", onPress);
    return () => {
      document.removeEventListener("keydown", onKey);
      document.removeEventListener("pointerdown", onPress);
    };
  }, [mode, closeOverlay, panel]);
}

/**
 * The left navigation: the projects (one chat each), the kitchen's sections and its Ember in the footer. Expanded
 * it is resizable; as a rail it shows icons with their names in tooltips; opened from the rail it floats over the
 * content. The header and footer stay put and the middle scrolls, fading at the edge that has more.
 */
export function Sidebar({ layout }: { layout: SidebarLayout }) {
  const projects = useProjects();
  const closed = useKitchenClosed();
  const { pathname } = useLocation();
  const [removing, setRemoving] = useState<string | null>(null);
  const [dragging, setDragging] = useState(false);
  const panel = useRef<HTMLDivElement>(null);
  const panelId = useId();
  useOverlayDismiss(layout, panel);

  const { mode, width } = layout;
  const rail = mode === "rail";
  const list = projects.data?.projects ?? [];
  // `/chat` with no project is the page that asks for a folder: the sidebar does not ask twice.
  const askForFolder = list.length === 0 && projects.isSuccess && !rail && pathname !== "/chat";
  const expandedWidth = `${width}px`;
  const railWidth = "var(--fogon-sidebar-rail)";
  // Width moves at the UI pace, eased out; never while the edge is being dragged (it follows the pointer).
  const motion = dragging ? "" : "transition-[width] duration-(--fogon-duration-slow) ease-out";

  return (
    <aside
      aria-label="Sidebar"
      data-sidebar={mode}
      style={{ width: mode === "expanded" ? expandedWidth : railWidth }}
      className={`relative z-(--fogon-z-rail-overlay) shrink-0 ${motion} ${
        dragging ? "cursor-col-resize select-none" : ""
      }`}
    >
      {mode === "overlay" ? (
        // The page under the floating sidebar dims, as under a dialog; a click on it closes the sidebar.
        <div
          data-sidebar-scrim
          aria-hidden="true"
          onClick={() => layout.closeOverlay()}
          className="fogon-fade fixed inset-0 bg-surface-background/60"
        />
      ) : null}
      <div
        ref={panel}
        id={panelId}
        data-sidebar-panel
        style={{ width: rail ? railWidth : expandedWidth }}
        className={`absolute inset-y-0 left-0 flex flex-col overflow-hidden border-r border-line-divider bg-surface-sidebar ${motion} ${
          mode === "overlay" ? "shadow-overlay" : ""
        }`}
      >
        <SidebarHeader layout={layout} panelId={panelId} />
        {/* Only with more than one workspace; on the rail there is no room for its name. */}
        {rail ? null : <WorkspaceSelect />}
        {/* The kitchen first and fixed: primary navigation never depends on how many projects there are. */}
        <KitchenNav rail={rail} closed={closed} />
        <nav
          aria-label="Projects"
          className={`flex min-h-0 flex-1 flex-col ${rail ? "pt-2" : "pt-6"}`}
        >
          <div className="shrink-0 px-2.5">
            <GroupLabel
              rail={rail}
              action={
                closed === null ? (
                  <OpenFolderButton
                    variant="ghost"
                    size="xs"
                    icon={{
                      node: <Plus size={14} strokeWidth={1.75} aria-hidden />,
                      label: "Open folder…",
                    }}
                  />
                ) : undefined
              }
            >
              Projects
            </GroupLabel>
          </div>
          <ScrollFade className="flex min-h-0 flex-1 flex-col px-2.5 pb-3">
            {askForFolder ? (
              <OpenFolderButton variant="ghost" className="justify-start gap-3 px-2">
                <FolderPlus {...ICON} />
                Open a folder
              </OpenFolderButton>
            ) : (
              <ul className="flex flex-col gap-0.5">
                {list.map((project) => (
                  <ProjectRow
                    key={project.name}
                    project={project}
                    rail={rail}
                    onRemove={() => setRemoving(project.name)}
                  />
                ))}
                {rail && closed === null ? (
                  <li className="flex justify-center">
                    <OpenFolderButton
                      variant="ghost"
                      icon={{
                        node: <Plus {...ICON} />,
                        label: "Open folder…",
                        side: "right",
                      }}
                    />
                  </li>
                ) : null}
              </ul>
            )}
          </ScrollFade>
        </nav>
        {/* The kitchen's Ember card, then the zoom under it: both keep their icon on the rail's middle line. */}
        <div
          className={`flex shrink-0 flex-col gap-1 px-2.5 pt-2 pb-2.5 ${
            rail ? "items-center border-t border-line-divider" : ""
          }`}
        >
          <KitchenEmber compact={rail} />
          <ZoomMenu rail={rail} />
          {rail ? null : <AppVersion />}
        </div>
      </div>
      {mode === "expanded" ? (
        <ResizeHandle layout={layout} dragging={dragging} onDragging={setDragging} />
      ) : null}
      {removing === null ? null : (
        <RemoveProjectDialog name={removing} onClose={() => setRemoving(null)} />
      )}
    </aside>
  );
}
