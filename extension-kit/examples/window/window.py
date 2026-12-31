# SPDX-License-Identifier: MIT-0
"""A window with the log files of the project. ADiva starts this program and
speaks with it over stdin and stdout; nothing else may be printed there."""

import collections
import json
import os
import sys

VIEW = "files"
LOG = "lines"
MOST_FILES = 30
SKIPPED = {"node_modules", "target", "build"}
TEXTS = {
    "en": {"look": "Look again", "none": "No log files", "how": "They end in .log."},
    "fr": {
        "look": "Chercher de nouveau",
        "none": "Aucun fichier journal",
        "how": "Leur nom se termine par .log.",
    },
}


def read():
    """The next message, or None when ADiva has ended."""
    length = 0
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        line = line.strip()
        if not line:
            return json.loads(sys.stdin.buffer.read(length))
        name, _, value = line.partition(b":")
        if name.lower() == b"content-length":
            length = int(value)


def write(message):
    body = json.dumps({"jsonrpc": "2.0", **message}).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    sys.stdout.buffer.flush()


def tell(method, params):
    write({"method": method, "params": params})


class Window:
    def __init__(self, hello):
        self.texts = TEXTS.get(hello["language"], TEXTS["en"])
        self.settings = hello["settings"]
        self.root = None
        self.shown = None
        self.rev = 0

    def hear(self, method, params):
        """Something that ADiva tells, without an answer."""
        if method == "project/changed":
            self.root = params.get("root")
            self.shown = params["state"].get("file")
            self.look()
        elif method == "settings/changed":
            self.settings = params["settings"]
            self.fill()
        elif method == "language/changed":
            self.texts = TEXTS.get(params["language"], TEXTS["en"])
            self.look()
        elif method == "command/run" and params["id"] == "look":
            self.look()

    def press(self, button):
        """A click. What goes wrong is said in the window."""
        if button == "look":
            self.look()
            return
        self.shown = button
        self.fill()
        # Kept for this project, for the next start.
        scope = {"project": self.root}
        tell("state/set", {"scope": scope, "key": "file", "value": button})

    def look(self):
        """Draws the window: a button for each file, and the log."""
        files = self.files()
        look = {"id": "look", "label": self.texts["look"], "icon": "refresh-cw", "kind": "quiet"}
        if not files:
            empty = {"icon": "scroll-text", "title": self.texts["none"], "text": self.texts["how"]}
            tree = {"empty": {**empty, "button": look}}
        else:
            buttons = [{"button": {"id": file, "label": file}} for file in files]
            log = {"log": {"id": LOG, "levels": True}}
            tree = {"column": [{"row": buttons + [{"button": look}]}, log]}
        self.rev += 1
        tell("view/set", {"view": VIEW, "rev": self.rev, "tree": tree})
        if self.shown in files:
            self.fill()

    def files(self):
        found = []
        for folder, folders, names in os.walk(self.root or os.devnull):
            folders[:] = [f for f in sorted(folders) if f[0] != "." and f not in SKIPPED]
            for name in sorted(names):
                file = os.path.relpath(os.path.join(folder, name), self.root)
                # An id has at most 200 characters, all of which can be seen.
                if name.endswith(".log") and len(file) <= 200 and file.isprintable():
                    found.append(file)
            if len(found) >= MOST_FILES:
                break
        return found[:MOST_FILES]

    def fill(self):
        """Reads the end of the file that is shown."""
        if self.shown is None:
            return
        count = self.settings["lines"]
        with open(os.path.join(self.root, self.shown), errors="replace") as file:
            lines = collections.deque(file, maxlen=count)
        rows = [{"level": level(line), "text": line.rstrip()[:1000]} for line in lines]
        tell("log/clear", {"id": LOG})
        for start in range(0, len(rows), 500):
            tell("log/append", {"id": LOG, "rows": rows[start : start + 500]})


def level(line):
    for word, name in (("ERROR", "error"), ("WARN", "warning"), ("DEBUG", "debug")):
        if word in line:
            return name
    return "info"


def answer(window, method, params):
    """The answer to a request: its content, or why it was not done."""
    if method == "ping":
        return {"result": {}}
    if method == "view/event":
        try:
            window.press(params["id"])
        except OSError as error:
            return {"error": {"code": -32000, "message": str(error)}}
        return {"result": {}}
    return {"error": {"code": -32601, "message": "unknown: " + method}}


def main():
    hello = read()
    if hello is None:
        return
    window = Window(hello["params"])
    write({"id": hello["id"], "result": {"protocol": 1, "version": "0.1.0"}})
    while True:
        message = read()
        if message is None or message.get("method") == "shutdown":
            return
        method, params = message["method"], message.get("params", {})
        if "id" in message:
            write({"id": message["id"], **answer(window, method, params)})
            continue
        try:
            window.hear(method, params)
        except OSError as error:
            tell("output/write", {"text": str(error)})


if __name__ == "__main__":
    main()
