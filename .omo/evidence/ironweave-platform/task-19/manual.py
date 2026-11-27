"""Manual run through the documented SDK example and installed CLI binary."""
from contextlib import ExitStack
from pathlib import Path
from tempfile import TemporaryDirectory
from uuid import uuid4
import json
import os
import secrets
import socket
import sqlite3
import subprocess
import time
import urllib.request

def wait_for(observe):
    end = time.monotonic() + 25
    while time.monotonic() < end:
        result = observe()
        if result:
            return result
        time.sleep(.1)
    raise TimeoutError("service did not reach the expected state")

def stop(process):
    process.terminate()
    process.wait(timeout=5)

def sql(statement):
    subprocess.run(["docker", "compose", "exec", "-T", "postgres", "psql", "-X", "-U", "ironweave",
                    "-d", "ironweave_test", "-v", "ON_ERROR_STOP=1", "-c", statement], check=True)

with ExitStack() as stack:
    directory = Path(stack.enter_context(TemporaryDirectory()))
    schema = "iw_cli_manual_" + uuid4().hex
    sql("CREATE SCHEMA " + schema)
    stack.callback(sql, "DROP SCHEMA " + schema + " CASCADE")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        bind = f"127.0.0.1:{sock.getsockname()[1]}"
    token = secrets.token_urlsafe(32)
    (directory / "token").write_text(token)
    (directory / "credentials").write_text(json.dumps({token: "demo"}))
    server_env = dict(os.environ,
        IRONWEAVE_DATABASE_URL=os.environ["IRONWEAVE_TEST_POSTGRES_URL"] + "?options=-csearch_path%3D" + schema,
        IRONWEAVE_CREDENTIALS=str(directory / "credentials"), IRONWEAVE_DATA_DIR=str(directory),
        IRONWEAVE_BIND=bind)
    client_env = dict(os.environ, IRONWEAVE_TOKEN_FILE=str(directory / "token"), IRONWEAVE_URL="http://" + bind)
    client_env.pop("IRONWEAVE_TOKEN", None)
    for mode in ["serve", "worker"]:
        child = subprocess.Popen(["target/debug/ironweave-server", mode], env=server_env)
        stack.callback(stop, child)
        print(mode, "PID", child.pid, flush=True)
        if mode == "serve":
            def ready():
                try:
                    with urllib.request.urlopen("http://" + bind + "/ready", timeout=1) as res:
                        return res.status == 200
                except OSError:
                    return False
            wait_for(ready)
    def cli(*args):
        p = subprocess.run(["target/debug/ironweave", "run", *args], env=client_env, capture_output=True, text=True, timeout=20)
        assert token not in p.stdout and token not in p.stderr
        p.check_returncode()
        return p.stdout
    sdk_output = directory / "sdk.ndjson"
    with sdk_output.open("w") as out:
        sdk = subprocess.Popen(["target/debug/examples/submit_watch", "manual-001"], env=client_env, stdout=out)
        stack.callback(stop, sdk)
        queued = wait_for(lambda: sdk_output.read_text().strip())
        run = json.loads(queued)["run"]
        print("Rust example initial stdout", queued)
        def pending():
            row = json.loads(cli("status", run))
            return row if row["status"] == "paused" else None
        row = wait_for(pending)
        print("CLI status stdout", json.dumps(row))
        decision = cli("approve", run, "--interrupt", row["interrupt"]["interrupt"], "--revision", str(row["interrupt"]["revision"]))
        print("CLI approve stdout", decision.strip())
        sdk.wait(timeout=20)
        assert sdk.returncode == 0
    final = json.loads(sdk_output.read_text().splitlines()[1])
    cli_final = json.loads(cli("status", run))
    print("Rust example terminal stdout", json.dumps(final))
    print("CLI terminal stdout", json.dumps(cli_final))
    assert cli_final["run"] == final["run"] == run
    assert cli_final["status"] == final["status"] == "completed"
    count, note = sqlite3.connect(directory / "64656d6f.db").execute("SELECT count(*),min(note) FROM mutations").fetchone()
    assert (count, note) == (1, "leave at front desk")
    print("Receiver ledger mutations", count, "note", note)
    cursor_path = str(directory / "cursor.json")
    lines = cli("watch", run, "--cursor-file", cursor_path).splitlines()
    cursors = [json.loads(line)["cursor"] for line in lines]
    assert cursors == list(range(1, cursors[-1] + 1))
    assert cli("watch", run, "--cursor-file", cursor_path) == ""
    print("CLI watch terminal stdout", lines[-1])
    print("CLI watch resumed from persisted cursor", cursors[-1], "additional lines 0")
