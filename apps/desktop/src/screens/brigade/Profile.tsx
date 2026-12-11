import { buildPath, keys } from "@fogon/fogond-client";
import {
  Breadcrumb,
  EmptyState,
  InlineCode,
  Page,
  ProfileHeader,
  Section,
  Skeleton,
  StationAvatar,
  StatusBadge,
  stationCharacterState,
  stationName,
  stationStateLabel,
  stationStatus,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  Tag,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useCallback, useRef, useState } from "react";
import { useSearchParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { codeOf, FogondErrorNotice } from "../../app/errors.tsx";
import { routerLink } from "../../app/links.tsx";
import { SafeText } from "../chat/SafeText.tsx";
import { BRIGADE_ERRORS } from "./errors.tsx";
import {
  MemoryPanel,
  PermissionsPanel,
  PersonalityPanel,
  RecipePanel,
  SkillsPanel,
} from "./panels.tsx";
import {
  type Detail,
  displayName,
  roleLine,
  type Station,
  type StationState,
  TAB_LABELS,
  TABS,
  type Tab,
  tabOf,
} from "./shared.tsx";

/**
 * From this pane width the recipe stays open in a column of its own beside the other tabs (a 32" ultrawide): what
 * the station is told, next to what it may do.
 */
const SIDE_RECIPE_FROM = 1500;

/** The width of the element the returned ref is set on, kept current; 0 where nothing measures (tests). */
function useWidth(): [(node: HTMLElement | null) => void, number] {
  const [width, setWidth] = useState(0);
  const observer = useRef<ResizeObserver | null>(null);
  const ref = useCallback((node: HTMLElement | null) => {
    observer.current?.disconnect();
    observer.current = null;
    if (node === null || typeof ResizeObserver === "undefined") {
      return;
    }
    observer.current = new ResizeObserver((entries) => {
      setWidth(entries[0]?.contentRect.width ?? 0);
    });
    observer.current.observe(node);
  }, []);
  return [ref, width];
}

/** Provider and runtime, read-only, and where to change them. */
function Setup({ station }: { station: Station }) {
  return (
    <section aria-label="Setup" className="flex flex-col gap-2">
      <dl className="flex flex-wrap gap-x-5 gap-y-3">
        {[
          ["Provider", station.provider],
          ["Runtime", station.runtime],
        ].map(([label, value]) => (
          <div key={label} className="flex min-w-0 flex-col gap-1.5">
            <dt className="text-label text-ink-faint">{label}</dt>
            <dd className="min-w-0">
              <Tag className="max-w-full">
                <span className="truncate">{value}</span>
              </Tag>
            </dd>
          </div>
        ))}
      </dl>
      <p className="text-label text-ink-faint">
        <InlineCode text="Change them in `factory.yaml`." />
      </p>
    </section>
  );
}

/** The profile's body while it loads: the shape of a tab's text and its well. */
function Loading() {
  return (
    <div aria-busy="true" className="flex flex-col gap-3">
      <Skeleton className="h-4 w-2/5" />
      <Skeleton className="h-80 w-full" />
    </div>
  );
}

/** A role with two agents: fogond refuses every station's detail. A calm word, not an error wall. */
function Refused() {
  return (
    <EmptyState
      title="Two agents share a role"
      description={
        <InlineCode text="`fogon permissions install` refuses a factory where two agents share a role, so no station's profile can be shown. Keep one agent per role in `factory.yaml`." />
      }
    />
  );
}

/**
 * One station's profile: the header (its character at 104 px in its live state, name, role, lede, provider and
 * runtime) and the tabs Recipe, Permissions, Personality, Skills and Memory, from `GET /v1/brigade/{agent}`. The
 * header shows what the roster already knows while the detail loads, and stays when the detail is refused. The
 * open tab is in the address (`?tab=`), replaced rather than pushed, so the back button goes back to the previous
 * station, not the previous tab. `standalone` (a narrow window): the profile is the page, with the way back.
 */
export function Profile({
  agent,
  station,
  state,
  standalone,
}: {
  agent: string;
  station: Station | undefined;
  state: StationState | undefined;
  standalone: boolean;
}) {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const query = useQuery({
    queryKey: keys.brigadeAgent(agent),
    queryFn: () => client.get<Detail>(buildPath(["brigade", agent])),
    enabled: ready,
  });
  const [params, setParams] = useSearchParams();
  const [measure, width] = useWidth();
  const sideRecipe = width >= SIDE_RECIPE_FROM;
  const tabs: readonly Tab[] = sideRecipe ? TABS.filter((tab) => tab !== "recipe") : TABS;
  const asked = tabOf(params.get("tab"));
  const tab: Tab = asked !== null && tabs.includes(asked) ? asked : (tabs[0] ?? "recipe");
  const pick = (value: string) => {
    setParams(
      (current) => {
        const next = new URLSearchParams(current);
        next.set("tab", value);
        return next;
      },
      { replace: true },
    );
  };

  const detail = query.data;
  const known: Station | undefined = detail ?? station;
  const name = known === undefined ? stationName(agent) : displayName(known);
  const role = known === undefined ? null : roleLine(known);

  const header = (
    <ProfileHeader
      titleAs={standalone ? "h1" : "h2"}
      title={name}
      media={
        known === undefined ? (
          <Skeleton className="size-26 rounded-[29px]" />
        ) : (
          <StationAvatar
            station={known.role}
            agent={agent}
            size="hero"
            state={state === undefined ? undefined : stationCharacterState(state)}
          />
        )
      }
      station={known?.role}
      subtitle={role ?? undefined}
      status={
        state === undefined ? undefined : (
          <StatusBadge status={stationStatus(state)} label={stationStateLabel(state)} />
        )
      }
      description={
        known?.tagline === null || known?.tagline === undefined ? undefined : (
          <SafeText text={known.tagline} />
        )
      }
      meta={known === undefined ? undefined : <Setup station={known} />}
      breadcrumb={
        standalone ? (
          <Breadcrumb
            items={[{ label: "Brigade", href: "/brigade" }, { label: name }]}
            renderLink={routerLink}
          />
        ) : undefined
      }
      tabs={
        query.isError ? undefined : (
          <TabsList variant="header" aria-label="Profile">
            {tabs.map((value) => (
              <TabsTrigger key={value} value={value}>
                {TAB_LABELS[value]}
              </TabsTrigger>
            ))}
          </TabsList>
        )
      }
    />
  );

  let body: ReactNode;
  if (query.isError) {
    body =
      codeOf(query.error) === "refused" ? (
        <Refused />
      ) : (
        <FogondErrorNotice
          error={query.error}
          onRetry={() => void query.refetch()}
          words={BRIGADE_ERRORS}
        />
      );
  } else if (detail === undefined) {
    body = <Loading />;
  } else {
    const panels = tabs.map((value) => (
      <TabsContent key={value} value={value} className="pt-0">
        {value === "recipe" && <RecipePanel recipe={detail.recipe} />}
        {value === "permissions" && <PermissionsPanel station={detail} />}
        {value === "personality" && <PersonalityPanel personality={detail.personality} />}
        {value === "skills" && <SkillsPanel station={detail} />}
        {value === "memory" && <MemoryPanel station={detail} />}
      </TabsContent>
    ));
    body = sideRecipe ? (
      <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,0.9fr)] items-start gap-12">
        <div className="min-w-0">{panels}</div>
        <Section title="Recipe">
          <RecipePanel recipe={detail.recipe} />
        </Section>
      </div>
    ) : (
      panels
    );
  }

  return (
    <Tabs value={tab} onValueChange={pick} className="contents">
      <Page as={standalone ? "main" : "div"} ref={measure} header={header}>
        {body}
      </Page>
    </Tabs>
  );
}
