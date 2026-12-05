"""The scrubs the recorders apply to fixtures (tools/xtask/src/record, 2026-12-04), for the GitHub
mirror to apply to every version of every fixture in history, and the check that refuses one still
holding the user's own data. Only the spans a scrub changes are edited; every other byte of a file
stays as recorded, so a file already clean comes out unchanged.

- Codex (fixtures/codex-*): each "approved_command_prefixes":[...] becomes [], and the approved
  commands Codex writes into its permissions instructions become "- (not recorded)".
- agy (fixtures/agy-*): each "sessions":[...] list keeps only the sandbox folder's sessions.
"""
import json
import re

APPROVED = "The following prefix rules have already been approved: "
SANDBOX = "e:/development/hive-agy-sandbox"
ALLOWED_EMAILS = {"user@example.com", "noreply@anthropic.com"}
EMAIL = re.compile(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}")
BACKSLASH = chr(92)


class Leak(Exception):
    pass


def _end_of_value(s, i):
    """Index just past the JSON array or object that starts at s[i]."""
    depth, in_str, esc = 0, False, False
    for j in range(i, len(s)):
        c = s[j]
        if in_str:
            if esc:
                esc = False
            elif c == BACKSLASH:
                esc = True
            elif c == '"':
                in_str = False
        elif c == '"':
            in_str = True
        elif c in "[{":
            depth += 1
        elif c in "]}":
            depth -= 1
            if depth == 0:
                return j + 1
    raise ValueError("an unbalanced JSON value")


def _arrays(line, key):
    """(start, end) of each `"key":[...]` array in a JSON line."""
    marker = '"' + key + '":['
    pos = 0
    while True:
        i = line.find(marker, pos)
        if i < 0:
            return
        start = i + len(marker) - 1
        end = _end_of_value(line, start)
        yield start, end
        pos = end


def _replace_arrays(line, key, fn):
    out, pos = [], 0
    for start, end in _arrays(line, key):
        out.append(line[pos:start])
        out.append(fn(line[start:end]))
        pos = end
    out.append(line[pos:])
    return "".join(out)


def _plain(path):
    return path.replace(BACKSLASH, "/").strip("/").lower()


def _in_sandbox(session):
    return isinstance(session, dict) and _plain(str(session.get("cwd", ""))) == SANDBOX


def _sandbox_sessions(arr):
    items = json.loads(arr)
    if all(_in_sandbox(x) for x in items):
        return arr
    kept, j = [], 1
    while j < len(arr) - 1:
        if arr[j] == "{":
            e = _end_of_value(arr, j)
            if _in_sandbox(json.loads(arr[j:e])):
                kept.append(arr[j:e])
            j = e
        else:
            j += 1
    return "[" + ",".join(kept) + "]"


def without_approved_list(s):
    """The recorder's without_approved_list: the approved commands taken out of `s`."""
    i = s.find(APPROVED)
    if i < 0:
        return s
    at = i + len(APPROVED)
    rest = s[at:]
    end = 0
    for line in rest.splitlines(keepends=True):
        t = line.rstrip()
        if t.startswith("- [") or t == "[Some commands were truncated]":
            end += len(line)
        else:
            break
    return s[:at] + "- (not recorded)\n" + rest[end:]


def _strings(x):
    if isinstance(x, str):
        yield x
    elif isinstance(x, dict):
        for v in x.values():
            yield from _strings(v)
    elif isinstance(x, list):
        for v in x:
            yield from _strings(v)


def _codex_line(line):
    line = _replace_arrays(line, "approved_command_prefixes", lambda a: "[]")
    if APPROVED in line:
        # Every copy of each string goes, a text carried in two fields included (7b.46 review
        # finding 6); one not found as encoded is left, and leaks_in refuses it.
        for s in set(_strings(json.loads(line))):
            if APPROVED in s:
                old = json.dumps(s, ensure_ascii=False)
                line = line.replace(old, json.dumps(without_approved_list(s), ensure_ascii=False))
    return line


def _agy_line(line):
    return _replace_arrays(line, "sessions", _sandbox_sessions)


def leaks_in(text):
    """What in `text` is the user's own: an approved command, a session outside the sandbox, an
    email address but the recorders' placeholders."""
    found = []
    for line in text.split("\n"):
        for start, end in _arrays(line, "approved_command_prefixes"):
            if line[start:end] != "[]":
                found.append("approved commands")
        if APPROVED + "- [" in line:
            found.append("the approved-commands text")
        for start, end in _arrays(line, "sessions"):
            try:
                items = json.loads(line[start:end])
            except ValueError:
                continue
            if any(isinstance(x, dict) and "cwd" in x and not _in_sandbox(x) for x in items):
                found.append("a session outside the sandbox")
    found += sorted({"email " + m for m in EMAIL.findall(text) if m not in ALLOWED_EMAILS})
    return found


def scrub(path, data):
    """The scrubbed contents of the fixture at `path` (repo-relative bytes or str); raises Leak when
    something of the user's survives. A file that is not text JSON is checked, not changed."""
    path = path.decode() if isinstance(path, bytes) else path
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        return data
    if path.startswith("fixtures/codex-"):
        text = "\n".join(_codex_line(l) for l in text.split("\n"))
    elif path.startswith("fixtures/agy-"):
        text = "\n".join(_agy_line(l) for l in text.split("\n"))
    leaks = leaks_in(text)
    if leaks:
        raise Leak(f"{path}: {', '.join(sorted(set(leaks)))}")
    out = text.encode("utf-8")
    return data if out == data else out
