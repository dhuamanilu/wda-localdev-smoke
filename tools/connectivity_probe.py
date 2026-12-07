"""Serve a short-lived connectivity probe on loopback for an HTTPS ingress."""

import argparse
import json
import secrets
import time
from functools import partial
from http.server import BaseHTTPRequestHandler, HTTPServer

PROBE_PATH = "/probe"


class ProbeHandler(BaseHTTPRequestHandler):
    timeout = 3

    def __init__(self, *args, payload: bytes):
        self.payload = payload
        super().__init__(*args)

    def log_message(self, format, *args):
        pass

    def respond(self, status: int, body: bytes = b""):
        self.send_response_only(status)
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if body:
            self.wfile.write(body)

    def do_GET(self):
        if self.path == PROBE_PATH:
            self.respond(200, self.payload)
        else:
            self.respond(404)

    def do_POST(self):
        self.respond(405)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=0, help="loopback port, 0 picks a free port")
    parser.add_argument("--seconds", type=int, default=600, help="probe lifetime in seconds")
    args = parser.parse_args()
    if not 0 <= args.port <= 65535:
        parser.error("--port must be between 0 and 65535")
    if args.seconds < 1:
        parser.error("--seconds must be positive")

    probe = {"service": "radar-iphone-probe", "protocol": 1, "probe_id": secrets.token_hex(8)}
    payload = json.dumps(probe).encode("ascii")
    with HTTPServer(("127.0.0.1", args.port), partial(ProbeHandler, payload=payload)) as server:
        print(
            json.dumps({"local_path": f"http://127.0.0.1:{server.server_port}{PROBE_PATH}", **probe}),
            flush=True,
        )
        deadline = time.monotonic() + args.seconds
        while (remaining := deadline - time.monotonic()) > 0:
            server.timeout = min(remaining, 1)
            server.handle_request()


if __name__ == "__main__":
    main()
