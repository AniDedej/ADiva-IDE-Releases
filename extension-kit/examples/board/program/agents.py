# SPDX-License-Identifier: MIT-0
"""What agents do with boards: by the tool `board`, and by the guard, where a
program of theirs connects to the port of the board. One agent at a time has a
board, and the user can take it back."""

import base64
import os
import time

from adiva import Refused
from board import png
from debugger import Debugger

LOOKS = ("status", "screen", "log")
LONGEST_ORDER = 1000


class Agents:
    def boards_for(self, caller):
        """The one that the agent has, and those that are free. What runs on a
        board that no agent has is the user's, and no agent may end it."""
        mine = [board for board in self.boards if self.agents.get(board.id) == caller]
        free = [b for b in self.boards if b.id not in self.agents and not b.runs]
        return mine + free

    def board_for(self, caller):
        boards = self.boards_for(caller)
        if not boards:
            raise Refused(self.text("all_in_use"))
        return boards[0]

    def caller_ended(self, gone):
        """An agent has ended: what it had is free."""
        for board in self.boards:
            if self.agents.get(board.id) == gone["caller"]:
                self.give_back(board)
        caller = str(gone["caller"])
        self.may_press = {(who, board) for who, board in self.may_press if who != caller}

    def give_back(self, board):
        """The agent has the board no more, and what it started there ends."""
        del self.agents[board.id]
        board.stop()
        self.unheard.pop(board.id, None)

    # The tool. ADiva asks for a plan first, asks the user where that is
    # needed, and then has it done.

    def tool_plan(self, call, reply):
        given, board = call["input"], self.board_for(call["caller"])
        # Before an agent debugs, the input is a run configuration.
        action = "debug" if "adapter" in given else given["action"]
        if action in ("run", "debug"):
            self.read(self.file_of(given, call["folder"]))
        title = self.text("plan." + action, name=board.name, program=given.get("program"))
        ask = "always" if action == "erase" else "as_the_mode_says"
        on = {"key": board.id, "name": board.name}
        reply(title=title, looks=action in LOOKS, on=on, ask=ask)

    def file_of(self, given, folder):
        """The agent's file. This program has the user's rights and the agent
        may have fewer, so it reads nothing for it outside the agent's folder."""
        folder = os.path.realpath(folder)
        file = os.path.realpath(self.program_of(given, folder))
        if not file.startswith(os.path.join(folder, "")):
            raise Refused(self.text("outside"))
        return file

    def planned(self, call):
        """The board of the plan and no other, if the agent can still have it."""
        board = self.board(call["plan"]["on"]["key"])
        if board not in self.boards_for(call["caller"]):
            raise Refused(self.text("all_in_use"))
        return board

    def tool_call(self, call, reply):
        action, board = call["input"]["action"], self.planned(call)
        if action not in LOOKS:
            self.agents[board.id] = call["caller"]
        if action == "status":
            reply(text=f"{board.name} is {'running' if board.runs else 'off'}.")
        elif action == "screen":
            data = base64.b64encode(png(board.picture())).decode()
            light = "on" if board.light else "off"
            picture = {"media_type": "image/png", "data": data}
            reply(text=f"The light is {light}.", picture=picture)
        elif action == "log":
            if not board.runs:
                self.unheard.pop(board.id, None)
            reply(text="\n".join(board.log) or "The log is empty.")
        elif action == "run":
            self.run_for_agent(call, board, reply)
        elif action == "press":
            board.press(True)
            board.press(False)
            reply(text="Pressed.")
        elif action == "stop":
            self.give_back(board)
            reply(text=f"Stopped. {board.name} is given back.")
        elif action == "erase":
            board.stop()
            self.unheard.pop(board.id, None)
            board.log.clear()
            reply(text="Erased.")

    def run_for_agent(self, call, board, reply):
        """Answered when the program has ended, or when the time is up. The same
        call again goes on waiting. If the program ended in between, that call
        hears how, and does not start it anew."""
        file = self.file_of(call["input"], call["folder"])
        ended = self.unheard.pop(board.id, None)
        if ended is not None and board.file == file:
            reply(text=ended)
            return
        if not (board.runs and board.file == file):
            self.start(board, file, self.read(file))
        self.waiting.append((board, reply, time.monotonic() + call["wait_ms"] / 1000))

    def tell_agent(self, board, news):
        """Answers the calls that wait for this board. If none does, the next one
        hears it."""
        text = "\n".join([news, *board.log])
        replies = [reply for on, reply, _ in self.waiting if on is board]
        self.waiting = [call for call in self.waiting if call[0] is not board]
        for reply in replies:
            reply(text=text)
        if not replies and board.id in self.unheard:
            self.unheard[board.id] = text

    def answer_late(self):
        """Answers the calls whose time is up. With `goes_on`, ADiva tells the
        agent that the same call waits for the rest."""
        now = time.monotonic()
        for board, reply, until in self.waiting:
            if now >= until:
                self.unheard[board.id] = None
                reply(text="It still runs.", goes_on=True)
        self.waiting = [call for call in self.waiting if now < call[2]]

    def tool_debug(self, call, reply):
        """Starts a program that waits for the debugger at the other end of a
        stream. The program ends with the debugger."""
        board = self.planned(call)
        file = self.file_of(call["config"], call["folder"])
        self.agents[board.id] = call["caller"]
        self.start(board, file, self.read(file), waits=True)
        stream = self.adiva.open_stream()
        Debugger(stream, board, board.stop)
        reply(text=f"It waits on {board.name}.", stream=stream.number)

    # The guard.

    def guard_connection(self, guarded, reply):
        Connection(self, guarded["caller"], self.adiva.streams[guarded["stream"]])
        reply()


