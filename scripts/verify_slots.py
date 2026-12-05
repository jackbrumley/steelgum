"""Limit how many verify.py runs build at the same time on one machine.

Several agent sessions verify at once, and each full run builds four Cargo
workspaces. Too many together exhaust memory, so each run first claims one of
a fixed number of slots. A slot is a file, slot-N, in a folder that every
session of the user on the machine shares. It records who holds it, so a slot
left behind by a process that died is found and freed.
"""

from contextlib import contextmanager
from dataclasses import dataclass
import datetime
import json
import os
from pathlib import Path
import re
import signal
import sys
import tempfile
import time


DEFAULT_SLOTS = 4
SLOTS_VARIABLE = "STEELGUM_VERIFY_SLOTS"
POLL_SECONDS = 5
# A slot file is created empty and then written. One still empty or unreadable
# after this long belongs to a writer that died between the two steps.
UNREADABLE_GRACE_SECONDS = 30
SCAN_LOCK_NAME = "scan.lock"
POSITIVE_INTEGER = re.compile(r"[1-9][0-9]*")


class SlotError(RuntimeError):
    """The slot limit cannot be applied: a bad setting or an unusable folder."""


def parse_slot_count(text, source):
    """A slot count is a positive whole number. Anything else is an error."""
    if POSITIVE_INTEGER.fullmatch(text) is None:
        raise SlotError(f"{source} must be a positive whole number of verify slots, got {text!r}")
    return int(text)


def slot_count(requested, environment):
    """--slots wins, then STEELGUM_VERIFY_SLOTS, then the default."""
    if requested is not None:
        return requested
    if SLOTS_VARIABLE in environment:
        return parse_slot_count(environment[SLOTS_VARIABLE], SLOTS_VARIABLE)
    return DEFAULT_SLOTS


def require_ci_for_no_slot(environment):
    """GitHub runners never share a machine, so only CI may skip the limit."""
    if environment.get("CI") != "true":
        raise SlotError(
            "--no-slot is only for CI runners, which do not share a machine, and CI is not "
            "'true' here. Run without --no-slot, or use --slots N to change the limit.")


def default_directory():
    """The folder every session of this user on this machine shares.

    POSIX uses a fixed /tmp path, not tempfile.gettempdir(): sandboxed agent
    sessions often set TMPDIR to a private folder, which would give each one
    its own slots. The user ID in the name keeps users apart. On Windows the
    temporary folder is already per user (%LOCALAPPDATA%\\Temp by default).
    """
    if os.name == "nt":
        return Path(tempfile.gettempdir()) / "steelgum-verify-slots"
    return Path("/tmp") / f"steelgum-verify-slots-{os.getuid()}"


def prepare_directory(directory):
    """Create the folder, and on POSIX refuse one another user could tamper with."""
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    if os.name == "nt":
        return
    status = os.lstat(directory)
    if directory.is_symlink() or status.st_uid != os.getuid() or status.st_mode & 0o077:
        raise SlotError(
            f"{directory} must be a folder owned by you with mode 700. Remove it and run "
            "verify.py again.")


# Process identity -----------------------------------------------------------

@dataclass(frozen=True)
class Probe:
    """What the system says about a process ID right now. `start` is None when
    the platform cannot report a start time."""
    running: bool
    start: int | None


def probe(pid):
    if os.name == "nt":
        return _probe_windows(pid)
    if Path("/proc/self/stat").exists():
        return _probe_linux(pid)
    return _probe_posix(pid)


def _probe_linux(pid):
    """Field 22 of /proc/PID/stat is the start time in clock ticks after boot.
    The command name in field 2 may contain spaces, so split after its ')'."""
    try:
        text = Path(f"/proc/{pid}/stat").read_text(encoding="utf-8")
    except FileNotFoundError:
        return Probe(running=False, start=None)
    fields = text[text.rindex(")") + 2:].split()
    return Probe(running=True, start=int(fields[19]))


