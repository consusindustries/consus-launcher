"""A fake Consus gateway for the e2e harness. Loopback only, fake key only.

    python3 -I fake_gateway.py --port-file F --log F [--port 0] [--max-posts 40]
    python3 -I fake_gateway.py --print-models

Answers GET /v1/models, the OpenAI chat format (POST /v1/chat/completions,
streamed or not) and the Anthropic format (POST /v1/messages, streamed or
not). Every answer carries MARKER. When the request offers Cline's
`submit_and_exit` tool, the answer calls it with MARKER in its summary:
non-interactive Cline only ends a run on that call and otherwise repeats the
request without pause (VM notes, Cline 3.0.76).

Logs one JSON line per request: path, model, stream, tool names, and which
credential header was present (`x-api-key`, `authorization` and its scheme),
plus whether its value equals CONSUS_E2E_EXPECT_KEY. Never a header value,
never a body, so the log cannot hold the key.
"""

import argparse
import json
import os
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

MARKER = "CONSUS-E2E-REPLY-7f3a9c"
REPLY = f"{MARKER} Hello from the fake Consus gateway."

# What GET /v1/models returns, in the gateway's shape (models.rs, Detail).
MODELS = [
    {"id": "claude-opus-5-5:itar", "display_name": "Claude Opus 5.5", "owned_by": "anthropic",
     "context_window": 200000, "max_output_tokens": 32000, "input_modalities": ["text", "image"],
     "reasoning_efforts": ["low", "medium", "high"], "pricing": {"input": 5, "output": 25}},
    {"id": "claude-haiku-4-5:itar", "display_name": "Claude Haiku 4.5", "owned_by": "anthropic",
     "context_window": 200000, "max_output_tokens": 16000, "input_modalities": ["text"],
     "reasoning_efforts": [], "pricing": {"input": 1, "output": 5}},
    {"id": "gpt-5.4:itar", "display_name": "GPT-5.4", "owned_by": "openai",
     "context_window": 400000, "max_output_tokens": 64000, "input_modalities": ["text"],
     "reasoning_efforts": ["low", "medium", "high"], "pricing": {"input": 2, "output": 10}},
]


def models_body():
    return {"object": "list", "data": [dict(m, object="model", created=1700000000) for m in MODELS]}


class State:
    lock = threading.Lock()
    posts = 0
    log_path = None
    max_posts = 40
    expect_key = None


def log(entry):
    with State.lock, open(State.log_path, "a", encoding="utf-8") as f:
        f.write(json.dumps(entry) + "\n")


