# SPDX-License-Identifier: MIT-0
"""The board, which is only simulated: a light, a button, and a program that it
does line by line. This is what you replace with a device of your own."""

import collections
import struct
import zlib

WIDTH, HEIGHT = 160, 120
LIGHT, BUTTON = (45, 60), (115, 60)
COLOURS = {"green": (24, 92, 62), "blue": (28, 62, 122), "red": (128, 36, 42)}
BLINK = "light on\nwait 2\nlight off\nwait 2\nprint blinked\nagain\n"


class Mistake(Exception):
    """A line that the board does not know."""

    def __init__(self, line, text):
        super().__init__(line, text)
        self.line = line
        self.text = text


def read_program(text):
    """The lines of a program that do something: number, order and the rest."""
    program = []
    for number, line in enumerate(text.splitlines(), 1):
        order, _, rest = line.strip().partition(" ")
        if not order or order.startswith("#"):
            continue
        rest = rest.strip()
        is_known = {
            "light": rest in ("on", "off"),
            "wait": rest.isdecimal() and len(rest) < 7,
            "button": not rest,
            "print": True,
            "fail": True,
            "again": not rest,
        }
        if not is_known.get(order):
            raise Mistake(number, line.strip()[:80])
        program.append((number, order, rest))
    return program


class Board:
    """`printed` is called with what its program prints, and `ended` when that
    ends, with the reason when it failed."""

    def __init__(self, id, name, colour, printed, ended):
        self.id = id
        self.name = name
        self.colour = colour
        self.printed = printed
        self.ended = ended
        self.log = collections.deque(maxlen=200)
        self.file = None
        self.program = []
        self.runs = False
        self.light = False
        self.is_down = False
        self.debugger = None
        self.is_held = False
        self.start_again()

    def start_again(self):
        self.at = 0
        self.waited = 0
        self.is_new = True
        self.was_pressed = False

    def start(self, file, program, waits=False):
        """`waits`: it does nothing before a debugger lets it."""
        self.file, self.program = file, program
        self.log.clear()
        self.start_again()
        self.runs, self.is_held = True, waits

    def stop(self, why=None):
        if self.runs:
            self.runs = self.light = False
            self.ended(self, why)

    def press(self, is_down):
        self.is_down = is_down
        self.was_pressed |= is_down

    def line(self):
        return self.program[self.at][0] if self.at < len(self.program) else 0

    def step(self):
        """Does the next line, if there is one and nothing holds it."""
        if not self.runs or self.is_held:
            return
        if self.at == len(self.program):
            self.stop()
            return
        number, order, what = self.program[self.at]
        if self.debugger is not None:
            self.is_held = self.debugger.stops_at(number, self.is_new)
            self.is_new = False
            if self.is_held:
                return
        if order == "button" and not self.was_pressed:
            return
        if order == "wait" and self.waited < int(what):
            self.waited += 1
            return
        self.at, self.is_new, self.waited = self.at + 1, True, 0
        if order == "light":
            self.light = what == "on"
        elif order == "button":
            self.was_pressed = False
        elif order == "print":
            self.log.append(what)
            self.printed(self, what)
        elif order == "again":
            self.start_again()
        elif order == "fail":
            self.stop(what or "fail")

    def picture(self):
        """What a camera over the board sees: rows of red, green and blue."""
        pixels = bytearray(bytes(COLOURS[self.colour]) * (WIDTH * HEIGHT))
        light = (255, 226, 90) if self.light else (62, 60, 48)
        button = (150, 150, 155) if self.is_down else (222, 222, 226)
        for (x, y), radius, colour in ((LIGHT, 16, light), (BUTTON, 20, button)):
            for row in range(y - radius, y + radius + 1):
                half = int((radius**2 - (row - y) ** 2) ** 0.5)
                start = (row * WIDTH + x - half) * 3
                pixels[start : start + (2 * half + 1) * 3] = bytes(colour) * (2 * half + 1)
        return bytes(pixels)

    def touch(self, x, y, is_down):
        """A finger on that picture."""
        is_on_it = (x - BUTTON[0]) ** 2 + (y - BUTTON[1]) ** 2 <= 20**2
        self.press(is_down and is_on_it)


def png(pixels):
    """The picture as a PNG file."""

    def part(name, data):
        check = struct.pack(">I", zlib.crc32(name + data))
        return struct.pack(">I", len(data)) + name + data + check

    row = WIDTH * 3
    rows = b"".join(b"\0" + pixels[at : at + row] for at in range(0, len(pixels), row))
    head = struct.pack(">IIBBBBB", WIDTH, HEIGHT, 8, 2, 0, 0, 0)
    parts = part(b"IHDR", head) + part(b"IDAT", zlib.compress(rows)) + part(b"IEND", b"")
    return b"\x89PNG\r\n\x1a\n" + parts
