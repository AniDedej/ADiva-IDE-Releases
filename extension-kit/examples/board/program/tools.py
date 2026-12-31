# SPDX-License-Identifier: MIT-0
"""The download. The manifest says where the tools come from and what their
checksum is; ADiva downloads and checks them when the program asks for it."""

TOOLS = "board-tools"


class Tools:
    def tools_parts(self):
        """Their part of the group in Settings."""
        text, tools = self.text, self.tools
        if self.installing:
            cancel = {"id": "cancel", "label": text("cancel")}
            return [{"steps": [self.step]}, {"row": [{"button": cancel}]}]
        if tools.get("installed"):
            here = text("tools_here", version=tools["installed"][0]["version"])
            show = {"id": "show", "label": text("show"), "does": {"show_toolchain": TOOLS}}
            return [{"row": [{"text": {"text": here, "style": "good"}}, {"button": show}]}]
        if tools.get("detected"):
            found = text("tools_found", folder=tools["detected"][0]["dir"])
            return [{"text": {"text": found}}]
        if tools.get("offered"):
            size = tools["offered"]["size"] // 1024
            install = {"id": "install", "label": text("install", size=size), "icon": "download"}
            return [{"row": [{"button": install}]}]
        return [{"text": {"text": text("tools_none"), "style": "quiet"}}]

    def find_tools(self):
        def found(answer, why):
            self.tools = answer or {}

        self.adiva.ask("toolchain/find", {"id": TOOLS}, found)

    def install_tools(self):
        def installed(answer, why):
            self.installing = None
            if answer:
                self.adiva.tell("notice/show", level="done", text=self.text("tools_ready"))
            else:
                self.adiva.tell("output/write", text=why)
            self.find_tools()

        self.step = {"title": self.text("tools"), "state": "running"}
        self.installing = self.adiva.ask("toolchain/install", {"id": TOOLS}, installed)

    def toolchain_progress(self, progress):
        # A new one: what was shown before is compared with what is now.
        news = {"detail": progress["doing"], "percent": progress.get("percent")}
        self.step = {**self.step, **news}

    def toolchain_changed(self, changed):
        self.find_tools()

    def use_tools(self):
        """While a board runs, ADiva does not take the tools out."""
        busy = next((board.name for board in self.boards if board.runs), None)
        why = busy and self.text("tools_in_use", name=busy)
        self.tell_new("toolchain/in_use", id=TOOLS, why=why)
