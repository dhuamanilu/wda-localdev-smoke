"""Temporary loopback endpoint for synthetic iPhone jobs."""

import argparse
import json
import re
import secrets
import time
from functools import partial
from http.server import HTTPServer
from uuid import uuid4

from connectivity_probe import ProbeHandler

PROTOCOL = "radar-ios-simulation-v1"
HEALTH = "/simulation/health"
JOBS = "/simulation/v1/jobs"
IDENTIFIER = re.compile(r"[0-9a-f]{32}")


class Simulation:
    def __init__(self, scenario: str):
        self.scenario = scenario
        self.probe_id = secrets.token_hex(8)
        self.runs = {}

    def reply(self, status, **fields):
        return {"protocol": PROTOCOL, "probe_id": self.probe_id, "status": status, **fields}

    def exchange(self, message):
        required = {"protocol", "probe_id", "run_id", "operation_id", "kind"}
        if not isinstance(message, dict) or not required <= message.keys() <= required | {"job_id"}:
            return 400, self.reply("invalid_request")
        run_id, operation_id, kind = (message[key] for key in ("run_id", "operation_id", "kind"))
        job_id = message.get("job_id")
        if (
            message["protocol"] != PROTOCOL
            or message["probe_id"] != self.probe_id
            or not all(isinstance(value, str) and IDENTIFIER.fullmatch(value) for value in (run_id, operation_id))
            or not isinstance(kind, str)
        ):
            return 400, self.reply("invalid_request")
        run = self.runs.get(run_id)
        fingerprint = (kind, job_id)
        if run and operation_id in run["replies"]:
            original, reply = run["replies"][operation_id]
            return (200, reply) if original == fingerprint else (409, self.reply("operation_conflict"))

        stage = run["stage"] if run else None
        if kind == "next" and stage is None and job_id is None:
            if len(self.runs) >= 32:
                return 429, self.reply("fixture_capacity")
            job_id = uuid4().hex
            run = self.runs[run_id] = {"job_id": job_id, "stage": "reserved", "replies": {}}
            reply = self.reply("reserved", job_id=job_id, account="simulation_account", post_ref="fixture_story")
        elif run is None or job_id != run["job_id"]:
            return 409, self.reply("unknown_job")
        elif kind == "check" and stage == "reserved":
            run["stage"] = "checked"
            reply = self.reply("allowed", job_id=job_id)
        elif kind == "publishing" and stage == "checked":
            if self.scenario == "permit-denied":
                run["stage"] = "denied"
                return 409, self.reply("permission_denied")
            run["stage"] = "permitted"
            reply = self.reply("allowed", job_id=job_id)
        elif kind == "published" and stage == "permitted":
            run["stage"] = "recorded"
            reply = self.reply("recorded", job_id=job_id)
        else:
            return 409, self.reply("transition_rejected")

        run["replies"][operation_id] = (fingerprint, reply)
        if kind == "published" and self.scenario == "receipt-reply-lost":
            return 503, self.reply("receipt_reply_lost")
        return 200, reply


class SimulationHandler(ProbeHandler):
    def __init__(self, *args, simulator: Simulation):
        self.simulator = simulator
        super().__init__(*args, payload=b"")

    def reply_json(self, status, payload):
        self.respond(status, json.dumps(payload).encode("ascii"))

    def do_GET(self):
        if self.path == HEALTH:
            self.reply_json(200, self.simulator.reply("ready", service="radar-iphone-simulator"))
        else:
            self.respond(404)

    def do_POST(self):
        if self.path != JOBS:
            self.respond(404)
            return
        content_length = self.headers.get("Content-Length", "")
        if not re.fullmatch(r"[0-9]{1,4}", content_length) or not 1 <= int(content_length) <= 2048:
            self.respond(400)
            return
        try:
            message = json.loads(self.rfile.read(int(content_length)))
        except (ValueError, TimeoutError):
            self.respond(400)
            return
        self.reply_json(*self.simulator.exchange(message))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seconds", type=int, default=600)
    parser.add_argument("--scenario", choices=("ok", "permit-denied", "receipt-reply-lost"), default="ok")
    args = parser.parse_args()
    if args.seconds < 1:
        parser.error("--seconds must be positive")
    simulator = Simulation(args.scenario)
    handler = partial(SimulationHandler, simulator=simulator)
    with HTTPServer(("127.0.0.1", 0), handler) as server:
        print(json.dumps({"origin": f"http://127.0.0.1:{server.server_port}", "probe_id": simulator.probe_id}), flush=True)
        deadline = time.monotonic() + args.seconds
        while (remaining := deadline - time.monotonic()) > 0:
            server.timeout = min(remaining, 1)
            server.handle_request()


if __name__ == "__main__":
    main()
