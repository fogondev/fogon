import { X } from "lucide-react";
import { Toast as Primitive } from "radix-ui";
import { createContext, type ReactNode, useCallback, useContext, useMemo, useState } from "react";
import { IconButton } from "./button.tsx";
import { cn } from "./lib/cn.ts";

/** A toast reports an action that finished (`success`) or failed (`failure`). */
export interface ToastMessage {
  title: string;
  description?: string;
  tone?: "success" | "failure";
}

interface Entry extends ToastMessage {
  id: number;
}

const ToastContext = createContext<((message: ToastMessage) => void) | null>(null);

/** Shows a toast: `const toast = useToast(); toast({ title: "Order up!" })`. Needs a `ToastProvider`. */
export function useToast(): (message: ToastMessage) => void {
  const show = useContext(ToastContext);
  if (show === null) {
    throw new Error("useToast needs a ToastProvider above it.");
  }
  return show;
}

/** Props of {@link ToastProvider}. */
export interface ToastProviderProps {
  children: ReactNode;
  /** How long a toast stays, in milliseconds. */
  duration?: number;
}

/** Holds the toasts on screen and renders them in the bottom-right corner. Wrap the app once. */
export function ToastProvider({ children, duration = 5000 }: ToastProviderProps) {
  const [entries, setEntries] = useState<Entry[]>([]);
  const show = useCallback((message: ToastMessage) => {
    setEntries((current) => [...current, { ...message, id: Date.now() + current.length }]);
  }, []);
  const remove = useCallback((id: number) => {
    setEntries((current) => current.filter((entry) => entry.id !== id));
  }, []);
  const context = useMemo(() => show, [show]);
  return (
    <ToastContext.Provider value={context}>
      <Primitive.Provider duration={duration} label="Notifications">
        {children}
        {entries.map((entry) => (
          <Primitive.Root
            key={entry.id}
            onOpenChange={(open) => {
              if (!open) {
                remove(entry.id);
              }
            }}
            className={cn(
              "fogon-fade flex items-start gap-3 rounded-card border bg-surface-raised p-3 text-body-sm",
              entry.tone === "failure" ? "border-status-failed" : "border-surface-border",
            )}
          >
            <div className="min-w-0 flex-1">
              <Primitive.Title className="font-medium text-ink-foreground">
                {entry.title}
              </Primitive.Title>
              {entry.description === undefined ? null : (
                <Primitive.Description className="mt-0.5 text-ink-muted">
                  {entry.description}
                </Primitive.Description>
              )}
            </div>
            <Primitive.Close asChild>
              <IconButton label="Dismiss" size="xs">
                <X aria-hidden size={16} strokeWidth={1.75} />
              </IconButton>
            </Primitive.Close>
          </Primitive.Root>
        ))}
        <Primitive.Viewport className="fixed right-4 bottom-4 z-50 flex w-80 max-w-[calc(100vw-2rem)] flex-col gap-2 outline-none" />
      </Primitive.Provider>
    </ToastContext.Provider>
  );
}
