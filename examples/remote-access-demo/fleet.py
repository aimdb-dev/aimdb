"""Unix-only native fleet. Operator and MCP observer are separate processes."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile
import time

BIN = Path(__file__).resolve().parents[2] / "target/debug"
NAMES = ("alpha", "beta", "gamma", "hub")


def start(directory, name, *version):
    proc = subprocess.Popen([BIN / "fleet-node", name, *version], cwd=directory,
                            stdout=subprocess.DEVNULL)
    for _ in range(100):
        if (directory / (name + ".sock")).exists():
            return proc
        if proc.poll() is not None:
            raise RuntimeError(f"{name} exited")
        time.sleep(.05)
    stop(proc)
    raise RuntimeError(f"{name} did not start")


def stop(proc):
    if proc.poll() is None:
        proc.terminate()
    proc.wait(timeout=5)


def capture(directory, nodes, endpoints):
    """Smoke test the actual MCP stdio protocol. Only the operator restarts Alpha."""
    server = subprocess.Popen([BIN / "aimdb-mcp"], cwd=directory, text=True,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    seq = 0

    def rpc(method, **params):
        nonlocal seq
        seq += 1
        req = dict(jsonrpc="2.0", method=method, params=params)
        if not method.startswith("notifications/"):
            req["id"] = seq
        print(json.dumps(req), file=server.stdin, flush=True)
        if "id" in req:
            reply = json.loads(server.stdout.readline())
            assert "result" in reply, reply
            return reply["result"]

    def call(name, **args):
        reply = rpc("tools/call", name=name, arguments=args)
        assert not reply.get("isError"), reply
        return json.loads(reply["content"][0]["text"])

    def watch():
        return call("watch_fleet", endpoints=endpoints, timeout_seconds=6)

    def verify():
        for _ in range(10):
            src = call("get_record", endpoint=endpoints[0], record_name="power")["value"]
            dst = call("get_record", endpoint=endpoints[3], record_name="alpha")["value"]
            if src["sample"] == dst["sample"]:
                assert dst["milliwatts"] == 420000
                return dict(alpha=src, hub=dst)
            time.sleep(.1)
        raise AssertionError("no matching sample")

    try:
        rpc("initialize", protocolVersion="2025-06-18", capabilities={},
            clientInfo={"name": "fleet-test", "version": "1"})
        rpc("notifications/initialized")
        tools = {item["name"] for item in rpc("tools/list")["tools"]}
        assert "watch_fleet" in tools and "set_record" not in tools
        baseline = watch()
        assert baseline["status"] == "baseline", baseline
        assert all(n["status"] == "reachable" for n in baseline["stations"]), baseline
        unchanged = call("watch_fleet", endpoints=endpoints[::-1], timeout_seconds=2)
        assert unchanged["status"] == "timeout" and not unchanged["events"], unchanged
        before = verify()
        assert before["alpha"]["watts"] == 420
        stop(nodes["alpha"])
        outage = watch()
        assert [x["event"] for x in outage["events"]] == ["unreachable"], outage
        nodes["alpha"] = restart(directory)
        after = watch()
        assert [x["event"] for x in after["events"]] == ["reachable", "schema_changed"], after
        event = after["events"][1]
        assert event["previous_version"] == 1 and event["current_version"] == 2
        assert event["endpoint"] == endpoints[0] and event["record_key"] == "power"
        assert event["schema_type"] == "power_reading"
        assert all(n["status"] == "reachable" for n in after["stations"])
        fresh = verify()
        assert fresh["alpha"] == fresh["hub"]
        assert fresh["alpha"]["sample"] > before["alpha"]["sample"]
        print(json.dumps(dict(baseline=baseline, before=before, outage=outage,
                              recovery=after, fresh=fresh), indent=2))
    finally:
        stop(server)


def restart(directory):
    (directory / "alpha.sock").unlink(missing_ok=True)
    return start(directory, "alpha", "2")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--capture", action="store_true", help="run MCP test and print JSON")
    args = parser.parse_args()
    nodes = {}
    with tempfile.TemporaryDirectory(prefix="aimdb-") as tmp:
        directory = Path(tmp)
        endpoints = [str(directory / (n + ".sock")) for n in NAMES]
        try:
            nodes["hub"] = start(directory, "hub")
            for name in NAMES[:3]:
                nodes[name] = start(directory, name, "2" if name == "beta" else "1")
            if args.capture:
                capture(directory, nodes, endpoints)
            else:
                print("Watch these endpoints with watch_fleet in read-only mode:",
                      json.dumps(endpoints))
                input("Press Enter to stop Alpha ...")
                stop(nodes["alpha"])
                input("Press Enter after outage detection to start Alpha v2 ...")
                nodes["alpha"] = restart(directory)
                input("Press Enter to stop the demo ...")
        finally:
            for proc in nodes.values():
                stop(proc)


if __name__ == "__main__":
    main()
