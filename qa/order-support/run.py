"""Qualify the shipped SDK, Studio and CLI against one isolated order."""

import argparse
from contextlib import ExitStack, closing
import json
import os
from pathlib import Path
import secrets
import select
import socket
import sqlite3
import subprocess
import tempfile
import time
from urllib.error import URLError
from urllib.parse import urlencode
from urllib.request import urlopen
from uuid import uuid4

ROOT = Path(__file__).resolve().parents[2]
COMPOSE = ["docker", "compose", "-f", str(ROOT / "compose.yaml")]
DSN = "postgres://ironweave:ironweave@127.0.0.1:55432/ironweave_test"


def execute(argv, **options):
    return subprocess.run(argv, check=True, text=True, cwd=ROOT, **options)


def binaries():
    paths = {}
    for targets in [
        ["-p", "ironweave-server", "-p", "ironweave-cli", "--bins"],
        ["-p", "ironweave-client", "--example", "submit_watch"],
    ]:
        build = execute(["cargo", "build", "--locked", "--message-format=json-render-diagnostics", *targets],
                        stdout=subprocess.PIPE)
        for line in build.stdout.splitlines():
            item = json.loads(line)
            if item.get("executable"):
                paths[item["target"]["name"]] = item["executable"]
    return paths


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def service_ready(url, server):
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline and server.poll() is None:
        try:
            with urlopen(url + "/ready", timeout=1) as response:
                if response.status == 200:
                    return
        except (URLError, TimeoutError):
            time.sleep(0.05)
    raise RuntimeError("API failed to become ready")


def write_json(path, data):
    path.write_text(json.dumps(data, indent=2) + "\n")


def verify_receiver(directory, proposed, evidence):
    receiver = directory / ("alpha".encode().hex() + ".db")
    with closing(sqlite3.connect(receiver.as_uri() + "?mode=ro", uri=True)) as db:
        db.row_factory = sqlite3.Row
        orders = [dict(r) for r in db.execute("SELECT * FROM orders")]
        mutations = [dict(r) for r in db.execute("SELECT * FROM mutations ORDER BY version")]
        followups = db.execute("SELECT count(*) FROM followups").fetchone()[0]
    write_json(evidence / "ledger.json", dict(orders=orders, mutations=mutations, followups=followups))
    if (orders != [dict(id="A-104", version=2, note=proposed["note"])]
            or len(mutations) != 1 or mutations[0]["version"] != 2
            or mutations[0]["note"] != proposed["note"] or not mutations[0]["operation_key"]
            or followups != 1):
        raise RuntimeError("Receiver ledger does not contain the single approved mutation and follow-up")


def qualify(evidence, scratch, stack):
    running = execute([*COMPOSE, "ps", "--status", "running", "-q", "postgres"],
                      stdout=subprocess.PIPE).stdout.strip()
    if not running:
        raise RuntimeError("Start the test database with: docker compose up -d --wait postgres")
    paths = binaries()
    psql = [*COMPOSE, "exec", "-T", "postgres", "psql", "-X", "-v", "ON_ERROR_STOP=1",
            "-U", "ironweave", "-d", "ironweave_test", "-c"]
    schema = "iw_qa_" + uuid4().hex
    execute([*psql, "CREATE SCHEMA " + schema])
    stack.callback(execute, [*psql, "DROP SCHEMA " + schema + " CASCADE"],
                   stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        address = "127.0.0.1:" + str(listener.getsockname()[1])
    url = "http://" + address
    token = secrets.token_urlsafe(32)
    (scratch / "token").write_text(token)
    write_json(scratch / "credentials", {token: "alpha"})
    env = {k: v for k, v in os.environ.items() if not k.startswith("IRONWEAVE_")}
    service_env = dict(env, IRONWEAVE_CREDENTIALS=str(scratch / "credentials"),
                       IRONWEAVE_DATABASE_URL=DSN + "?" + urlencode({"options": "-c search_path=" + schema}),
                       IRONWEAVE_BIND=address, IRONWEAVE_DATA_DIR=str(scratch))
    client_env = dict(env, IRONWEAVE_URL=url, IRONWEAVE_TOKEN_FILE=str(scratch / "token"))

    def start(argv, environment, **options):
        process = subprocess.Popen(argv, cwd=ROOT, env=environment, text=True, **options)
        stack.callback(stop, process)
        return process

    server = start([paths["ironweave-server"], "serve"], service_env)
    service_ready(url, server)
    start([paths["ironweave-server"], "worker"], service_env)
    key = "qa-" + uuid4().hex
    sdk = start([paths["submit_watch"], key], client_env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if not select.select([sdk.stdout], [], [], 20)[0]:
        raise RuntimeError("SDK timed out before submitting the run")
    first = sdk.stdout.readline()
    run = json.loads(first)["run"]
    browser = subprocess.run(["node", str(Path(__file__).with_name("studio.cjs")), run,
                              paths["ironweave"], str(evidence)], env=client_env, cwd=ROOT,
                             capture_output=True, text=True, timeout=100)
    transcript = f"$ submit_watch {key}\n{first}" + browser.stdout + browser.stderr
    (evidence / "terminal.txt").write_text(transcript.replace(token, "[redacted]"))
    if browser.returncode:
        raise RuntimeError("Browser/CLI failed. See terminal.txt")
    final, stderr = sdk.communicate(timeout=30)
    with (evidence / "terminal.txt").open("a") as log:
        log.write(f"SDK terminal response\n{final}{stderr}\nexit {sdk.returncode}\n".replace(token, "[redacted]"))
    if sdk.returncode or token in transcript + final + stderr:
        raise RuntimeError("SDK failed or a subprocess disclosed the fixture credential")
    sdk_final = json.loads(final)
    studio = json.loads((evidence / "studio.json").read_text())
    for record in [sdk_final, studio, studio["cliFinal"]]:
        if record["run"] != run or record["status"] != "completed":
            raise RuntimeError("SDK, CLI and Studio must agree on the completed run")
    verify_receiver(scratch, studio["pendingArguments"], evidence)
    return dict(scenario="cross-client", invocation="python3 qa/order-support/run.py --scenario cross-client --evidence " + os.path.relpath(evidence, ROOT),
                run=run, status="completed", mutations=1,
                postgres="compose postgres:16-alpine", sdk="ironweave-client/example/submit_watch",
                server="ironweave-server serve", worker="ironweave-server worker",
                cli="ironweave run approve", browser="Chromium " + studio["chromium"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scenario", choices=["cross-client"], required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    evidence = parser.parse_args().evidence.resolve()
    evidence.mkdir(parents=True, exist_ok=True)
    write_json(evidence / "result.json", {"scenario": "cross-client", "status": "started"})
    try:
        with tempfile.TemporaryDirectory(prefix="iw-cross-client-") as temp, ExitStack() as stack:
            result = qualify(evidence, Path(temp), stack)
    except (OSError, RuntimeError, subprocess.SubprocessError, ValueError, KeyError, sqlite3.Error):
        write_json(evidence / "result.json", {"scenario": "cross-client", "status": "failed"})
        raise
    write_json(evidence / "result.json", result)
    print(json.dumps(result))


if __name__ == "__main__":
    main()
