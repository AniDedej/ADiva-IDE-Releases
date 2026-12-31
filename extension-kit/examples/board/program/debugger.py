# SPDX-License-Identifier: MIT-0
"""What ADiva's debugger speaks with, at the other end of a stream: the Debug
Adapter Protocol, as far as a board needs it. A real board has a debugger of
its own, and the stream then only carries its bytes."""

import json
import os

THREAD = {"threadId": 1}


def place(file):
    """One name for a file, however it was written."""
    return os.path.normcase(os.path.realpath(file))


class Debugger:
    """`left` is called once when the debugger has gone, if it is given."""

    def __init__(self, stream, board, left=None):
        self.stream = stream
        self.board = board
        self.left = left
        self.unread = b""
        self.last = 0
        self.breakpoints = {}
        self.next_stop = None
        stream.heard = self.heard
        stream.over = self.leave
        board.debugger = self

    # What the board says.

    def stops_at(self, line, is_new):
        """Whether the program is held before it does this line. It asks again
        while it waits in a line, which is not new then: only Pause holds it."""
        if self.next_stop == "pause" or (is_new and self.next_stop):
            reason, self.next_stop = self.next_stop, None
        elif is_new and line in self.breakpoints.get(place(self.board.file), ()):
            reason = "breakpoint"
        else:
            return False
        self.say("stopped", reason=reason, **THREAD)
        return True

    def ended(self):
        self.say("terminated")
        self.leave()

    def leave(self):
        """What runs on the board goes on without it."""
        self.stream.close()
        if self.board.debugger is self:
            self.board.debugger = None
            self.board.is_held = False
            if self.left is not None:
                self.left()

    # What the debugger asks. Each request is a method of the same name.

    def heard(self, data):
        self.unread += data
        while b"\r\n\r\n" in self.unread:
            head, rest = self.unread.split(b"\r\n\r\n", 1)
            length = int(head.lower().split(b"content-length:")[1].split()[0])
            if len(rest) < length:
                return
            self.unread = rest[length:]
            self.answer(json.loads(rest[:length]))

    def answer(self, request):
        does = getattr(self, "on_" + request["command"], None)
        asked = request.get("arguments") or {}
        of = {"request_seq": request["seq"], "command": request["command"]}
        if does is None:
            self.send("response", **of, success=False, message="not known")
            return
        self.send("response", **of, success=True, body=does(asked))
        if request["command"] == "initialize":
            self.say("initialized")
        elif request["command"] == "disconnect":
            if asked.get("terminateDebuggee"):
                self.board.stop()
            self.leave()

    def send(self, kind, **content):
        self.last += 1
        body = json.dumps({"seq": self.last, "type": kind, **content}).encode()
        self.stream.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)

    def say(self, event, **body):
        self.send("event", event=event, body=body)

    def on_initialize(self, asked):
        return {"supportsConfigurationDoneRequest": True, "supportTerminateDebuggee": True}

    def on_launch(self, asked):
        return {}

    def on_attach(self, asked):
        return {}

    def on_setBreakpoints(self, asked):
        lines = [each["line"] for each in asked.get("breakpoints", [])]
        self.breakpoints[place(asked["source"]["path"])] = lines
        return {"breakpoints": [{"verified": True, "line": line} for line in lines]}

    def on_setExceptionBreakpoints(self, asked):
        return {}

    def on_configurationDone(self, asked):
        self.board.is_held = False
        return {}

    def on_threads(self, asked):
        return {"threads": [{"id": 1, "name": self.board.name}]}

    def on_stackTrace(self, asked):
        file = self.board.file
        source = {"name": os.path.basename(file), "path": file}
        frame = {"id": 1, "name": source["name"], "source": source, "column": 1}
        return {"stackFrames": [{**frame, "line": self.board.line()}], "totalFrames": 1}

    def on_scopes(self, asked):
        return {"scopes": [{"name": self.board.name, "variablesReference": 1, "expensive": False}]}

    def on_variables(self, asked):
        values = {"light": self.board.light, "button": self.board.is_down}
        shown = {name: "on" if value else "off" for name, value in values.items()}
        return {
            "variables": [
                {"name": name, "value": value, "variablesReference": 0}
                for name, value in shown.items()
            ]
        }

    def on_continue(self, asked):
        self.board.is_held = False
        return {"allThreadsContinued": True}

    def on_next(self, asked):
        self.next_stop, self.board.is_held = "step", False
        return {}

    on_stepIn = on_stepOut = on_next

    def on_pause(self, asked):
        self.next_stop = "pause"
        return {}

    def on_disconnect(self, asked):
        return {}