class Connection:
    """A program of an agent that connected to the board's port. Each line is an
    order. It may look; before it presses the button the user is asked, once for
    each agent and board; for all else there is the tool."""

    def __init__(self, extension, caller, stream):
        self.extension = extension
        self.caller = caller
        self.stream = stream
        self.unread = b""
        self.question = None
        self.is_asking = False
        self.is_over = False
        stream.heard = self.heard
        stream.over = self.over

    def heard(self, data):
        self.unread += data
        self.go_on()

    def over(self):
        """Nothing more comes. It is closed when all was answered."""
        self.is_over = True
        self.go_on()

    def go_on(self):
        """Obeys one line after the other. While the user is asked, they wait."""
        while not self.is_asking and b"\n" in self.unread:
            line, _, self.unread = self.unread.partition(b"\n")
            try:
                self.obey(line.decode(errors="replace").strip())
            except Refused as why:
                self.say(f"refused: {why}")
        if len(self.unread) > LONGEST_ORDER or (self.is_over and not self.is_asking):
            self.stream.close()
        if self.is_asking and not self.stream.is_open():
            self.extension.adiva.cancel(self.question)

    def say(self, text):
        self.stream.write(text.encode() + b"\n")

    def obey(self, order):
        board = self.extension.board_for(self.caller)
        if order == "status":
            self.say("running" if board.runs else "off")
        elif order == "log":
            self.say("\n".join(board.log))
        elif order != "press":
            self.say("refused: use the tool board")
        elif (str(self.caller), board) in self.extension.may_press:
            self.press(board)
        else:
            self.ask_to_press(board)

    def press(self, board):
        self.extension.agents[board.id] = self.caller
        board.press(True)
        board.press(False)
        self.say("pressed")

    def ask_to_press(self, board):
        def answered(answer, why):
            self.is_asking = False
            if not self.stream.is_open():
                # Who asked has gone, and must not get the board now.
                return
            if not answer or not answer["yes"]:
                self.say("refused by the user")
            elif board not in self.extension.boards_for(self.caller):
                self.say("refused: the board is in use now")
            else:
                self.extension.may_press.add((str(self.caller), board))
                self.press(board)
            self.go_on()

        self.is_asking = True
        text = self.extension.text
        title = text("may_press", name=board.name)
        question = {"caller": self.caller, "title": title, "text": text("may_press.about")}
        self.question = self.extension.adiva.ask("caller/ask", question, answered)
