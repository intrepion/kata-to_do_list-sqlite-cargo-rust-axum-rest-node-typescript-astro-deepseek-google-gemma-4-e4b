"""Report-only LLVM coverage for all authored Gemma E4B runtime Rust."""
import http.client
import json
import os
from pathlib import Path
import re
import selectors
import socket
import subprocess
import tempfile

TOOLCHAIN = "+nightly-2026-11-26"
ROOT = Path(__file__).resolve().parents[2]
RUNTIME = ROOT / "server/src"
TESTS = {RUNTIME / "tests_moved/task_lifecycle_test.rs"}
SOURCES = set(RUNTIME.rglob("*.rs")) - TESTS
BINARY = "kata-to_do_list"


def capture(*args, **kwargs):
    return subprocess.check_output(args, cwd=ROOT, text=True, **kwargs)


def target(env, tests):
    args = ["test", "--no-run"] if tests else ["build"]
    rows = capture("cargo", TOOLCHAIN, *args, "--locked", "--bin", BINARY,
                   "--message-format=json", env=env)
    artifacts = [json.loads(line) for line in rows.splitlines()]
    selected = {row["executable"] for row in artifacts
                if row.get("reason") == "compiler-artifact"
                and row.get("executable")
                and row["target"]["name"] == BINARY
                and row["profile"]["test"] == tests}
    if len(selected) != 1:
        raise RuntimeError("Expected one exact authored binary artifact")
    return selected.pop()


def smoke(executable, work, env):
    """Exercise the actual server binary without touching the checkout or a fixed port."""
    db_env = dict(env, DATABASE_URL=f"sqlite://{work / 'smoke.db'}", BIND_ADDR="127.0.0.1:0")
    with tempfile.TemporaryFile("w+t") as errors:
        with subprocess.Popen([executable], cwd=work, env=db_env, stdout=subprocess.PIPE,
                              stderr=errors, text=True) as process:
            try:
                with selectors.DefaultSelector() as selector:
                    selector.register(process.stdout, selectors.EVENT_READ)
                    if not selector.select(12):
                        raise RuntimeError("Timed out waiting for local server startup")
                    address = process.stdout.readline().strip()
                match = re.fullmatch(r"Server listening on 127\.0\.0\.1:(\d+)", address)
                if not match:
                    errors.seek(0)
                    raise RuntimeError(f"Wrong local listener: {address}; {errors.read(4096)}")
                connection = http.client.HTTPConnection("127.0.0.1", int(match[1]), timeout=5)
                try:
                    connection.request("POST", "/projects", json.dumps({"title": "Smoke project"}),
                                       {"Content-Type": "application/json"})
                    response = connection.getresponse()
                    project = json.loads(response.read())
                    if response.status != 201:
                        raise RuntimeError("Project creation failed in actual server executable")
                    connection.request("GET", "/projects/" + project["id"])
                    response = connection.getresponse()
                    if response.status != 200 or json.loads(response.read())["project"]["id"] != project["id"]:
                        raise RuntimeError("Stored project was not returned by actual server executable")
                finally:
                    connection.close()
                print("Executable smoke passed: temporary SQLite database and ephemeral loopback HTTP")
            finally:
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(timeout=5)

    # Errors that return normally also flush profiles without altering app shutdown behavior.
    invalid = subprocess.run([executable], cwd=work, env=dict(db_env, BIND_ADDR="invalid"),
                             text=True, capture_output=True, timeout=12)
    if invalid.returncode != 1 or "AddrParseError" not in invalid.stderr:
        raise RuntimeError("Invalid bind address was not rejected")
    unset_database = dict(db_env, BIND_ADDR="invalid")
    unset_database.pop("DATABASE_URL")
    default_database = subprocess.run([executable], cwd=work, env=unset_database,
                                      text=True, capture_output=True, timeout=12)
    if default_database.returncode != 1 or "AddrParseError" not in default_database.stderr:
        raise RuntimeError("Invalid bind address was not rejected with the default database")

    no_default_port = dict(db_env, DATABASE_URL=f"sqlite://{work / 'missing' / 'todo.db'}")
    no_default_port.pop("BIND_ADDR")
    failed_database = subprocess.run([executable], cwd=work, env=no_default_port,
                                     text=True, capture_output=True, timeout=12)
    if failed_database.returncode != 1 or "unable to open database file" not in failed_database.stderr.lower():
        raise RuntimeError("Unavailable database path should fail before binding a listener")

    with socket.socket() as blocker:
        blocker.bind(("127.0.0.1", 0))
        blocker.listen()
        occupied = dict(db_env, BIND_ADDR=f"127.0.0.1:{blocker.getsockname()[1]}")
        failed = subprocess.run([executable], cwd=work, env=occupied, text=True, capture_output=True, timeout=12)
    if failed.returncode != 1 or "AddrInUse" not in failed.stderr:
        raise RuntimeError("Occupied bind address did not fail cleanly")


