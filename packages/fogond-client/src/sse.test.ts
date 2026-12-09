import { describe, expect, it } from "vitest";
import { createSseParser, MAX_EVENT_BYTES, type SseEvent, SseTooLargeError } from "./sse.ts";

const enc = new TextEncoder();

function parse(chunks: Uint8Array[]) {
  const events: SseEvent[] = [];
  let comments = 0;
  const p = createSseParser(
    (e) => events.push(e),
    () => comments++,
  );
  for (const c of chunks) {
    p.push(c);
  }
  p.end();
  return { events, comments };
}

function splitEveryByte(bytes: Uint8Array): Uint8Array[] {
  return Array.from(bytes, (b) => Uint8Array.of(b));
}

describe("the SSE parser (AC21)", () => {
  it("joins data lines with a newline and defaults the type to message", () => {
    const { events } = parse([enc.encode("id: a\ndata: one\ndata: two\n\n")]);
    expect(events).toEqual([{ id: "a", type: "message", data: "one\ntwo" }]);
  });

  it("reports a comment and dispatches nothing", () => {
    const { events, comments } = parse([enc.encode(": keep-alive\n\n")]);
    expect(events).toEqual([]);
    expect(comments).toBe(1);
  });

  it.each([
    ["LF", "\n"],
    ["CRLF", "\r\n"],
    ["CR", "\r"],
  ])("handles %s line ends", (_n, eol) => {
    const { events } = parse([enc.encode(`event: x${eol}data: y${eol}${eol}`)]);
    expect(events).toEqual([{ id: undefined, type: "x", data: "y" }]);
  });

  it("treats CR at the end of a chunk and LF at the start of the next as one line end", () => {
    const { events } = parse([enc.encode("data: a\r"), enc.encode("\ndata: b\r\n\r\n")]);
    expect(events).toEqual([{ id: undefined, type: "message", data: "a\nb" }]);
  });

  it("gives the same event when split at every byte, with multi-byte characters", () => {
    const text = "id: 1\nevent: t\ndata: ñ🔥 ok\n\n";
    const whole = parse([enc.encode(text)]).events;
    expect(parse(splitEveryByte(enc.encode(text))).events).toEqual(whole);
    expect(whole[0]?.data).toBe("ñ🔥 ok");
  });

  it("does not dispatch an incomplete event at end()", () => {
    expect(parse([enc.encode("data: a\n")]).events).toEqual([]);
  });

  it("keeps the id across events and ignores retry, unknown fields and an id with NUL", () => {
    const { events } = parse([
      enc.encode("id: a\ndata: 1\n\nretry: 5\nfoo: bar\nid: b\0c\ndata: 2\n\ndata\n\n"),
    ]);
    expect(events.map((e) => [e.id, e.data])).toEqual([
      ["a", "1"],
      ["a", "2"],
      ["a", ""],
    ]);
  });
});

describe("the event cap (AC21b)", () => {
  const line = (n: number) => `data: ${"x".repeat(n)}\n\n`;

  it("dispatches an event of exactly MAX_EVENT_BYTES", () => {
    expect(parse([enc.encode(line(MAX_EVENT_BYTES))]).events).toHaveLength(1);
  });

  it("throws one byte over", () => {
    expect(() => parse([enc.encode(line(MAX_EVENT_BYTES + 1))])).toThrow(SseTooLargeError);
  });

  it("counts several data lines together", () => {
    const half = "x".repeat(MAX_EVENT_BYTES / 2);
    expect(() => parse([enc.encode(`data: ${half}\ndata: ${half}\n\n`)])).toThrow(SseTooLargeError);
  });

  it("throws on an unterminated line before accepting the next chunk", () => {
    const p = createSseParser(() => undefined);
    const chunk = new Uint8Array(65_536).fill(120);
    let pushed = 0;
    expect(() => {
      for (let i = 0; i < 40; i++) {
        p.push(chunk);
        pushed++;
      }
    }).toThrow(SseTooLargeError);
    expect(pushed).toBe(16);
    expect(() => p.push(chunk)).toThrow(SseTooLargeError);
  });
});