def auth_summary(headers):
    """Which credential headers came, never their values."""
    out = {}
    xk = headers.get("x-api-key")
    if xk is not None:
        out["x-api-key"] = {"matches": State.expect_key is not None and xk == State.expect_key}
    au = headers.get("authorization")
    if au is not None:
        scheme, _, rest = au.partition(" ")
        out["authorization"] = {"scheme": scheme, "matches": State.expect_key is not None and rest == State.expect_key}
    return out


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def _send(self, code, body, ctype="application/json"):
        b = body.encode() if isinstance(body, str) else body
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def _entry(self, **kw):
        e = {"t": round(time.time(), 3), "method": self.command, "path": self.path.split("?")[0],
             "auth": auth_summary(self.headers), "user_agent": self.headers.get("user-agent", "")}
        e.update(kw)
        return e

    def do_GET(self):
        path = self.path.split("?")[0].rstrip("/")
        log(self._entry())
        if path.endswith("/models"):
            return self._send(200, json.dumps(models_body()))
        self._send(404, '{"error":{"message":"not found","type":"invalid_request_error"}}')

    def do_DELETE(self):
        log(self._entry())
        self._send(204, b"")

    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(n)
        try:
            body = json.loads(raw)
        except ValueError:
            body = {}
        path = self.path.split("?")[0].rstrip("/")
        with State.lock:
            State.posts += 1
            k = State.posts
        tools = sorted(filter(None, (t.get("function", {}).get("name") or t.get("name") for t in body.get("tools") or [])))
        entry = self._entry(n=k, model=body.get("model"), stream=bool(body.get("stream")), tools=tools,
                            n_messages=len(body.get("messages") or []))
        if k > State.max_posts:
            entry["capped"] = True
            log(entry)
            return self._send(429, '{"error":{"message":"fake gateway request cap reached","type":"rate_limit_error"}}')
        log(entry)
        if path.endswith("/chat/completions"):
            return self.openai(body, k, tools)
        if path.endswith("/messages"):
            return self.anthropic(body, k)
        self._send(404, '{"error":{"message":"not found","type":"invalid_request_error"}}')

    def openai(self, body, k, tools):
        model = body.get("model", "x")
        call = None
        offered = {t.get("function", {}).get("name"): t for t in body.get("tools") or []}
        if "submit_and_exit" in offered:
            props = offered["submit_and_exit"]["function"].get("parameters", {}).get("properties", {})
            args = {a: (True if v.get("type") == "boolean" else REPLY) for a, v in props.items()}
            call = {"index": 0, "id": f"call_fake{k}", "type": "function",
                    "function": {"name": "submit_and_exit", "arguments": json.dumps(args)}}
        usage = {"prompt_tokens": 10, "completion_tokens": 8, "total_tokens": 18}
        cid = f"chatcmpl-fake{k}"
        finish = "tool_calls" if call else "stop"
        if not body.get("stream"):
            msg = {"role": "assistant", "content": REPLY}
            if call:
                msg["tool_calls"] = [{x: v for x, v in call.items() if x != "index"}]
            return self._send(200, json.dumps({"id": cid, "object": "chat.completion", "created": int(time.time()),
                                               "model": model, "choices": [{"index": 0, "message": msg, "finish_reason": finish}],
                                               "usage": usage}))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.send_header("Connection", "close")
        self.end_headers()
        base = {"id": cid, "object": "chat.completion.chunk", "created": int(time.time()), "model": model}

        def ev(o):
            self.wfile.write(("data: " + json.dumps(o) + "\n\n").encode())
            self.wfile.flush()

        ev({**base, "choices": [{"index": 0, "delta": {"role": "assistant", "content": ""}, "finish_reason": None}]})
        ev({**base, "choices": [{"index": 0, "delta": {"content": REPLY}, "finish_reason": None}]})
        if call:
            ev({**base, "choices": [{"index": 0, "delta": {"tool_calls": [call]}, "finish_reason": None}]})
        ev({**base, "choices": [{"index": 0, "delta": {}, "finish_reason": finish}]})
        ev({**base, "choices": [], "usage": usage})
        self.wfile.write(b"data: [DONE]\n\n")
        self.wfile.flush()
        self.close_connection = True

    def anthropic(self, body, k):
        model = body.get("model", "x")
        mid = f"msg_fake{k}"
        usage = {"input_tokens": 10, "output_tokens": 8}
        if not body.get("stream"):
            return self._send(200, json.dumps({"id": mid, "type": "message", "role": "assistant", "model": model,
                                               "content": [{"type": "text", "text": REPLY}],
                                               "stop_reason": "end_turn", "stop_sequence": None, "usage": usage}))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.send_header("Connection", "close")
        self.end_headers()

        def ev(name, o):
            self.wfile.write(f"event: {name}\ndata: {json.dumps(o)}\n\n".encode())
            self.wfile.flush()

        ev("message_start", {"type": "message_start", "message": {"id": mid, "type": "message", "role": "assistant",
                                                                  "model": model, "content": [], "stop_reason": None,
                                                                  "stop_sequence": None, "usage": {"input_tokens": 10, "output_tokens": 0}}})
        ev("content_block_start", {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})
        ev("content_block_delta", {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": REPLY}})
        ev("content_block_stop", {"type": "content_block_stop", "index": 0})
        ev("message_delta", {"type": "message_delta", "delta": {"stop_reason": "end_turn", "stop_sequence": None}, "usage": {"output_tokens": 8}})
        ev("message_stop", {"type": "message_stop"})
        self.close_connection = True

    def log_message(self, *a):
        pass


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--host", default="127.0.0.1")
    ap.add_argument("--port", type=int, default=0, help="0 picks a free port")
    ap.add_argument("--port-file")
    ap.add_argument("--log")
    ap.add_argument("--max-posts", type=int, default=40)
    ap.add_argument("--print-models", action="store_true")
    a = ap.parse_args()
    if a.print_models:
        print(json.dumps(models_body(), indent=2))
        return
    if a.host not in ("127.0.0.1", "::1", "localhost"):
        sys.exit("the fake gateway listens on loopback only")
    if not (a.port_file and a.log):
        sys.exit("--port-file and --log are required")
    State.log_path = a.log
    State.max_posts = a.max_posts
    State.expect_key = os.environ.get("CONSUS_E2E_EXPECT_KEY")
    srv = ThreadingHTTPServer((a.host, a.port), Handler)
    srv.daemon_threads = True
    tmp = a.port_file + ".tmp"
    with open(tmp, "w") as f:
        f.write(str(srv.server_address[1]))
    os.replace(tmp, a.port_file)
    srv.serve_forever()


if __name__ == "__main__":
    main()