def summary(executable, test_executable, work):
    host = next(line.split(": ", 1)[1] for line in capture("rustc", TOOLCHAIN, "-vV").splitlines()
                if line.startswith("host: "))
    llvm = Path(capture("rustc", TOOLCHAIN, "--print", "sysroot").strip()) / "lib/rustlib" / host / "bin"
    profiles = sorted(work.glob("coverage-*.profraw"))
    if not profiles:
        raise RuntimeError("No coverage profiles were produced")
    profile = work / "coverage.profdata"
    subprocess.run([llvm / "llvm-profdata", "merge", "-sparse", *profiles, "-o", profile], check=True)
    report = json.loads(capture(llvm / "llvm-cov", "export", f"-instr-profile={profile}",
                                test_executable, f"-object={executable}"))
    rows = {}
    for data in report["data"]:
        for file in data["files"]:
            path = Path(file["filename"]).resolve()
            if path in SOURCES:
                if path in rows:
                    raise RuntimeError(f"Duplicate source coverage: {path.relative_to(ROOT)}")
                rows[path] = file

    counts = {metric: [0, 0] for metric in ("lines", "branches")}
    for path in sorted(SOURCES):
        row = rows.get(path)
        if row is None:
            print(f"{path.relative_to(ROOT)}: unmapped (not excluded)")
            continue
        totals = row["summary"]
        for metric, (covered, available) in counts.items():
            counts[metric] = [covered + totals[metric]["covered"], available + totals[metric]["count"]]
        print(path.relative_to(ROOT), {metric: totals[metric] for metric in counts})
        for branch in row.get("branches", []):
            if branch[4] == 0 or branch[5] == 0:
                print(f"  uncovered outcome at {branch[0]}:{branch[1]}: true={branch[4]}, false={branch[5]}")
    complete = bool(SOURCES) and SOURCES == rows.keys() and all(n > 0 for _, n in counts.values())
    print("Authored source scope:", "complete" if complete else "incomplete")
    print("MEASURED TOTAL:", counts)
    for metric, (covered, available) in counts.items():
        if available:
            print(f"{metric}: {covered}/{available} ({100 * covered / available:.2f}%)")
    print("Report only: coverage does not change merge or release requirements.")


with tempfile.TemporaryDirectory(prefix="gemma-e4b-coverage-") as scratch:
    work = Path(scratch)
    env = dict(os.environ, CARGO_TARGET_DIR=str(work / "target"),
               RUSTFLAGS="-C instrument-coverage -Z coverage-options=branch",
               LLVM_PROFILE_FILE=str(work / "coverage-%p-%m.profraw"))
    test_executable = target(env, tests=True)
    executable = target(env, tests=False)
    subprocess.run([test_executable], cwd=work, check=True, env=env, timeout=90)
    smoke(executable, work, env)
    summary(executable, test_executable, work)
