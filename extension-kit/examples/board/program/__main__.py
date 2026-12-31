# SPDX-License-Identifier: MIT-0
"""The program of the extension. Python starts here.

What ADiva says is a message with a name, and `Extension` has a method for each
that it wants to hear: `run/start` calls `run_start`. A message that ADiva waits
for an answer to brings a second argument, `reply`."""

import os
import time
import tomllib

from adiva import UNKNOWN, Adiva, Refused, Reply
from agents import Agents
from board import Board, Mistake, read_program
from runs import Runs
from tools import Tools
from windows import Windows

FOLDER = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FIRST = {"id": "board-1", "name": "Board 1", "colour": "green"}


def read_texts(language):
    """English, and over it what there is in the user's language."""
    texts = {}
    for name in ("en", language):
        file = os.path.join(FOLDER, "locales", name + ".toml")
        if os.path.exists(file):
            with open(file, "rb") as source:
                texts.update(tomllib.load(source))
    return texts


class Extension(Windows, Runs, Tools, Agents):
    def __init__(self, adiva, hello):
        self.adiva = adiva
        self.texts = read_texts(hello["language"])
        self.settings = hello["settings"]
        self.boards = [self.make(**kept) for kept in hello["state"].get("boards", [FIRST])]
        self.shown = self.boards[0] if self.boards else None
        self.next_step = 0
        self.starts = 0
        # What was said last, so that only what is new is said.
        self.said = {}
        self.rev = 0
        self.pictures = None
        # The user's runs and the agents, each by the id of the board they have.
        self.runs = {}
        self.agents = {}
        # The debuggers of the runs that only attach one, by the run.
        self.attached = {}
        # The agents that may press the button, each with its board.
        self.may_press = set()
        # The calls of agents that wait for the end of a program. By the board, what
        # an agent has not heard yet of the end of its own: None while that goes on.
        self.waiting = []
        self.unheard = {}
        self.tools = {}
        self.installing = None

    def text(self, key, **values):
        return self.texts[key].format(**values)

    # The boards.

    def make(self, id, name, colour):
        return Board(id, name, colour, self.printed, self.ended)

    def board(self, id):
        return next((board for board in self.boards if board.id == id), None)

    def free_name(self):
        names = {board.name for board in self.boards}
        return next(name for n in range(1, 1000) if (name := f"Board {n}") not in names)

    def keep_boards(self):
        """ADiva has them ready at the next start."""
        kept = [{"id": b.id, "name": b.name, "colour": b.colour} for b in self.boards]
        self.adiva.tell("state/set", scope="computer", key="boards", value=kept)

    def read(self, file):
        """A program for a board, or why it cannot be one."""
        # Opening something else, such as a pipe, could wait for ever.
        if not os.path.isfile(file):
            raise Refused(self.text("cannot_read", file=file, why=self.text("no_file")))
        try:
            with open(file, encoding="utf-8") as source:
                return read_program(source.read())
        except (OSError, UnicodeDecodeError) as error:
            why = getattr(error, "strerror", None) or str(error)
            raise Refused(self.text("cannot_read", file=file, why=why)) from error
        except Mistake as error:
            name = os.path.basename(file)
            text = self.text("mistake", file=name, line=error.line, text=error.text)
            raise Refused(text) from error

    def start(self, board, file, program, waits=False):
        board.stop()
        self.unheard.pop(board.id, None)
        board.start(file, program, waits)
        self.starts += 1
        # The switch "Last run" of the log leaves in the rows of this group.
        self.adiva.tell("log/mark", id="log", groups=[str(self.starts)])
        self.use_tools()

    def printed(self, board, text):
        row = {"text": text, "tag": board.name, "group": str(self.starts)}
        self.adiva.tell("log/append", id="log", rows=[row])

    def ended(self, board, why):
        """A program is over: by itself, by Stop, or because it failed."""
        why = why and self.text("failed", name=board.name, why=why)
        if board.debugger is not None:
            board.debugger.ended()
        self.tell_agent(board, why or "It has ended.")
        if not self.end_run(board, why) and why and board.id not in self.agents:
            show = {"id": "show", "label": self.text("show"), "does": {"show_view": "board"}}
            self.adiva.tell("notice/show", level="error", text=why, buttons=[show])
        self.use_tools()

    def tick(self):
        """Lets the boards go on, shows what has changed, and says in how many
        seconds it is to be called again: None when nothing goes on."""
        now = time.monotonic()
        if now >= self.next_step:
            self.next_step = now + self.settings["step_ms"] / 1000
            for board in self.boards:
                board.step()
        self.answer_late()
        self.draw()
        times = [until for _, _, until in self.waiting]
        if any(board.runs for board in self.boards):
            times.append(self.next_step)
        return max(0, min(times) - time.monotonic()) if times else None

    # What is shown.

    def draw(self):
        self.show("board", self.board_window())
        self.show("boards", self.boards_group())
        self.draw_screen()
        self.draw_targets()
        # `state:runs` and `state:can_attach` in the manifest.
        runs = self.shown is not None and self.shown.runs
        self.tell_new("conditions/set", name="runs", on=runs)
        self.tell_new("conditions/set", name="can_attach", on=self.to_debug() is not None)

    def show(self, view, tree):
        if self.said.get(view) != tree:
            self.said[view] = tree
            self.rev += 1
            self.adiva.tell("view/set", view=view, rev=self.rev, tree=tree)

    def tell_new(self, method, **params):
        about = (method, params.get("name"))
        if self.said.get(about) != params:
            self.said[about] = params
            self.adiva.tell(method, **params)

    # What ADiva says to all of the program.

    def settings_changed(self, new):
        self.settings = new["settings"]

    def language_changed(self, new):
        self.texts = read_texts(new["language"])

    def settings_check(self, setting, reply):
        """`first_program` has `check` in the manifest: is it a program?"""
        try:
            if setting["value"]:
                self.read(setting["value"])
            reply(when_empty=self.text("blink"))
        except Refused as why:
            reply(error=str(why))

    def command_run(self, command):
        if command["id"] == "new-board":
            self.open_dialog()
        elif command["id"] == "press" and self.shown is not None:
            self.shown.press(True)
            self.shown.press(False)
        elif command["id"] == "attach-debugger":
            board = self.to_debug()
            if board is not None:
                self.debug(board, self.runs[board.id])


def take(adiva, extension, message):
    """Has a message done. What the extension has no method for is passed over,
    or refused where ADiva waits for an answer."""
    does = getattr(extension, message["method"].replace("/", "_"), None)
    params = message.get("params", {})
    if "id" not in message:
        if does is not None:
            does(params)
        return
    reply = Reply(adiva, message["id"])
    if message["method"] == "ping":
        reply()
    elif does is None:
        reply.refuse("unknown: " + message["method"], UNKNOWN)
    else:
        try:
            does(params, reply)
        except Refused as why:
            reply.refuse(str(why))


def main():
    adiva = Adiva()
    hello = adiva.next()
    extension = Extension(adiva, hello["params"])
    Reply(adiva, hello["id"])(protocol=1, version="0.1.0")
    message = None
    while message is None or message["method"] != "shutdown":
        if message is not None:
            take(adiva, extension, message)
        message = adiva.next(extension.tick())


if __name__ == "__main__":
    try:
        main()
    except EOFError:
        pass
