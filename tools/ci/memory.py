# SPDX-License-Identifier: GPL-3.0-or-later
"""How much memory a suite takes, with every program that its tests start.

A machine that runs out of memory answers nobody any more: it is lost, and the
log of its job with it. So the suite is ended a little before that, and the job
fails with a log that says what happened.

What several programs share, such as their libraries, is counted once for each of
them, so many small programs at once look larger than they are. Whether the
suite is ended goes by what is left on the machine, where it counts once.
"""
import os
from pathlib import Path
import signal
import threading
import time

EVERY = 0.5
# MiB that have to be left for the system and for whoever watches the machine.
SPARE = 768
PAGE = os.sysconf('SC_PAGE_SIZE')


def processes(proc=Path('/proc')):
    """Parent and memory in bytes of every process."""
    found = {}
    for folder in proc.iterdir():
        if folder.name.isdigit():
            try:
                # The name in brackets may hold anything, brackets as well.
                stat = (folder / 'stat').read_text(errors='replace').rsplit(')', 1)[1].split()
            except (OSError, IndexError):
                continue
            found[int(folder.name)] = int(stat[1]), int(stat[21]) * PAGE
    return found


def family(root, found):
    """A process and all that came from it."""
    children = {}
    for pid, (parent, _) in found.items():
        children.setdefault(parent, []).append(pid)
    all_, todo = [], [root]
    while todo:
        pid = todo.pop()
        if pid in found and pid not in all_:
            all_.append(pid)
            todo += children.get(pid, [])
    return all_


def left(file=Path('/proc/meminfo')):
    """Bytes that programs can still get."""
    for line in file.read_text().splitlines():
        if line.startswith('MemAvailable:'):
            return int(line.split()[1]) * 1024
    raise ValueError(f'{file} does not say what is left')


class Watch:
    """Looks at the memory of a process and its children until it is told not to."""

    def __init__(self, pid, spare=SPARE, every=EVERY, free=left):
        self.pid, self.spare, self.every, self.free = pid, spare << 20, every, free
        self.most, self.after, self.least, self.ended = 0, 0., None, False
        self.begun, self.stop = time.monotonic(), threading.Event()
        self.thread = threading.Thread(target=self.watch, daemon=True)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *_):
        self.stop.set()
        self.thread.join()

    def watch(self):
        while True:
            self.look()
            if self.ended or self.stop.wait(self.every):
                return

    def look(self):
        found = processes()
        all_ = family(self.pid, found)
        used, free = sum(found[p][1] for p in all_), self.free()
        if used > self.most:
            self.most, self.after = used, time.monotonic() - self.begun
        self.least = free if self.least is None else min(self.least, free)
        if free < self.spare and all_:
            self.ended = True
            for pid in all_:
                try:
                    os.kill(pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass

    def __str__(self):
        text = (f'Highest memory use: {self.most >> 20} MiB after {self.after:.0f} s, with '
                f'at least {(self.least or 0) >> 20} MiB left on the machine')
        if self.ended:
            text += '. The run was ended before the machine had none'
        return text
