"""A reader for the data part of Crystal's Lua scripts.

It runs no Lua. It reads literals, table constructors, assignments and calls, and keeps the line
of each. Anything it cannot evaluate stays a `Sym` with its source text, never a guessed value.
"""
import re

TOKEN = re.compile(
    r"""(?P<skip>\s+|--\[(?P<cq>=*)\[.*?\](?P=cq)\]|--[^\n]*)
      |(?P<long>\[(?P<lq>=*)\[.*?\](?P=lq)\])
      |(?P<str>"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*')
      |(?P<num>0[xX][0-9a-fA-F]+|\d+\.?\d*(?:[eE][+-]?\d+)?|\.\d+)
      |(?P<name>[A-Za-z_]\w*)
      |(?P<op>\.\.\.|\.\.|==|~=|<=|>=|<<|>>|//|[-+*/%^#&|~<>=(){}\[\];:,.!?@$`\\])""",
    re.S | re.X,
)
ESCAPES = {"n": "\n", "t": "\t", "r": "\r", "\\": "\\", '"': '"', "'": "'", "\n": "\n"}
BLOCK_OPEN = {"function", "if", "do", "repeat"}
BINARY = {
    "or": 1, "and": 2, "<": 3, ">": 3, "<=": 3, ">=": 3, "==": 3, "~=": 3, "|": 4, "&": 4,
    "<<": 4, ">>": 4, "..": 5, "+": 6, "-": 6, "*": 7, "/": 7, "//": 7, "%": 7, "^": 9,
}


class Sym(str):
    """An expression that is not a literal: a constant name, a call or a function body."""


class Table:
    """A table constructor: `named` holds `key = value`, `array` the positional values."""

    def __init__(self, line):
        self.line, self.named, self.array, self.lines = line, {}, [], {}

    def get(self, *names, default=None):
        for name in names:
            if name in self.named:
                return self.named[name]
        return default

    def tables(self):
        return [value for value in self.array if isinstance(value, Table)]

    def line_of(self, name):
        return self.lines.get(name, self.line)


class Call:
    """A call `name(args)`; `name` keeps the dots and colons of the source."""

    def __init__(self, name, args, line, position):
        self.name, self.args, self.line, self.position = name, args, line, position


def tokenize(text):
    tokens, line, at = [], 1, 0
    if text.startswith("#"):
        at = text.find("\n") if "\n" in text else len(text)
    while at < len(text):
        match = TOKEN.match(text, at)
        if not match:
            at += 1
            continue
        kind, raw = match.lastgroup, match.group()
        if match.group("long") is not None:
            size = len(match.group("lq")) + 2
            body = raw[size:-size]
            tokens.append(("str", body[1:] if body.startswith("\n") else body, line))
        elif kind == "str":
            value = re.sub(
                r"\\(\d{1,3}|.|\n)",
                lambda m: chr(int(m[1])) if m[1].isdigit() else ESCAPES.get(m[1], m[1]),
                raw[1:-1],
            )
            tokens.append(("str", value, line))
        elif kind == "num":
            value = int(raw, 16) if raw[:2].lower() == "0x" else float(raw)
            tokens.append(("num", int(value) if value == int(value) else value, line))
        elif kind in ("name", "op"):
            tokens.append((kind, raw, line))
        line += raw.count("\n")
        at = match.end()
    tokens.append(("end", "", line))
    return tokens


