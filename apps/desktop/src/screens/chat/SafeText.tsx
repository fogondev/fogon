import { openUrl } from "@tauri-apps/plugin-opener";
import { Fragment, type ReactNode } from "react";

/** A markdown link `[label](target)` or a bare `https://` address; nothing else in agent text is markup. */
const TOKEN = /(!?)\[([^\]\n]{0,200})\]\(([^)\s]{1,2000})\)|https:\/\/[^\s<>"'`]{1,2000}/g;

/** Punctuation that ends a sentence, not an address. */
const TRAILING = /[.,;:!?)\]]+$/;

/** The address when `target` is a plain `https:` URL with a host and no credentials; otherwise null. */
export function safeHttpsUrl(target: string): URL | null {
  try {
    const url = new URL(target);
    if (
      url.protocol !== "https:" ||
      url.hostname === "" ||
      url.username !== "" ||
      url.password !== ""
    ) {
      return null;
    }
    return url;
  } catch {
    return null;
  }
}

/** Opens an address outside the app: the system browser in the shell, a new tab in a plain browser. */
async function openOutside(url: string): Promise<void> {
  try {
    await openUrl(url);
  } catch {
    window.open(url, "_blank", "noopener,noreferrer");
  }
}

function Link({ url, label }: { url: URL; label: string | null }) {
  return (
    <a
      href={url.href}
      rel="noopener noreferrer"
      className="rounded-control text-ink-foreground underline decoration-ink-faint underline-offset-2 transition-colors hover:decoration-ink-foreground"
      onClick={(event) => {
        event.preventDefault();
        void openOutside(url.href);
      }}
    >
      {label === null ? url.href : `${label} (${url.host})`}
    </a>
  );
}

/**
 * Agent text is untrusted (D58, N2): it renders as text with its line breaks, and only `https:` addresses become
 * links, always showing the destination host. Images, HTML and every other scheme stay as the literal text.
 */
export function SafeText({ text }: { text: string }) {
  const parts: ReactNode[] = [];
  let last = 0;
  for (const match of text.matchAll(TOKEN)) {
    const start = match.index ?? 0;
    let end = start + match[0].length;
    let node: ReactNode = null;
    if (match[3] !== undefined) {
      const url = match[1] === "" ? safeHttpsUrl(match[3]) : null;
      if (url !== null) {
        node = <Link url={url} label={match[2] ?? ""} />;
      }
    } else {
      const trailing = TRAILING.exec(match[0])?.[0] ?? "";
      const address = match[0].slice(0, match[0].length - trailing.length);
      const url = safeHttpsUrl(address);
      if (url !== null) {
        end = start + address.length;
        node = <Link url={url} label={null} />;
      }
    }
    if (node !== null) {
      parts.push(text.slice(last, start), <Fragment key={start}>{node}</Fragment>);
      last = end;
    }
  }
  parts.push(text.slice(last));
  // `anywhere` breaks a long address or path that has no space, so it never pushes the thread wider.
  return <span className="whitespace-pre-wrap wrap-anywhere">{parts}</span>;
}
