"""Records what the Kotlin binary prints for each command line in cases.json, into kotlin.json.

Usage, from the repository root, on Windows:

    ./gradlew linkReleaseExecutableWindows
    python testdata/cli/record.py build/bin/windows/releaseExecutable/plexify.exe

A second argument writes somewhere else than kotlin.json: run it on the Rust binary to compare the two binaries.

The binary runs in rust/, where cargo runs the Rust tests, so relative paths (the argument files, the missing
sources) mean the same in both. Cases that get past the command line make one TMDB call, the credential check, so
recording needs the network and a binary built with a TMDB key (local.properties). Nothing else reaches TMDB: the
sources don't exist.

A case with "raw" is a Windows command line as it is typed: the binary's C runtime splits it.

Windows writes every line break as CRLF; this script checks that and stores LF. The binary's version is stored with
the cases: the test gives the Rust command the same one, since its length moves the tabs of a line that prints it.
"""

import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.join(HERE, "..", "..", "rust")

# Variables that change what Clikt and Mordant print: colors, completion scripts, and the user's own TMDB credentials.
CLEARED = ["TMDB_API_KEY", "TMDB_API_ACCESS_TOKEN", "_PLEXIFY_COMPLETE", "TERM_PROGRAM", "FORCE_COLOR", "NO_COLOR",
           "COLUMNS", "TERM", "WT_SESSION", "HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY"]


def run(binary, args, extra_env, raw=None):
    env = {key: value for key, value in os.environ.items() if key.upper() not in CLEARED}
    env.update(extra_env)
    # A raw case is a Windows command line as it is typed, for the C runtime to split.
    command = f'"{binary}" {raw}' if raw is not None else [binary] + args
    done = subprocess.run(command, cwd=RUST, env=env, capture_output=True, timeout=120)
    return done.returncode, text(done.stdout), text(done.stderr)


def text(output):
    decoded = output.decode("utf-8")
    if any(index == 0 or decoded[index - 1] != "\r" for index, c in enumerate(decoded) if c == "\n"):
        raise SystemExit(f"a line break without CR: {decoded!r}")
    return decoded.replace("\r\n", "\n")


def main():
    binary = os.path.abspath(sys.argv[1])
    _, version_line, _ = run(binary, ["--version"], {})
    version = version_line.strip().removeprefix("Plexify version ")
    cases = json.load(open(os.path.join(HERE, "cases.json"), encoding="utf-8"))
    recorded = []
    for case in cases:
        status, out, err = run(binary, case.get("args"), case.get("env", {}), case.get("raw"))
        for name, value in [("stdout", out), ("stderr", err)]:
            if "TMDB request failed" in value or "unreachable" in value:
                raise SystemExit(f"{case['name']}: TMDB didn't answer the credential check: {value!r}")
        recorded.append({**case, "exit": status, "stdout": out, "stderr": err})
        print(f"{status:3} {case['name']}")
    output = sys.argv[2] if len(sys.argv) > 2 else os.path.join(HERE, "kotlin.json")
    with open(output, "w", encoding="utf-8", newline="\n") as file:
        json.dump({"version": version, "cases": recorded}, file, ensure_ascii=True, indent=2)
        file.write("\n")


main()
