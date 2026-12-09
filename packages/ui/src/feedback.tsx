import { CircleAlert, TriangleAlert } from "lucide-react";
import type { HTMLAttributes, ReactNode } from "react";
import { cn } from "./lib/cn.ts";

/** The notice tones: a `warning` can be ignored for now, a `failure` stops the work. */
export type NoticeTone = "warning" | "failure";

/** Props of {@link Notice}. */
export interface NoticeProps extends Omit<HTMLAttributes<HTMLDivElement>, "title"> {
  tone?: NoticeTone;
  /** What happened, in a few words. */
  title: ReactNode;
  /** An optional action (a button) the human can take. */
  action?: ReactNode;
}

/** A failure that stays until it is fixed (the daemon is unreachable, a check fails). */
export function Notice({
  tone = "failure",
  title,
  action,
  children,
  className,
  ...props
}: NoticeProps) {
  const Icon = tone === "failure" ? CircleAlert : TriangleAlert;
  return (
    <div
      role={tone === "failure" ? "alert" : "status"}
      className={cn(
        "flex items-start gap-3 rounded-card border bg-surface-card p-3 text-body-sm",
        tone === "failure" ? "border-status-failed" : "border-status-warning",
        className,
      )}
      {...props}
    >
      <Icon
        aria-hidden
        size={16}
        strokeWidth={1.75}
        className={cn(
          "mt-0.5 shrink-0",
          tone === "failure" ? "text-status-failed" : "text-status-warning",
        )}
      />
      <div className="min-w-0 flex-1">
        <p className="font-medium text-ink-foreground">{title}</p>
        {children === undefined ? null : <div className="mt-1 text-ink-muted">{children}</div>}
      </div>
      {action === undefined ? null : <div className="shrink-0">{action}</div>}
    </div>
  );
}

/** Props of {@link FieldError}. */
export type FieldErrorProps = HTMLAttributes<HTMLParagraphElement>;

/** The error under its field, in words that say what to change. Link it with `aria-describedby`. */
export function FieldError({ className, ...props }: FieldErrorProps) {
  return <p className={cn("mt-1 text-label text-status-failed", className)} {...props} />;
}

/** Props of {@link EmptyState}. */
export interface EmptyStateProps extends Omit<HTMLAttributes<HTMLDivElement>, "title"> {
  /** What is missing. */
  title: ReactNode;
  /** The one thing to do about it: a short line, then optionally `action`. */
  description?: ReactNode;
  /** The one button that fixes it. */
  action?: ReactNode;
}

/** The shared empty state: what is missing, and the one thing to do about it. */
export function EmptyState({ title, description, action, className, ...props }: EmptyStateProps) {
  return (
    <div
      className={cn(
        "flex flex-col items-center gap-2 rounded-card border border-dashed border-surface-border p-8 text-center",
        className,
      )}
      {...props}
    >
      <p className="text-body font-medium text-ink-foreground">{title}</p>
      {description === undefined ? null : (
        <p className="max-w-sm text-body-sm text-ink-muted">{description}</p>
      )}
      {action === undefined ? null : <div className="mt-2">{action}</div>}
    </div>
  );
}
