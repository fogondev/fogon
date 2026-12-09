import {
  type CacheEffect,
  cacheEffects,
  type FogondEvent,
  SHAPE_MISMATCH,
  type StreamStatus,
  startEventStream,
} from "@fogon/fogond-client";
import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { createContext, type ReactNode, useContext, useEffect, useRef, useState } from "react";
import { useConnectionState, useFogond } from "./connection.tsx";

type Listener = (event: FogondEvent) => void;

interface EventsContextValue {
  status: StreamStatus;
  collector: string | null;
  subscribe(listener: Listener): () => void;
}

const EventsContext = createContext<EventsContextValue | null>(null);

/** Applies one effect to the cache; returns the new collector banner when the effect sets it. */
export function applyEffect(
  queryClient: QueryClient,
  effect: CacheEffect,
): string | null | undefined {
  switch (effect.kind) {
    case "invalidate":
      void queryClient.invalidateQueries({ queryKey: effect.key });
      return undefined;
    case "set":
      queryClient.setQueryData(effect.key, effect.data);
      return undefined;
    case "update": {
      let mismatch = false;
      queryClient.setQueriesData({ queryKey: effect.key }, (old: unknown) => {
        const next = effect.update(old);
        if (next === SHAPE_MISMATCH) {
          mismatch = true;
          return old;
        }
        return next;
      });
      if (mismatch) {
        void queryClient.invalidateQueries({ queryKey: effect.key });
      }
      return undefined;
    }
    case "collector":
      return effect.message;
  }
}

/**
 * The window's one event stream. It starts when the client first connects, applies each event's effects to the
 * query cache, then tells the `useFogondEvents` listeners.
 */
export function EventStreamProvider({ children }: { children: ReactNode }) {
  const client = useFogond();
  const queryClient = useQueryClient();
  const connected = useConnectionState().kind === "connected";
  const [status, setStatus] = useState<StreamStatus>("idle");
  const [collector, setCollector] = useState<string | null>(null);
  const listeners = useRef(new Set<Listener>());
  const [everConnected, setEverConnected] = useState(false);

  if (connected && !everConnected) {
    setEverConnected(true);
  }

  useEffect(() => {
    if (!everConnected) {
      return;
    }
    let epoch: string | undefined;
    const stream = startEventStream({
      client,
      onStatus: setStatus,
      onEvent(event) {
        for (const effect of cacheEffects(event, { previousEpoch: epoch })) {
          const banner = applyEffect(queryClient, effect);
          if (banner !== undefined) {
            setCollector(banner);
          }
        }
        if (event.type === "hello") {
          const next = (event.data as { epoch?: unknown } | null)?.epoch;
          epoch = typeof next === "string" ? next : epoch;
        }
        for (const listener of listeners.current) {
          try {
            listener(event);
          } catch {
            // A listener that throws never stops the stream or the others.
          }
        }
      },
    });
    return () => stream.stop();
  }, [everConnected, client, queryClient]);

  const [subscribe] = useState(() => (listener: Listener) => {
    listeners.current.add(listener);
    return () => {
      listeners.current.delete(listener);
    };
  });
  return (
    <EventsContext.Provider value={{ subscribe, status, collector }}>
      {children}
    </EventsContext.Provider>
  );
}

function useEvents(): EventsContextValue {
  const value = useContext(EventsContext);
  if (value === null) {
    throw new Error("needs an EventStreamProvider");
  }
  return value;
}

/** The stream's status and the collector banner text (null when clear). */
export function useStreamBanners(): { status: StreamStatus; collector: string | null } {
  const { status, collector } = useEvents();
  return { status, collector };
}

/** Calls `listener` with every event, after its cache effects are applied. */
export function useFogondEvents(listener: Listener): void {
  const { subscribe } = useEvents();
  const latest = useRef(listener);
  latest.current = listener;
  useEffect(() => subscribe((event) => latest.current(event)), [subscribe]);
}
