"""A deliberately small TOML reader for the gate files (deny.toml), so the gate runs on any Python 3 (tomllib needs 3.11).

Supported: comments, `[table]` and `[a.b]` headers, `key = value` with basic strings, booleans, integers, floats,
arrays (multi-line, trailing commas) and inline tables. Anything else (array of tables, multi-line strings, dates,
literal strings, dotted keys on the left of `=`) raises ValueError: the gate fails closed on what it cannot read.
"""

import re

BARE_KEY = re.compile(r"[A-Za-z0-9_-]+")
NUMBER = re.compile(r"[+-]?\d+(\.\d+)?")


def strip_comment(line):
    out, in_string, escaped = [], False, False
    for ch in line:
        if in_string:
            out.append(ch)
            if escaped:
                escaped = False
            elif ch == "\\":
                escaped = True
            elif ch == '"':
                in_string = False
        elif ch == '"':
            in_string = True
            out.append(ch)
        elif ch == "#":
            break
        else:
            out.append(ch)
    return "".join(out).strip()


def depth_change(text):
    depth, in_string, escaped = 0, False, False
    for ch in text:
        if in_string:
            if escaped:
                escaped = False
            elif ch == "\\":
                escaped = True
            elif ch == '"':
                in_string = False
        elif ch == '"':
            in_string = True
        elif ch in "[{":
            depth += 1
        elif ch in "]}":
            depth -= 1
    return depth


class Reader:
    def __init__(self, text):
        self.text, self.pos = text, 0

    def skip(self):
        while self.pos < len(self.text) and self.text[self.pos] in " \t\n":
            self.pos += 1

    def peek(self):
        self.skip()
        return self.text[self.pos] if self.pos < len(self.text) else ""

    def expect(self, ch):
        if self.peek() != ch:
            raise ValueError(f"expected {ch!r} in {self.text!r}")
        self.pos += 1

    def value(self):
        ch = self.peek()
        if ch == '"':
            return self.string()
        if ch == "[":
            return self.array()
        if ch == "{":
            return self.inline_table()
        for word, result in (("true", True), ("false", False)):
            if self.text.startswith(word, self.pos):
                self.pos += len(word)
                return result
        match = NUMBER.match(self.text, self.pos)
        if match:
            self.pos = match.end()
            return float(match.group()) if "." in match.group() else int(match.group())
        raise ValueError(f"cannot read value in {self.text!r}")

    def string(self):
        self.pos += 1
        out = []
        while self.pos < len(self.text):
            ch = self.text[self.pos]
            self.pos += 1
            if ch == '"':
                return "".join(out)
            if ch == "\\":
                nxt = self.text[self.pos]
                self.pos += 1
                if nxt not in '"\\':
                    raise ValueError(f"unsupported escape in {self.text!r}")
                out.append(nxt)
            else:
                out.append(ch)
        raise ValueError("unterminated string")

    def array(self):
        self.expect("[")
        items = []
        while self.peek() != "]":
            items.append(self.value())
            if self.peek() == ",":
                self.pos += 1
            elif self.peek() != "]":
                raise ValueError(f"bad array in {self.text!r}")
        self.pos += 1
        return items

    def inline_table(self):
        self.expect("{")
        table = {}
        while self.peek() != "}":
            self.skip()
            match = BARE_KEY.match(self.text, self.pos)
            if not match:
                raise ValueError(f"bad inline table in {self.text!r}")
            self.pos = match.end()
            self.expect("=")
            table[match.group()] = self.value()
            if self.peek() == ",":
                self.pos += 1
            elif self.peek() != "}":
                raise ValueError(f"bad inline table in {self.text!r}")
        self.pos += 1
        return table


def loads(text):
    data, current = {}, None
    statements, pending = [], ""
    for raw in text.splitlines():
        line = strip_comment(raw)
        if not line and not pending:
            continue
        pending = f"{pending} {line}".strip() if pending else line
        if depth_change(pending) > 0 and not pending.startswith("["):
            continue
        if pending.startswith("[") and depth_change(pending) != 0:
            raise ValueError(f"cannot read table header {pending!r}")
        statements.append(pending)
        pending = ""
    if pending:
        raise ValueError(f"unterminated statement {pending!r}")
    current = data
    for statement in statements:
        if statement.startswith("[["):
            raise ValueError("arrays of tables are not supported")
        if statement.startswith("["):
            if not statement.endswith("]"):
                raise ValueError(f"bad table header {statement!r}")
            current = data
            for part in statement[1:-1].strip().split("."):
                if not BARE_KEY.fullmatch(part.strip()):
                    raise ValueError(f"bad table name {statement!r}")
                current = current.setdefault(part.strip(), {})
            continue
        key, sep, rest = statement.partition("=")
        key = key.strip()
        if not sep or not BARE_KEY.fullmatch(key):
            raise ValueError(f"cannot read {statement!r}")
        if key in current:
            raise ValueError(f"duplicate key {key!r}")
        reader = Reader(rest)
        current[key] = reader.value()
        if reader.peek() != "":
            raise ValueError(f"trailing text in {statement!r}")
    return data
