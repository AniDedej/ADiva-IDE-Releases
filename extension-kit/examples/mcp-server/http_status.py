# SPDX-License-Identifier: MIT-0
"""An MCP server with one tool, `lookup`. One JSON message a line."""

import json
import sys
from http import HTTPStatus

TOOL = {
    "name": "lookup",
    "description": "Says what an HTTP status code means.",
    "inputSchema": {
        "type": "object",
        "properties": {"code": {"type": "integer", "description": "For example 404"}},
        "required": ["code"],
    },
}


def call(arguments):
    try:
        status = HTTPStatus(arguments.get("code"))
    except ValueError:
        text, failed = "There is no such status code.", True
    else:
        text, failed = f"{status.value} {status.phrase}. {status.description}", False
    return {"content": [{"type": "text", "text": text}], "isError": failed}


def answer(method, params):
    if method == "initialize":
        return {
            "protocolVersion": "2025-06-18",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "http-status", "version": "0.1.0"},
        }
    if method == "ping":
        return {}
    if method == "tools/list":
        return {"tools": [TOOL]}
    if method == "tools/call" and params.get("name") == TOOL["name"]:
        return call(params.get("arguments") or {})
    return None


def main():
    for line in sys.stdin:
        message = json.loads(line)
        if "id" not in message:
            continue  # A notification: it wants no answer.
        result = answer(message.get("method"), message.get("params") or {})
        reply = {"jsonrpc": "2.0", "id": message["id"]}
        if result is None:
            reply["error"] = {"code": -32601, "message": "Method not found"}
        else:
            reply["result"] = result
        print(json.dumps(reply), flush=True)


main()
