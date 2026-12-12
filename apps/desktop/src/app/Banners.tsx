import { Notice } from "@fogon/ui";
import { useLocation } from "react-router";
import { useStreamBanners } from "./events.tsx";

const MAX_MESSAGE = 300;

/** The banners above the routed screen: a lost stream and a failed collector. Text only, announced, no focus. */
export function Banners() {
  const { status, collector } = useStreamBanners();
  const { pathname } = useLocation();
  const message =
    collector !== null && collector.length > MAX_MESSAGE
      ? `${collector.slice(0, MAX_MESSAGE)}…`
      : collector;
  return (
    <>
      {status === "reconnecting" && pathname !== "/welcome" ? (
        <Notice tone="warning" title="Reconnecting…" role="status" />
      ) : null}
      {message === null ? null : (
        <Notice tone="failure" title="The kitchen lost touch with the orchestrator:" role="status">
          {message}
        </Notice>
      )}
    </>
  );
}
