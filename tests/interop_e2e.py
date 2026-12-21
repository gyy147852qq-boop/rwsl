#!/usr/bin/env python3
"""End-to-end regression tests for rwsl's Windows interop.

The tests drive a Windows ``.exe`` from inside WSL (through the guest's
``binfmt_misc`` handler) in two modes:

* **pipe** -- ``rwsl.exe`` is started with redirected standard handles, so the
  interop worker uses anonymous pipes + CreateProcessW.  Covers exit codes,
  stdout/stderr separation, stdin (including a Linux-side pipeline) and
  WSLENV sharing / path translation.
* **ConPTY** -- ``rwsl.exe`` is started inside a real Windows pseudoconsole
  (via ``pywinpty``), so the guest requests a pseudoconsole for the Windows
  child.  Covers exit codes, merged stdout/stderr, interactive stdin, window
  resize while the child is running and WSLENV sharing.

ConPTY tests MUST run in an ordinary desktop process context: inside some
restricted process trees ``CreatePseudoConsole`` fails with
HRESULT 0x80070006 and rwsl (correctly) falls back to pipe mode.  The script
detects that fallback and fails with a hint.  If you are invoking the script
from an automation service, launch it through ``explorer.exe`` (or run it
from a normal terminal on the desktop).

Requirements:
  * Windows + WSL 2 with a distribution that has interop enabled
  * Python 3.8+
  * ``pip install pywinpty`` for ConPTY mode (or pass ``--pywinpty-dir``)

Examples:
  python tests/interop_e2e.py --rwsl rwsl.exe --distro Ubuntu-24.04
  python tests/interop_e2e.py --mode pipe --impl both
  python tests/interop_e2e.py --mode conpty --rwsl target\\debug\\rwsl.exe
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import threading
import time
from typing import Callable, List, Optional, Sequence, Tuple

ANSI_RE = re.compile(
    r"\x1b\[[0-9;?]*[ -/]*[@-~]"
    r"|\x1b\][^\x07\x1b]*(\x07|\x1b\\)"
    r"|\x1b[()][A-Za-z0-9]"
)

CMD = "/mnt/c/Windows/System32/cmd.exe"
PS = "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe"
FINDSTR = "/mnt/c/Windows/System32/findstr.exe"
ENV = "/usr/bin/env"

MOUNT_WARNING = "wsl: Failed to mount Y:"


def clean(text: str) -> str:
    """Drops VT escape sequences and carriage returns from terminal output."""
    return ANSI_RE.sub("", text).replace("\r", "")


def meaningful_lines(text: str) -> List[str]:
    """Returns non-empty, trimmed lines ignoring the harmless guest mount warning."""
    lines = []
    for line in clean(text).splitlines():
        line = line.strip()
        if not line or line.startswith(MOUNT_WARNING):
            continue
        lines.append(line)
    return lines


def run_pipe(
    argv: Sequence[str],
    stdin_bytes: Optional[bytes] = None,
    timeout: float = 60.0,
) -> Tuple[int, str, str]:
    proc = subprocess.run(
        list(argv),
        input=stdin_bytes,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        timeout=timeout,
        env=os.environ.copy(),
    )
    return (
        proc.returncode,
        proc.stdout.decode("utf-8", "replace"),
        proc.stderr.decode("utf-8", "replace"),
    )


class PtyResult:
    def __init__(self, raw: str, code: Optional[int], alive: bool, timed_out: bool) -> None:
        self.raw = raw
        self.code = code
        self.alive = alive
        self.timed_out = timed_out
        self.text = clean(raw)
        self.lines = meaningful_lines(raw)


def run_conpty(
    argv: Sequence[str],
    rows: int = 24,
    cols: int = 100,
    *,
    write_after: Optional[str] = None,
    write_bytes: Optional[str] = None,
    resize_after: Optional[str] = None,
    resize_to: Optional[Tuple[int, int]] = None,
    timeout: float = 60.0,
) -> PtyResult:
    """Spawns argv in a Windows ConPTY and collects all output until it exits."""
    from winpty import PtyProcess  # type: ignore

    proc = PtyProcess.spawn(list(argv), dimensions=(rows, cols))
    chunks: List[str] = []
    stop = threading.Event()

    def reader() -> None:
        while not stop.is_set():
            try:
                chunk = proc.read(4096)
            except (EOFError, OSError):
                break
            except Exception:
                break
            if not chunk:
                break
            chunks.append(chunk)

    thread = threading.Thread(target=reader, daemon=True)
    thread.start()

    def text() -> str:
        return clean("".join(chunks))

    started = time.time()
    timed_out = False
    acted = False
    resized = False
    try:
        # Wait for a marker (if any), then perform the action.  Looping here
        # also lets a stalled process hit the timeout without blocking forever.
        while time.time() - started < timeout and proc.isalive():
            current = text()
            if write_after is not None and not acted and write_after in current:
                if write_bytes is not None:
                    proc.write(write_bytes)
                acted = True
            if resize_after is not None and not resized and resize_after in current:
                assert resize_to is not None
                time.sleep(0.25)
                proc.setwinsize(*resize_to)
                resized = True
            if (
                (write_after is None or acted)
                and (resize_after is None or resized)
                and not proc.isalive()
            ):
                break
            time.sleep(0.05)
        if proc.isalive():
            timed_out = True
            try:
                proc.terminate(force=True)
            except Exception:
                pass
        try:
            proc.wait(timeout=5)
        except Exception:
            pass
        code = proc.exitstatus
    finally:
        stop.set()
        try:
            proc.close()
        except Exception:
            pass
        thread.join(timeout=1)

    alive = proc.isalive() if timed_out else False
    return PtyResult("".join(chunks), code, alive, timed_out)


class CheckFailure(AssertionError):
    pass


def require(condition: bool, message: str) -> None:
    if not condition:
        raise CheckFailure(message)


class Runner:
    def __init__(self, exe: str, distro: str, timeout: float, verbose: bool) -> None:
        self.exe = exe
        self.distro = distro
        self.timeout = timeout
        self.verbose = verbose
        self.passed = 0
        self.failed = 0

    def prefix(self) -> List[str]:
        return [self.exe, "-d", self.distro, "-e"]

    def run_case(self, name: str, fn: Callable[[], str]) -> None:
        try:
            detail = fn()
        except CheckFailure as exc:
            self.failed += 1
            print(f"[FAIL] {name}: {exc}")
        except subprocess.TimeoutExpired:
            self.failed += 1
            print(f"[FAIL] {name}: timed out after {self.timeout:.0f}s")
        except Exception as exc:  # noqa: BLE001 - report unexpected errors as failures
            self.failed += 1
            print(f"[FAIL] {name}: {type(exc).__name__}: {exc}")
        else:
            self.passed += 1
            print(f"[PASS] {name}: {detail}")
        sys.stdout.flush()

    # -- pipe cases ---------------------------------------------------------

    def pipe_exit_code(self) -> str:
        rc, out, err = run_pipe(
            self.prefix() + [CMD, "/c", "echo pipe-ok & exit 7"],
            timeout=self.timeout,
        )
        require(rc == 7, f"exit code {rc} != 7 (stderr={meaningful_lines(err)})")
        require("pipe-ok" in out, f"stdout missing pipe-ok: {out!r}")
        return f"rc={rc} stdout={meaningful_lines(out)}"

    def pipe_stderr(self) -> str:
        rc, out, err = run_pipe(
            self.prefix() + [CMD, "/c", "echo out-line & echo err-line 1>&2 & exit 0"],
            timeout=self.timeout,
        )
        require(rc == 0, f"exit code {rc} != 0")
        require("out-line" in out, f"stdout missing out-line: {out!r}")
        require("err-line" not in out, f"stderr leaked into stdout: {out!r}")
        require("err-line" in err, f"stderr missing err-line: {err!r}")
        require("out-line" not in err, f"stdout leaked into stderr: {err!r}")
        return f"stdout={meaningful_lines(out)} stderr={meaningful_lines(err)}"

    def pipe_stdin(self) -> str:
        rc, out, err = run_pipe(
            self.prefix() + [CMD, "/d", "/v:on", "/c", "set /p X= & echo got:!X! & exit 3"],
            stdin_bytes=b"hello-stdin\r\n",
            timeout=self.timeout,
        )
        require(rc == 3, f"exit code {rc} != 3 (stderr={meaningful_lines(err)})")
        require("got:hello-stdin" in out, f"stdout missing got:hello-stdin: {out!r}")
        return f"rc={rc} stdout={meaningful_lines(out)}"

    def pipe_linux_pipeline(self) -> str:
        script = f"printf 'alpha\\nbeta\\n' | {FINDSTR} beta"
        rc, out, err = run_pipe(
            self.prefix() + ["/bin/sh", "-c", script],
            timeout=self.timeout,
        )
        require(rc == 0, f"exit code {rc} != 0 (stderr={meaningful_lines(err)})")
        require("beta" in out and "alpha" not in out, f"unexpected stdout: {out!r}")
        return f"stdout={meaningful_lines(out)}"

    def pipe_wslenv(self) -> str:
        rc, out, err = run_pipe(
            self.prefix()
            + [ENV, "WSLENV=RWSL_E2E_FOO", "RWSL_E2E_FOO=bar", CMD, "/c", "echo FOO=%RWSL_E2E_FOO% & exit 4"],
            timeout=self.timeout,
        )
        require(rc == 4, f"exit code {rc} != 4 (stderr={meaningful_lines(err)})")
        require("FOO=bar" in out, f"stdout missing FOO=bar: {out!r}")

        # Path translation flag /p turns a Linux path into a Windows path.
        rc, out, err = run_pipe(
            self.prefix()
            + [
                ENV,
                "WSLENV=RWSL_E2E_PATH/p",
                "RWSL_E2E_PATH=/mnt/c/Windows",
                CMD,
                "/c",
                "echo PATH=%RWSL_E2E_PATH% & exit 0",
            ],
            timeout=self.timeout,
        )
        require(rc == 0, f"path flag exit code {rc} != 0 (stderr={meaningful_lines(err)})")
        require("PATH=C:\\Windows" in out, f"stdout missing PATH=C:\\Windows: {out!r}")

        # Without WSLENV the Linux-only variable must not leak to Windows.
        rc, out, err = run_pipe(
            self.prefix()
            + [ENV, "-u", "WSLENV", "RWSL_E2E_SECRET=secret", CMD, "/c", "echo SECRET=%RWSL_E2E_SECRET% & exit 0"],
            timeout=self.timeout,
        )
        require(rc == 0, f"unshared exit code {rc} != 0 (stderr={meaningful_lines(err)})")
        require("secret" not in out, f"Linux-only variable leaked: {out!r}")
        return "shared=FOO=bar, /p=C:\\Windows, unshared=hidden"

    # -- ConPTY cases -------------------------------------------------------

    def conpty_result(self, name: str, result: PtyResult) -> None:
        require(not result.timed_out, f"{name}: timed out (output={result.lines[-8:]})")
        require(not result.alive, f"{name}: process still running")
        combined = result.text
        require("falling back to pipe mode" not in combined, "CreatePseudoConsole failed; run this script in an ordinary desktop context")
        require("CreatePseudoConsole failed" not in combined, "CreatePseudoConsole failed; run this script in an ordinary desktop context")

    def conpty_exit(self) -> str:
        result = run_conpty(
            self.prefix() + [CMD, "/c", "echo conpty-ok & exit 5"],
            timeout=self.timeout,
        )
        self.conpty_result("conpty_exit", result)
        require(result.code == 5, f"exit code {result.code} != 5 (output={result.lines})")
        require("conpty-ok" in result.lines, f"output missing conpty-ok: {result.lines}")
        require("\x1b[" in result.raw, "output has no VT escape sequences; child may not be attached to ConPTY")
        return f"rc={result.code} vt=True lines={result.lines[:4]}"

    def conpty_stderr(self) -> str:
        result = run_conpty(
            self.prefix() + [CMD, "/c", "echo out-line & echo err-line 1>&2 & exit 0"],
            timeout=self.timeout,
        )
        self.conpty_result("conpty_stderr", result)
        require(result.code == 0, f"exit code {result.code} != 0")
        require("out-line" in result.lines, f"missing out-line: {result.lines}")
        require("err-line" in result.lines, f"missing err-line: {result.lines}")
        return f"rc=0 lines={result.lines[:4]}"

    def conpty_stdin(self) -> str:
        result = run_conpty(
            self.prefix() + [CMD, "/d", "/v:on", "/c", "set /p X=prompt: & echo got:!X! & exit 3"],
            write_after="prompt:",
            write_bytes="hello\r\n",
            timeout=self.timeout,
        )
        self.conpty_result("conpty_stdin", result)
        require(result.code == 3, f"exit code {result.code} != 3 (output={result.lines})")
        require(any("got:hello" in line for line in result.lines), f"missing got:hello: {result.lines}")
        return f"rc={result.code} lines={result.lines}"

    def conpty_resize(self) -> str:
        script = (
            "Write-Output INIT; [Console]::WindowWidth; [Console]::WindowHeight; "
            "Write-Output READY; Start-Sleep -Milliseconds 2500; "
            "[Console]::WindowWidth; [Console]::WindowHeight; Write-Output DONE; exit 4"
        )
        result = run_conpty(
            self.prefix() + [PS, "-NoProfile", "-Command", script],
            rows=24,
            cols=100,
            resize_after="READY",
            resize_to=(35, 111),
            timeout=self.timeout,
        )
        self.conpty_result("conpty_resize", result)
        require(result.code == 4, f"exit code {result.code} != 4 (output={result.lines})")
        lines = result.lines
        require("READY" in lines and "DONE" in lines, f"missing markers: {lines}")
        in_index = lines.index("INIT") if "INIT" in lines else -1
        ready_index = lines.index("READY")
        require(in_index >= 0 and ready_index > in_index, f"missing INIT/READY order: {lines}")
        before = lines[in_index + 1 : ready_index]
        require("100" in before and "24" in before, f"initial size not 100x24: {before}")
        done_index = lines.index("DONE")
        after = lines[ready_index + 1 : done_index]
        require("111" in after and "35" in after, f"resized dimensions not 111x35: {after}")
        return f"rc=4 initial=100x24 resized=111x35 lines={before + after}"

    def conpty_wslenv(self) -> str:
        result = run_conpty(
            self.prefix()
            + [ENV, "WSLENV=RWSL_E2E_FOO", "RWSL_E2E_FOO=bar", CMD, "/c", "echo FOO=%RWSL_E2E_FOO% & exit 6"],
            timeout=self.timeout,
        )
        self.conpty_result("conpty_wslenv", result)
        require(result.code == 6, f"exit code {result.code} != 6 (output={result.lines})")
        require(any("FOO=bar" in line for line in result.lines), f"missing FOO=bar: {result.lines}")

        result = run_conpty(
            self.prefix()
            + [
                ENV,
                "WSLENV=RWSL_E2E_PATH/p",
                "RWSL_E2E_PATH=/mnt/c/Windows",
                CMD,
                "/c",
                "echo PATH=%RWSL_E2E_PATH% & exit 0",
            ],
            timeout=self.timeout,
        )
        self.conpty_result("conpty_wslenv_path", result)
        require(result.code == 0, f"path flag exit code {result.code} != 0 (output={result.lines})")
        require(any("PATH=C:\\Windows" in line for line in result.lines), f"missing PATH=C:\\Windows: {result.lines}")
        return "shared=FOO=bar, /p=C:\\Windows"

    def run(self, mode: str) -> None:
        if mode in ("pipe", "all"):
            print(f"-- pipe mode ({self.exe}, distro={self.distro}) --")
            self.run_case("pipe_exit_code", self.pipe_exit_code)
            self.run_case("pipe_stderr", self.pipe_stderr)
            self.run_case("pipe_stdin", self.pipe_stdin)
            self.run_case("pipe_linux_pipeline", self.pipe_linux_pipeline)
            self.run_case("pipe_wslenv", self.pipe_wslenv)
        if mode in ("conpty", "all"):
            try:
                import winpty  # noqa: F401
            except ImportError:
                print("[FAIL] ConPTY mode requires pywinpty: pip install pywinpty (or pass --pywinpty-dir)")
                self.failed += 1
                return
            print(f"-- ConPTY mode ({self.exe}, distro={self.distro}; must be an ordinary desktop context) --")
            self.run_case("conpty_exit", self.conpty_exit)
            self.run_case("conpty_stderr", self.conpty_stderr)
            self.run_case("conpty_stdin", self.conpty_stdin)
            self.run_case("conpty_resize", self.conpty_resize)
            self.run_case("conpty_wslenv", self.conpty_wslenv)


def resolve_exe(value: str) -> str:
    if os.path.exists(value):
        return os.path.abspath(value)
    found = shutil.which(value) or shutil.which(value + ".exe")
    if found:
        return found
    raise SystemExit(f"executable not found: {value}")


def main() -> int:
    parser = argparse.ArgumentParser(description="rwsl Windows interop pipe + ConPTY end-to-end tests")
    parser.add_argument("--rwsl", default="rwsl.exe", help="path to rwsl.exe")
    parser.add_argument("--wsl", default="wsl.exe", help="path to wsl.exe")
    parser.add_argument("--impl", choices=("rwsl", "wsl", "both"), default="rwsl", help="implementation(s) to test")
    parser.add_argument("--distro", default="Ubuntu-24.04", help="WSL distribution name")
    parser.add_argument("--mode", choices=("pipe", "conpty", "all"), default="all", help="test mode")
    parser.add_argument("--timeout", type=float, default=60.0, help="per-case timeout in seconds")
    parser.add_argument("--pywinpty-dir", default=None, help="extra sys.path directory containing pywinpty")
    parser.add_argument("--verbose", action="store_true", help="print extra details")
    args = parser.parse_args()

    if args.pywinpty_dir:
        sys.path.insert(0, args.pywinpty_dir)
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")

    exes: List[Tuple[str, str]] = []
    if args.impl in ("rwsl", "both"):
        exes.append(("rwsl", resolve_exe(args.rwsl)))
    if args.impl in ("wsl", "both"):
        exes.append(("wsl", resolve_exe(args.wsl)))

    total_passed = 0
    total_failed = 0
    for label, exe in exes:
        print(f"=== {label}: {exe} ===")
        runner = Runner(exe, args.distro, args.timeout, args.verbose)
        runner.run(args.mode)
        total_passed += runner.passed
        total_failed += runner.failed
        print(f"-- {label}: {runner.passed} passed, {runner.failed} failed --")
    print(f"SUMMARY: {total_passed} passed, {total_failed} failed")
    return 1 if total_failed else 0


if __name__ == "__main__":
    raise SystemExit(main())