class Script:
    """One Lua file. `env` seeds the values of names defined elsewhere."""

    def __init__(self, text, env=None):
        self.tokens = tokenize(text)
        self.env = dict(env or {})
        self.at = 0

    # -- expressions
    def peek(self, value=None):
        token = self.tokens[self.at]
        return token if value is None else token[0] in ("op", "name") and token[1] == value

    def take(self, value):
        if self.peek(value):
            self.at += 1
            return True
        return False

    def skip_block(self):
        """`self.at` is on the opening word; leave it behind the matching end."""
        depth = 0
        while self.peek()[0] != "end":
            kind, value, _ = self.peek()
            self.at += 1
            if kind == "name":
                if value in BLOCK_OPEN:
                    depth += 1
                elif value in ("end", "until"):
                    depth -= 1
                    if depth <= 0:
                        return

    def text(self, start, stop):
        return " ".join(str(token[1]) for token in self.tokens[start:stop])

    def expression(self, limit=0):
        start = self.at
        left = self.operand()
        while True:
            kind, op, _ = self.peek()
            power = BINARY.get(op) if kind in ("op", "name") else None
            if power is None or power <= limit:
                return left
            self.at += 1
            right = self.expression(power if op not in ("..", "^") else power - 1)
            left = self.apply(op, left, right, start)

    def apply(self, op, left, right, start):
        number = lambda v: isinstance(v, (int, float)) and not isinstance(v, bool)
        if number(left) and number(right):
            try:
                value = {
                    "+": lambda: left + right, "-": lambda: left - right,
                    "*": lambda: left * right, "/": lambda: left / right,
                    "//": lambda: left // right, "%": lambda: left % right,
                    "^": lambda: left**right,
                }.get(op, lambda: None)()
            except (ArithmeticError, ValueError):
                value = None
            if isinstance(value, float) and value.is_integer():
                return int(value)
            if value is not None:
                return value
        if op == ".." and isinstance(left, (str, int)) and isinstance(right, (str, int)):
            if not isinstance(left, Sym) and not isinstance(right, Sym):
                return str(left) + str(right)
        return Sym(self.text(start, self.at))

    def operand(self):
        start = self.at
        kind, value, line = self.peek()
        if kind == "op" and value in "-#~" or kind == "name" and value == "not":
            self.at += 1
            inner = self.expression(8)
            if value == "-" and isinstance(inner, (int, float)) and not isinstance(inner, bool):
                return -inner
            return Sym(self.text(start, self.at))
        if kind in ("num", "str"):
            self.at += 1
            return value
        if kind == "op" and value == "{":
            return self.table()
        if kind == "name" and value == "function":
            self.skip_block()
            return Sym("function")
        if kind == "name" and value in ("true", "false", "nil"):
            self.at += 1
            return {"true": True, "false": False, "nil": None}[value]
        result = None
        if kind == "op" and value == "(":
            self.at += 1
            result = self.expression()
            self.take(")")
        elif kind == "name":
            self.at += 1
            result = self.env.get(value, Sym(value))
        else:
            self.at += 1
            return Sym(str(value))
        return self.suffix(result, start)

    def suffix(self, result, start):
        while True:
            kind, value, _ = self.peek()
            if kind == "op" and value in (".", ":") and self.tokens[self.at + 1][0] == "name":
                name = self.tokens[self.at + 1][1]
                self.at += 2
                found = result.get(name) if isinstance(result, Table) and value == "." else None
                result = found if found is not None else self.env.get(
                    self.text(start, self.at).replace(" ", ""),
                    Sym(self.text(start, self.at).replace(" ", "")),
                )
            elif kind == "op" and value == "[":
                self.at += 1
                key = self.expression()
                self.take("]")
                found = None
                if isinstance(result, Table):
                    found = result.get(key)
                    if found is None and isinstance(key, int) and 0 < key <= len(result.array):
                        found = result.array[key - 1]
                result = found if found is not None else Sym(self.text(start, self.at))
            elif kind == "op" and value == "(":
                self.arguments()
                result = Sym(self.text(start, self.at))
            elif kind == "str" or kind == "op" and value == "{":
                if not isinstance(result, Sym):
                    return result
                self.operand()
                result = Sym(self.text(start, self.at))
            else:
                return result

    def arguments(self):
        values = []
        self.take("(")
        while not self.peek(")") and self.peek()[0] != "end":
            before = self.at
            values.append(self.expression())
            if not self.take(",") and not self.peek(")"):
                if self.at == before:
                    self.at += 1
        self.take(")")
        return values

    def table(self):
        table = Table(self.peek()[2])
        self.take("{")
        while not self.peek("}") and self.peek()[0] != "end":
            before = self.at
            kind, value, line = self.peek()
            following = self.tokens[self.at + 1]
            if kind == "name" and following[:2] == ("op", "="):
                self.at += 2
                table.named[value], table.lines[value] = self.expression(), line
            elif kind == "op" and value == "[":
                self.at += 1
                key = self.expression()
                self.take("]")
                self.take("=")
                table.named[key], table.lines[key] = self.expression(), line
            else:
                table.array.append(self.expression())
            if not self.take(",") and not self.take(";") and self.at == before:
                self.at += 1
        self.take("}")
        return table

    # -- statements, found anywhere in the file
    def scan(self):
        """All assignments as (name, value, line) and all calls, in source order.

        A name assigned a literal value is known to later expressions.
        """
        assignments, calls = [], []
        at, tokens = 0, self.tokens
        while tokens[at][0] != "end":
            if tokens[at][0] != "name" or at and tokens[at - 1][1] in (".", ":"):
                at += 1
                continue
            name, stop = tokens[at][1], at + 1
            while tokens[stop][1] in (".", ":") and tokens[stop + 1][0] == "name":
                name += tokens[stop][1] + tokens[stop + 1][1]
                stop += 2
            line = tokens[at][2]
            if tokens[stop][:2] == ("op", "=") and (at == 0 or tokens[at - 1][1] not in ("{", ",")):
                self.at = stop + 1
                value = self.expression()
                assignments.append((name, value, line))
                if not isinstance(value, Sym):
                    self.env[name] = value
                at = stop + 1
            elif tokens[stop][:2] == ("op", "(") and tokens[at - 1][1] != "function":
                self.at = stop
                calls.append(Call(name, self.arguments(), line, at))
                at = stop + 1
            else:
                at = stop
        return assignments, calls


def read(path, env=None):
    return Script(path.read_text(encoding="utf-8", errors="replace"), env)


def literal(value):
    """The value, or None when the script computes it."""
    return None if isinstance(value, Sym) else value
