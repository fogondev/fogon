import { CircleAlert, TriangleAlert } from "lucide-react";
import { Fragment, type HTMLAttributes, type ReactNode } from "react";
import { cn } from "./lib/cn.ts";

/** Props of {@link InlineCode}. */
export interface InlineCodeProps {
  /** Text that may hold code between backticks (`` `gh auth login` ``), as the daemon's messages do. */
  text: string;
}

/** Text with its backtick spans drawn as inline code (mono, on a quiet fill), without the backticks. */
export function InlineCode({ text }: InlineCodeProps) {
  const parts = text.split(/`([^`]+)`/);
  return (
    <>
      {parts.map((part, index) =>
        // Odd parts were between backticks.
        index % 2 === 1 ? (
          <code
            // biome-ignore lint/suspicious/noArrayIndexKey: the parts are positional and never reorder.
            key={index}
            className="rounded-[calc(var(--fogon-radius-control)-3px)] bg-surface-raised px-1 py-px font-mono text-label text-ink-foreground"
          >
            {part}
          </code>
        ) : (
          // biome-ignore lint/suspicious/noArrayIndexKey: the parts are positional and never reorder.
          <Fragment key={index}>{part}</Fragment>
        ),
      )}
    </>
  );
}

/** A string with inline code drawn; anything else as it is. */
function withCode(node: ReactNode): ReactNode {
  return typeof node === "string" ? <InlineCode text={node} /> : node;
}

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
        <p className="font-medium text-ink-foreground">{withCode(title)}</p>
        {children === undefined ? null : (
          <div className="mt-1 text-ink-muted">{withCode(children)}</div>
        )}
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

/** Props of {@link FieldHint}. */
export type FieldHintProps = HTMLAttributes<HTMLParagraphElement>;

/**
 * A quiet line under a field that says what it needs before the human gets it wrong ("A comment is required"); it
 * is why a disabled submit is disabled. Link it with `aria-describedby`; an error replaces it with a `FieldError`.
 */
export function FieldHint({ className, ...props }: FieldHintProps) {
  return <p className={cn("mt-1 text-label text-ink-faint", className)} {...props} />;
}

/** Props of {@link EmptyState}. */
export interface EmptyStateProps extends Omit<HTMLAttributes<HTMLDivElement>, "title"> {
  /** What is missing. */
  title: ReactNode;
  /** The one thing to do about it: a short line, then optionally `action`. */
  description?: ReactNode;
  /** The one button that fixes it. */
  action?: ReactNode;
  /**
   * `inline` (default): compact, inside a section or a table. `page`: the whole page is empty (first run, no
   * projects); it centers itself in the page with `media` above.
   */
  variant?: "inline" | "page";
  /** A picture above the title on a `page` empty state: Ember, or a 24 px icon. */
  media?: ReactNode;
}

/** The shared empty state: what is missing, and the one thing to do about it. */
export function EmptyState({
  title,
  description,
  action,
  variant = "inline",
  media,
  className,
  ...props
}: EmptyStateProps) {
  const page = variant === "page";
  return (
    <div
      data-variant={variant}
      className={cn(
        "flex flex-col items-center text-center",
        page ? "min-h-64 flex-1 justify-center gap-3 px-6 py-12" : "gap-1 px-4 py-6",
        className,
      )}
      {...props}
    >
      {media !== undefined && <div className="mb-1 flex shrink-0 text-ink-faint">{media}</div>}
      <p className={cn("font-medium text-ink-foreground", page ? "text-body-lg" : "text-body-sm")}>
        {title}
      </p>
      {description === undefined ? null : (
        <p className={cn("max-w-sm text-ink-muted", page ? "text-body-sm" : "text-label")}>
          {description}
        </p>
      )}
      {action === undefined ? null : <div className={page ? "mt-3" : "mt-2"}>{action}</div>}
    </div>
  );
}

/** Props of {@link InlineWarning}. */
export interface InlineWarningProps {
  /** The warning, in words; it may run on (a list of files under it). */
  children: ReactNode;
  /** `default` (body text, a 16 px icon) inside a row; `sm` (label text, 14 px) as a hint under a sentence. */
  size?: "default" | "sm";
  /** The text color is muted ink; pass `text-ink-foreground` when the warning is the row's news. */
  className?: string;
}

/**
 * A warning that belongs to one thing on the page (a pull request changed after the checks, a command that can run
 * code): the warning icon in the warning color and the words in ink, inline where the thing is. A warning about
 * the whole page is a `Notice`.
 */
export function InlineWarning({ children, size = "default", className }: InlineWarningProps) {
  const small = size === "sm";
  return (
    <div
      className={cn(
        "flex min-w-0 gap-2 text-ink-muted",
        small ? "items-center gap-1.5 text-label" : "items-start text-body-sm",
        className,
      )}
    >
      <TriangleAlert
        aria-hidden
        size={small ? 14 : 16}
        strokeWidth={1.75}
        className={cn("shrink-0 text-status-warning", !small && "mt-0.5")}
      />
      <div className="min-w-0 flex-1">{children}</div>
    </div>
  );
}
