"""Run the two PgStore implementations against an isolated schema in a disposable database."""
from pathlib import Path
from tempfile import TemporaryDirectory
import os
import shutil
import subprocess
import tarfile
import uuid

root = Path(subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip())
historical = "4b8a106de5d18df79b5ebf62d55471863d058df3"
head = "b1dd1fda6e727abb4fdfd017c790afef7d82937f"
assert subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip() == head
template = Path(__file__).with_suffix(".rs")
schema = "iw_f2_" + uuid.uuid4().hex
with TemporaryDirectory(prefix="iw-history-") as scratch:
    tmp = Path(scratch)
    prior = tmp / "old"
    prior.mkdir()
    with subprocess.Popen(["git", "archive", historical], stdout=subprocess.PIPE) as proc:
        with tarfile.open(fileobj=proc.stdout, mode="r|") as archive:
            archive.extractall(prior, filter="data")
        assert proc.wait() == 0
    env = {**os.environ, "PROBE_SCHEMA": schema, "PROBE_FILES": str(tmp),
           "CARGO_TARGET_DIR": str(root / "target")}
    assert env["IRONWEAVE_TEST_POSTGRES_URL"]
    commands = []
    for label, source in (("before", prior), ("after", root)):
        crate = tmp / label
        (crate / "src").mkdir(parents=True)
        shutil.copy(template, crate / "src/main.rs")
        shutil.copy(source / "Cargo.lock", crate / "Cargo.lock")
        manifest = f"""[package]
name="ironweave-history-{label}"
version="0.0.0"
edition="2024"
[features]
before=[]
[dependencies]
ironweave-postgres={{path="{source}/crates/ironweave-postgres"}}
ironweave-runtime={{path="{source}/crates/ironweave-runtime"}}
serde_json="1"
tokio={{version="1",features=["rt","macros"]}}
sqlx={{version="0.8",default-features=false,features=["postgres","runtime-tokio"]}}
"""
        if label == "after":
            manifest += f'ironweave-client={{path="{source}/crates/ironweave-client"}}\n'
        (crate / "Cargo.toml").write_text(manifest)
        cmd = ["cargo", "run", "--offline", "--manifest-path", str(crate / "Cargo.toml")]
        if label == "before":
            cmd += ["--features", "before"]
        commands.append(cmd + ["--"])
    try:
        for cmd, phase, sha in zip(commands, ("seed", "verify"), (historical, head)):
            print("source revision", sha, "invocation", *cmd, phase, flush=True)
            subprocess.run([*cmd, phase], env=env, check=True)
    finally:
        subprocess.run([*commands[0], "drop"], env=env, check=True)
