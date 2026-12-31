# SPDX-License-Identifier: MIT-0
"""Run and Debug. ADiva keeps the run configurations and has the debugger; the
program says what can be run on, starts what is run, and says when it is over."""

import os

from adiva import Refused
from debugger import Debugger


class Runs:
    # What can be run on: the chooser beside the run button.

    def draw_targets(self):
        targets = []
        for board in self.boards:
            target = {"id": board.id, "name": board.name, "icon": "cpu"}
            target["detail"] = self.text("on" if board.runs else "off")
            targets.append({**target, "used_by": self.agents.get(board.id)})
        new = {"id": "new-board", "label": self.text("new_board"), "icon": "plus"}
        self.tell_new("targets/set", targets=targets, extra=[new])

    def targets_choose(self, target):
        self.shown = self.board(target["id"]) or self.shown

    def targets_take_back(self, target):
        board = self.board(target["id"])
        if board is not None:
            self.take_back(board)

    def take_back(self, board):
        """The board is the user's now, with what runs on it. What the agent has
        going there ends: a call that waits, and a debugger with its program."""
        if self.agents.pop(board.id, None) is not None:
            self.tell_agent(board, "The user took the board back.")
            self.unheard.pop(board.id, None)
            if board.debugger is not None:
                board.debugger.leave()

    # A run.

    def run_prepare(self, asked, reply):
        """Before ADiva builds: is there a board, and something to run on it?
        Without a choice it is the board in the window."""
        board, config = self.board(asked.get("target")) or self.shown, asked["config"]

        def refuse(why, offer=None):
            reply(refused={"text": str(why), "offers": [offer] if offer else []})

        def answered(answer, why):
            if answer and answer["yes"]:
                self.take_back(board)
                reply(ready={"config": config, "target": board.id})
            else:
                refuse(self.text("kept", name=board.name))

        if board is None:
            refuse(self.text("choose_board"), {"id": "new-board", "label": self.text("new_board")})
            return
        if config.get("request") != "attach":
            try:
                file = self.program_of(config, asked["folder"])
            except Refused as why:
                name = config.get("name")
                does = {"open_configuration": name}
                refuse(why, {"id": "open", "label": name, "does": does} if name else None)
                return
            try:
                self.read(file)
            except Refused as why:
                offer = {"id": "open", "label": os.path.basename(file), "does": {"open_file": file}}
                refuse(why, offer if os.path.isfile(file) else None)
                return
        if board.id in self.agents:
            title, yes = self.text("take_it", name=board.name), self.text("take")
            question = {"title": title, "text": self.text("take_it.about"), "yes": yes}
            self.adiva.ask("dialog/confirm", question, answered)
        else:
            answered({"yes": True}, None)

    def program_of(self, config, folder):
        """It may be anything: people write configurations by hand, and agents
        write what they like."""
        program = config.get("program")
        if not isinstance(program, str) or not program or "\0" in program:
            raise Refused(self.text("no_program"))
        return os.path.join(folder, program)

    def run_start(self, run):
        board, config, number = self.board(run.get("target")), run["config"], run["run"]
        try:
            if board is None:
                raise Refused(self.text("choose_board"))
            if config.get("request") == "attach":
                if not board.runs or board.debugger is not None:
                    raise Refused(self.text("nothing_runs", name=board.name))
                self.attached[number] = self.debug(board, number, lambda: self.detached(number))
                return
            file = self.program_of(config, run["folder"])
            program = self.read(file)
        except Refused as why:
            self.adiva.tell("run/ended", run=number, text=str(why))
            return
        waits = run["mode"] == "debug"
        self.take_back(board)
        self.start(board, file, program, waits)
        self.shown = board
        self.runs[board.id] = number
        self.adiva.tell("run/state", run=number, text=self.text("runs_on", name=board.name))
        self.adiva.tell("view/show", view="board")
        if waits:
            self.debug(board, number)

    def run_stop(self, stop):
        """What only got a debugger goes on without it. A program that ADiva
        started ends, or is left to itself."""
        number = stop["run"]
        if number in self.attached:
            self.attached[number].leave()
            return
        for board in self.boards:
            if self.runs.get(board.id) != number:
                continue
            if stop["end"] or board.is_held:
                board.stop()
            else:
                self.end_run(board)

    def end_run(self, board, why=None):
        number = self.runs.pop(board.id, None)
        if number is not None:
            self.adiva.tell("run/ended", run=number, text=why)
        return number is not None

    def run_left(self, left):
        """This program ended during a run and was started again. The boards
        are only in its memory, so the run is over too."""
        self.adiva.tell("run/ended", run=left["start"]["run"])

    # The debugger.

    def to_debug(self):
        """The board whose run could get a debugger."""
        board = self.shown
        can = board is not None and board.id in self.runs and board.debugger is None
        return board if can else None

    def debug(self, board, run, left=None):
        """Gives ADiva's debugger the way to what runs on the board."""
        stream, waits = self.adiva.open_stream(), board.is_held
        debugger = Debugger(stream, board, left)

        def connected(session, why):
            if session is None:
                self.adiva.tell("output/write", text=why)
                debugger.leave()
                if waits:
                    board.stop()

        asked = {"run": run, "stream": stream.number, "starts_waiting": waits}
        self.adiva.ask("debug/connect", asked, connected)
        return debugger

    def detached(self, run):
        """The debugger of a run that only attached one has gone."""
        if self.attached.pop(run, None) is not None:
            self.adiva.tell("run/ended", run=run)