def _probe_posix(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return Probe(running=False, start=None)
    except PermissionError:
        # The process exists but belongs to another user.
        pass
    return Probe(running=True, start=None)


def _probe_windows(pid):
    """OpenProcess, then the exit code and creation time. os.kill would end the
    process on Windows, so it cannot test liveness there."""
    import ctypes
    from ctypes import wintypes

    query_limited_information = 0x1000
    still_active = 259
    access_denied = 5
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    handle = kernel32.OpenProcess(query_limited_information, False, pid)
    if not handle:
        running = ctypes.get_last_error() == access_denied
        return Probe(running=running, start=None)
    try:
        exit_code = wintypes.DWORD()
        if not kernel32.GetExitCodeProcess(handle, ctypes.byref(exit_code)):
            raise SlotError(f"could not read the exit code of process {pid}: "
                            f"{ctypes.WinError(ctypes.get_last_error())}")
        if exit_code.value != still_active:
            return Probe(running=False, start=None)
        times = [wintypes.FILETIME() for _ in range(4)]
        if not kernel32.GetProcessTimes(handle, *(ctypes.byref(entry) for entry in times)):
            raise SlotError(f"could not read the start time of process {pid}: "
                            f"{ctypes.WinError(ctypes.get_last_error())}")
        creation = times[0]
        return Probe(running=True, start=(creation.dwHighDateTime << 32) | creation.dwLowDateTime)
    finally:
        kernel32.CloseHandle(handle)


def holder_running(record):
    """A recorded holder still runs when its PID is alive and, where both start
    times are known, the process is the same one and not a reused PID."""
    current = probe(record["pid"])
    if not current.running:
        return False
    recorded = record["process_start"]
    return recorded is None or current.start is None or recorded == current.start


# Slot files -----------------------------------------------------------------

def slot_path(directory, number):
    return directory / f"slot-{number}"


def own_record(command):
    return {
        "pid": os.getpid(),
        "process_start": probe(os.getpid()).start,
        "started": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
        "cwd": os.getcwd(),
        "command": command,
    }


def read_record(path):
    """The holder record, or None when the file is missing. Raises ValueError
    for a file that is not a complete record."""
    try:
        text = path.read_text(encoding="utf-8")
    except FileNotFoundError:
        return None
    record = json.loads(text)
    if not isinstance(record, dict) or not isinstance(record.get("pid"), int):
        raise ValueError("no process ID")
    for field in ("process_start", "cwd"):
        if field not in record:
            raise ValueError(f"no {field}")
    return record


@contextmanager
def scan_lock(directory):
    """Hold an OS file lock while inspecting and claiming slots, so two runs
    never free and claim the same stale slot. The OS drops the lock when its
    holder dies, so the lock itself cannot go stale."""
    descriptor = os.open(directory / SCAN_LOCK_NAME, os.O_RDWR | os.O_CREAT, 0o600)
    try:
        if os.name == "nt":
            import msvcrt
            while True:
                try:
                    msvcrt.locking(descriptor, msvcrt.LK_NBLCK, 1)
                    break
                except OSError:
                    time.sleep(0.05)
            try:
                yield
            finally:
                os.lseek(descriptor, 0, os.SEEK_SET)
                msvcrt.locking(descriptor, msvcrt.LK_UNLCK, 1)
        else:
            import fcntl
            fcntl.flock(descriptor, fcntl.LOCK_EX)
            try:
                yield
            finally:
                fcntl.flock(descriptor, fcntl.LOCK_UN)
    finally:
        os.close(descriptor)


def _write_new(path, record):
    """Create the slot file atomically: O_EXCL fails if it already exists."""
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(descriptor, "w", encoding="utf-8") as slot:
        json.dump(record, slot)


def _holder_of(path, output):
    """The cwd of a live holder, or None after removing a stale slot file."""
    try:
        record = read_record(path)
    except ValueError as error:
        age = time.time() - path.stat().st_mtime
        if age < UNREADABLE_GRACE_SECONDS:
            return "(slot being written)"
        path.unlink()
        output(f"Removed unreadable verify slot {path.name} ({error}).")
        return None
    if record is None:
        return None
    if holder_running(record):
        return record["cwd"]
    path.unlink()
    output(f"Removed stale verify slot {path.name}: process {record['pid']} "
           f"from {record['cwd']} is no longer running.")
    return None


def try_claim(directory, count, record, output):
    """Claim the lowest free slot. Returns (number, []) or (None, holder cwds)."""
    holders = []
    with scan_lock(directory):
        for number in range(1, count + 1):
            path = slot_path(directory, number)
            holder = _holder_of(path, output)
            if holder is not None:
                holders.append(holder)
                continue
            _write_new(path, record)
            return number, []
    return None, holders


def release(directory, number, output):
    """Remove our slot file, unless someone else's record has replaced it."""
    path = slot_path(directory, number)
    with scan_lock(directory):
        try:
            record = read_record(path)
        except ValueError as error:
            output(f"Left verify slot {path.name} in place: it is not our record ({error}).")
            return
        if record is None or record["pid"] != os.getpid():
            output(f"Verify slot {path.name} was no longer ours when this run ended.")
            return
        path.unlink()


def wait_for_slot(directory, count, command, output, sleep=time.sleep,
                  poll_seconds=POLL_SECONDS, clock=time.monotonic):
    prepare_directory(directory)
    record = own_record(command)
    began = clock()
    waiting = False
    while True:
        number, holders = try_claim(directory, count, record, output)
        if number is not None:
            if waiting:
                output(f"Took verify slot {number} of {count} after {clock() - began:.0f} s.")
            else:
                output(f"Took verify slot {number} of {count}.")
            return number
        if not waiting:
            output(f"Waiting for a verify slot ({len(holders)} in use: {', '.join(holders)})")
            waiting = True
        sleep(poll_seconds)


@contextmanager
def exit_on_termination():
    """Turn SIGTERM (and SIGHUP on POSIX) into SystemExit, so `finally` blocks
    release the slot. Ctrl+C already raises KeyboardInterrupt."""
    def stop(signum, _frame):
        raise SystemExit(128 + signum)

    names = ("SIGTERM", "SIGHUP")
    previous = {}
    for name in names:
        number = getattr(signal, name, None)
        if number is not None:
            previous[number] = signal.signal(number, stop)
    try:
        yield
    finally:
        for number, handler in previous.items():
            signal.signal(number, handler)


@contextmanager
def held_slot(count, directory=None, output=None):
    """Wait for a slot, hold it for the body, and release it however it ends."""
    directory = default_directory() if directory is None else directory
    output = output or (lambda message: print(message, flush=True))
    command = " ".join(sys.argv)
    with exit_on_termination():
        number = wait_for_slot(directory, count, command, output)
        try:
            yield number
        finally:
            release(directory, number, output)
