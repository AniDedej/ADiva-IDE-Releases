# SPDX-License-Identifier: MIT-0
"""The windows: what they show, and what happens when the user does something
in them. A window is a tree of parts, and ADiva draws it."""

from adiva import Pictures
from board import BLINK, COLOURS, HEIGHT, WIDTH, png, read_program


class Windows:
    # The window beside the editor: one board, its screen and its log.

    def board_window(self):
        board, text = self.shown, self.text
        new = {"id": "new-board", "label": text("new_board"), "icon": "plus"}
        if board is None:
            empty = {"icon": "cpu", "title": text("no_board"), "text": text("no_board.about")}
            return {"empty": {**empty, "button": new}}
        items = [{"id": b.id, "label": b.name, "checked": b is board} for b in self.boards]
        if board.runs:
            start = {"id": "stop", "label": text("stop"), "icon": "square"}
        else:
            start = {"id": "start", "label": text("start"), "icon": "play", "kind": "main"}
        if board.id in self.agents:
            start["disabled"] = text("agent_has_it")
        save = {"id": "save", "label": text("save_picture"), "icon": "camera", "kind": "icon"}
        button = {"id": "button", "label": text("button"), "icon": "circle-dot", "held": True}
        screen = {
            "id": "camera",
            "label": board.name,
            "size": [WIDTH, HEIGHT],
            "buttons": [button],
            "used_by": self.agents.get(board.id),
        }
        only = {"label": text("only_last"), "hint": text("only_last.hint")}
        return {
            "column": [
                {
                    "row": [
                        {"menu": {"id": "which", "label": board.name, "items": items}},
                        {"button": start},
                        {"button": save},
                    ]
                },
                {"screen": screen},
                {"log": {"id": "log", "only": only}},
            ]
        }

    def draw_screen(self):
        """Sends the picture when it has changed. ADiva takes the next one when
        it is ready for it."""
        if self.shown is None:
            return
        if self.pictures is None or self.pictures.number not in self.adiva.streams:
            self.pictures, self.picture = self.adiva.open_stream(Pictures), None
            stream = self.pictures.number
            self.adiva.tell("screen/open", view="board", id="camera", stream=stream)
        picture = self.shown.picture()
        if picture != self.picture:
            self.picture = picture
            self.pictures.show(WIDTH, HEIGHT, picture)

    def screen_input(self, done):
        touch = done["input"].get("touch")
        if touch is not None and self.shown is not None:
            self.shown.touch(touch["x"], touch["y"], touch["down"])

    # The group on the extension's page in Settings: all boards, and the tools.

    def boards_group(self):
        text, rows = self.text, []
        for board in self.boards:
            remove = {"id": "remove", "label": text("remove"), "icon": "trash", "kind": "icon"}
            if board.id in self.agents:
                remove["disabled"] = text("agent_has_it")
            state = [text("on"), "good"] if board.runs else [text("off"), "quiet"]
            row = {"id": board.id, "icon": "cpu", "title": board.name}
            row["detail"] = text(board.colour)
            rows.append({**row, "state": state, "buttons": [remove]})
        empty = {"text": {"text": text("no_board"), "style": "quiet"}}
        new = {"id": "new-board", "label": text("new_board"), "icon": "plus"}
        tools = {"title": text("tools"), "hint": text("tools.about")}
        return {
            "column": [
                {"list": {"id": "boards", "rows": rows, "empty": empty}},
                {"row": [{"button": new}]},
                {"group": {**tools, "children": self.tools_parts()}},
            ]
        }

    def ask_to_remove(self, board):
        def answered(answer, why):
            if answer and answer["yes"] and board in self.boards:
                self.take_back(board)
                board.stop()
                self.boards.remove(board)
                if self.shown is board:
                    self.shown = self.boards[0] if self.boards else None
                self.keep_boards()

        title, yes = self.text("remove_question", name=board.name), self.text("remove")
        question = {"title": title, "text": self.text("remove_question.about"), "yes": yes}
        self.adiva.ask("dialog/confirm", {**question, "danger": True}, answered)

    # The dialog. ADiva keeps what is typed, and sends it with the button.

    def new_board(self):
        text = self.text
        colours = [{"id": colour, "label": text(colour)} for colour in COLOURS]
        name = {"id": "name", "label": text("name"), "value": self.free_name()}
        colour = {"id": "colour", "label": text("colour"), "kind": {"choice": colours}}
        create = {"id": "create", "label": text("create"), "kind": "main"}
        return {
            "column": [
                {"field": name},
                {"field": {**colour, "value": "green"}},
                {"row": [{"button": create}]},
            ]
        }

    def open_dialog(self):
        self.show("board-form", self.new_board())
        self.adiva.tell("view/show", view="board-form")

    def create(self, fields):
        """What is wrong with a field, or nothing and there is a board more."""
        name = (fields.get("name") or "").strip()
        if not name:
            return {"name": self.text("needs_name")}
        if any(board.name == name for board in self.boards):
            return {"name": self.text("name_taken")}
        number = 1 + max((int(board.id[6:]) for board in self.boards), default=0)
        self.shown = self.make(f"board-{number}", name, fields.get("colour") or "green")
        self.boards.append(self.shown)
        self.keep_boards()
        self.adiva.tell("view/close", view="board-form")
        return {}

    # What the user does. It is answered at once; what takes longer goes on.

    def view_shown(self, shown):
        if shown["view"] == "boards" and shown["visible"]:
            self.find_tools()

    def view_event(self, event, reply):
        view, id, action = event["view"], event["id"], event["action"]
        errors = {}
        if id == "new-board":
            self.open_dialog()
        elif view == "board-form" and id == "create":
            errors = self.create(event.get("fields", {}))
        elif view == "boards":
            self.boards_event(id, event.get("row"))
        elif view == "board" and self.shown is not None:
            self.board_event(id, action, event.get("value"))
        reply(errors=errors)

    def boards_event(self, id, row):
        board = self.board(row)
        if id == "boards" and board is not None:
            self.ask_to_remove(board)
        elif id == "install":
            self.install_tools()
        elif id == "cancel":
            self.adiva.cancel(self.installing)

    def board_event(self, id, action, value):
        if id == "which":
            self.targets_choose({"id": value})
        elif id == "button":
            self.shown.press(action == "hold")
        elif id == "camera":
            self.targets_take_back({"id": self.shown.id})
        elif id == "start":
            file = self.settings["first_program"]
            self.start(self.shown, file, self.read(file) if file else read_program(BLINK))
        elif id == "stop":
            self.shown.stop()
        elif id == "save":
            self.save_picture()

    def save_picture(self):
        picture = png(self.shown.picture())

        def answered(answer, why):
            path = answer and answer.get("path")
            if not path:
                return
            try:
                with open(path, "wb") as file:
                    file.write(picture)
            except OSError as error:
                self.adiva.tell("notice/show", level="error", text=str(error))
                return
            show = {"id": "show", "label": self.text("show"), "does": {"show_in_folder": path}}
            copy = {"id": "copy", "label": self.text("copy"), "does": {"copy_picture": path}}
            text = self.text("saved")
            self.adiva.tell("notice/show", level="done", text=text, buttons=[show, copy])

        self.adiva.ask("file/save", {"name": self.shown.name + ".png"}, answered)
