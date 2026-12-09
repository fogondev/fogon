/** A push parser of the `text/event-stream` framing, with no I/O (FOGO-157, CISO N4). */

/** One event is capped at 1 MiB, including a line still waiting for its line end (N4). */
export const MAX_EVENT_BYTES = 1_048_576;

/** One dispatched event. */
export interface SseEvent {
  id: string | undefined;
  type: string;
  data: string;
}

/** Thrown by `push` when the event being built passes `MAX_EVENT_BYTES`: the caller drops the stream. */
export class SseTooLargeError extends Error {
  constructor() {
    super("sse_event_too_large");
  }
}

const encoder = new TextEncoder();

function byteLength(text: string): number {
  return encoder.encode(text).length;
}

/** The bytes a line adds to an event: its value, without the field name and one leading space. */
function valueBytes(line: string): number {
  const colon = line.indexOf(":");
  if (colon < 0) {
    return byteLength(line);
  }
  const value = line.slice(colon + 1);
  return byteLength(value.startsWith(" ") ? value.slice(1) : value);
}

/** Creates a parser. `onComment` is called for each `:` line (keep-alive). */
export function createSseParser(
  onEvent: (event: SseEvent) => void,
  onComment?: () => void,
): { push(chunk: Uint8Array): void; end(): void } {
  const decoder = new TextDecoder("utf-8");
  let pending = "";
  let skipLf = false;
  let dead = false;
  let dataLines: string[] = [];
  let dataBytes = 0;
  let type = "";
  let lastId: string | undefined;

  function fail(): never {
    dead = true;
    pending = "";
    dataLines = [];
    throw new SseTooLargeError();
  }

  function line(text: string): void {
    if (text === "") {
      if (dataLines.length > 0) {
        const event = {
          id: lastId,
          type: type === "" ? "message" : type,
          data: dataLines.join("\n"),
        };
        dataLines = [];
        dataBytes = 0;
        type = "";
        onEvent(event);
      } else {
        type = "";
      }
      return;
    }
    if (text.startsWith(":")) {
      onComment?.();
      return;
    }
    const colon = text.indexOf(":");
    const field = colon < 0 ? text : text.slice(0, colon);
    let value = colon < 0 ? "" : text.slice(colon + 1);
    if (value.startsWith(" ")) {
      value = value.slice(1);
    }
    if (field === "data") {
      dataBytes += byteLength(value) + (dataLines.length > 0 ? 1 : 0);
      if (dataBytes > MAX_EVENT_BYTES) {
        fail();
      }
      dataLines.push(value);
    } else if (field === "event") {
      type = value;
    } else if (field === "id" && !value.includes("\0")) {
      lastId = value;
    }
  }

  return {
    push(chunk) {
      if (dead) {
        throw new SseTooLargeError();
      }
      let text = decoder.decode(chunk, { stream: true });
      if (skipLf && text.startsWith("\n")) {
        text = text.slice(1);
      }
      if (text !== "") {
        skipLf = false;
      }
      pending += text;
      let start = 0;
      for (let i = 0; i < pending.length; i++) {
        const c = pending[i];
        if (c !== "\r" && c !== "\n") {
          continue;
        }
        line(pending.slice(start, i));
        if (c === "\r") {
          if (pending[i + 1] === "\n") {
            i++;
          } else if (i + 1 === pending.length) {
            skipLf = true;
          }
        }
        start = i + 1;
      }
      pending = pending.slice(start);
      if (pending !== "" && dataBytes + valueBytes(pending) > MAX_EVENT_BYTES) {
        fail();
      }
    },
    end() {
      pending = "";
      dataLines = [];
      dataBytes = 0;
      type = "";
    },
  };
}
