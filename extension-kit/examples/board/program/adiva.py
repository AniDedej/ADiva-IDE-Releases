# SPDX-License-Identifier: MIT-0
"""Speaks with ADiva over stdin and stdout, as the wiki's page Protocol says.
Nothing in this file is about boards: copy it into an extension of your own.

A second thread only reads what comes. All else happens on the first one, so
nothing here needs a lock."""

import json
import queue
import sys
import threading

PIECE = 64 * 1024
CREDIT = 256 * 1024
UNKNOWN = -32601
FAILED = -32000


class Refused(Exception):
    """Why something is not done, in words for the user."""


class Adiva:
    def __init__(self):
        self.packets = queue.Queue()
        self.asked = {}
        self.streams = {}
        self.last_question = 0
        # A program's streams have odd numbers, ADiva's even ones.
        self.last_stream = -1
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        source = open(0, "rb", closefd=False)
        length, stream = 0, None
        for line in iter(source.readline, b""):
            name, _, value = line.strip().partition(b":")
            if name.lower() == b"content-length":
                length = int(value)
            elif name.lower() == b"stream":
                stream = int(value)
            elif not name:
                self.packets.put((stream, source.read(length)))
                length, stream = 0, None
        self.packets.put(None)

    def next(self, seconds=None):
        """The next message for the extension. None when there was none in this
        time, or one that is done with here. EOFError once ADiva has ended."""
        try:
            packet = self.packets.get(timeout=seconds)
        except queue.Empty:
            return None
        if packet is None:
            raise EOFError
        number, body = packet
        if number is not None:
            if number in self.streams:
                self.streams[number].arrived(body)
            return None
        message = json.loads(body)
        method, params = message.get("method"), message.get("params", {})
        if method is None:
            then = self.asked.pop(message["id"], None)
            if then is not None:
                then(message.get("result"), (message.get("error") or {}).get("message"))
        elif method == "stream/open":
            self.streams[params["stream"]] = Stream(self, params["stream"])
        elif method in ("stream/credit", "stream/close"):
            stream = self.streams.get(params["stream"])
            if stream is not None and method == "stream/credit":
                stream.may_send(params["bytes"])
            elif stream is not None:
                stream.ended(params.get("end", "both"))
        else:
            return message
        return None

    def write(self, body, stream=None):
        head = b"Content-Length: %d\r\n" % len(body)
        if stream is not None:
            head += b"Stream: %d\r\n" % stream
        sys.stdout.buffer.write(head + b"\r\n" + body)
        sys.stdout.buffer.flush()

    def send(self, **message):
        self.write(json.dumps({"jsonrpc": "2.0", **message}).encode())

    def tell(self, method, **params):
        """Says something that ADiva does not answer."""
        self.send(method=method, params=params)

    def ask(self, method, params, then):
        """Asks ADiva something and goes on. `then` is called with the answer,
        or with None and why there is none."""
        self.last_question += 1
        self.asked[self.last_question] = then
        self.send(id=self.last_question, method=method, params=params)
        return self.last_question

    def cancel(self, question):
        """The answer to this question is not needed any more."""
        self.tell("$/cancel", id=question)

    def open_stream(self, kind=None):
        self.last_stream += 2
        stream = (kind or Stream)(self, self.last_stream)
        self.streams[stream.number] = stream
        self.tell("stream/open", stream=stream.number, pictures=isinstance(stream, Pictures))
        return stream


class Reply:
    """The answer to a request of ADiva's: given once, now or later."""

    def __init__(self, adiva, request):
        self.adiva = adiva
        self.request = request

    def __call__(self, **result):
        self.adiva.send(id=self.request, result=result)

    def refuse(self, why, code=FAILED):
        self.adiva.send(id=self.request, error={"code": code, "message": why})


class Stream:
    """Bytes that go beside the messages. Set `heard` to what is called with
    those that come, and `over` to what is called when no more do: it is closed
    then, if you leave that as it is."""

    def __init__(self, adiva, number):
        self.adiva = adiva
        self.number = number
        self.credit = CREDIT
        self.unsent = b""
        # Whether ADiva still takes what is sent.
        self.is_read = True
        self.is_closing = False
        self.heard = lambda data: None
        self.over = self.close

    def arrived(self, data):
        self.adiva.tell("stream/credit", stream=self.number, bytes=len(data))
        self.heard(data)

    def is_open(self):
        """Whether something can still be sent."""
        return self.is_read and self.number in self.adiva.streams

    def write(self, data):
        if self.is_open():
            self.unsent += data
            self.go_on()

    def may_send(self, count):
        self.credit += count
        self.go_on()

    def go_on(self):
        while self.unsent and self.credit:
            piece = self.unsent[: min(self.credit, PIECE)]
            self.unsent = self.unsent[len(piece) :]
            self.credit -= len(piece)
            self.adiva.write(piece, self.number)
        if self.is_closing and not self.unsent and self.adiva.streams.pop(self.number, None):
            self.adiva.tell("stream/close", stream=self.number)

    def close(self):
        """Ends it once all was sent."""
        self.is_closing = True
        self.go_on()

    def ended(self, end):
        """ADiva sends no more (`writing`), takes no more (`reading`), or both."""
        if end != "writing":
            self.unsent, self.is_read = b"", False
        if end == "both":
            self.adiva.streams.pop(self.number, None)
        if end != "reading":
            self.over()
        self.go_on()


class Pictures(Stream):
    """The pictures of a screen. ADiva asks for one at a time, so what is shown
    meanwhile is left out: only the newest counts."""

    def __init__(self, adiva, number):
        super().__init__(adiva, number)
        self.credit = 0
        self.newest = None

    def show(self, width, height, pixels):
        """`pixels` has three bytes for each: red, green and blue."""
        self.newest = (width, height, pixels)
        self.go_on()

    def go_on(self):
        if self.newest and self.credit:
            (width, height, self.unsent), self.newest = self.newest, None
            size = {"width": width, "height": height, "bytes": len(self.unsent)}
            self.adiva.tell("screen/frame", stream=self.number, format="rgb8", **size)
            super().go_on()
            self.credit = 0

    def ended(self, end):
        """ADiva shows this screen no more. For the next time open a new one."""
        self.adiva.streams.pop(self.number, None)
