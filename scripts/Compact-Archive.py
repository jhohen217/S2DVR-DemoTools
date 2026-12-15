"""Desktop controls for the native S2DVR round-clip writer."""
import argparse
import calendar
import ctypes
from ctypes import wintypes
import json
import msvcrt
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

MONTHS = {label.lower(): n for n in range(1, 13) for label in (calendar.month_name[n], calendar.month_abbr[n])}


def dated_folders(root):
    folders = []
    for folder in root.iterdir():
        match = re.fullmatch(r"([a-zA-Z]+)[ _-]*(20[0-9]{2}|[0-9]{2})", folder.name)
        if not match or not folder.is_dir() or folder.is_symlink():
            continue
        month, year = MONTHS.get(match[1].lower()), int(match[2])
        if month:
            folders.append((year + 2000 if year < 100 else year, month, folder.name, folder))
    return [item[-1] for item in sorted(folders)]


def read_keys(state):
    pause = state / "pause"
    stop = state / "stop"
    while msvcrt.kbhit():
        key = msvcrt.getwch().lower()
        if key == "\r":
            if pause.exists():
                pause.unlink(missing_ok=True)
            else:
                pause.touch()
        if key == "q":
            stop.touch()


class ConsoleProgress:
    def __init__(self):
        self.handle = None
        self.drawn = False

    def __enter__(self):
        if sys.stdout.isatty():
            kernel = ctypes.windll.kernel32
            handle = wintypes.HANDLE(msvcrt.get_osfhandle(sys.stdout.fileno()))
            mode = wintypes.DWORD()
            if kernel.GetConsoleMode(handle, ctypes.byref(mode)) and kernel.SetConsoleMode(handle, mode.value | 0x0005):
                self.handle = handle
                self.original_mode = mode
        return self

    def __exit__(self, *_):
        if self.handle is not None:
            if self.drawn:
                print(flush=True)
            ctypes.windll.kernel32.SetConsoleMode(self.handle, self.original_mode)

    def update(self, row, show_host=False):
        current, total = row['folder_checked'], row['total']
        eta = ''
        if 'queue_eta_seconds' in row:
            seconds = row['queue_eta_seconds']
            eta = ' | Queue ETA pending'
            if seconds is not None:
                hours, minutes = divmod((seconds + 59) // 60, 60)
                days, hours = divmod(hours, 24)
                duration = f'{hours}h {minutes:02d}m' if hours or days else f'{minutes}m'
                if days:
                    duration = f'{days}d {duration}'
                eta = f' | Queue ETA ~{duration}'
        heading = (f"{row['status']} {row['folder']} | {current:,}/{total:,} handled | "
                   f"{row['remaining']:,} left | {row['demos_per_second']:.2f} demos/s | {row['errors']} errors{eta}")
        details = (f" | {row['compacted']:,} replaced | {row['skipped']:,} skipped | batch {row.get('batch_size', 1)} | "
                   f"{row['bytes_saved']/1e9:.2f} GB saved")
        if show_host:
            details = f" | {row['host']}" + details
        if self.handle is None:
            print(heading + details, flush=True)
            return

        columns = max(1, shutil.get_terminal_size().columns - 1)
        if len(heading) > columns:
            heading = (f"{row['folder']} {row['status']} {current:,}/{total:,} | "
                       f"{row['demos_per_second']:.2f}/s | {row['errors']} errors{eta}")
        if eta and len(heading) > columns:
            heading = f"{eta[3:]} | {row['folder']} {row['status']} | {current:,}/{total:,}"
        line = heading
        for detail in details.split(' | ')[1:]:
            if len(line) + len(detail) + 3 > columns:
                break
            line += ' | ' + detail

        fraction = current / total if total else 0
        percent = f"{fraction:.1%}" if total else "0%"
        if columns >= 60:
            percent += " of folder (includes skips)"
        width = max(0, min(48, columns - len(percent) - 3))
        filled = int(width * fraction)
        bar = '[' + '#' * filled + '-' * (width - filled) + '] ' + percent
        up = '\x1b[1A' if self.drawn else ''
        print(f"{up}\r\x1b[2K{line[:columns]}\n\r\x1b[2K{bar[:columns]}\r", end='', flush=True)
        self.drawn = True


def queue_busy(state):
    with (state / "queue.lock").open("a+b") as lock:
        lock.seek(0)
        try:
            msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError:
            return True
        lock.seek(0)
        msvcrt.locking(lock.fileno(), msvcrt.LK_UNLCK, 1)
        return False


def follow(state, progress, worker=None, interactive=True):
    last_update = None
    while True:
        exited = worker is not None and worker.poll() is not None
        if interactive and not exited:
            read_keys(state)
        try:
            row = json.loads((state / "status.json").read_text(encoding="utf-8"))
        except (ValueError, OSError):
            if exited:
                return
            time.sleep(0.1)
            continue
        if worker is None or row["pid"] == worker.pid:
            if row["updated_at"] != last_update:
                progress.update(row, show_host=worker is None)
                last_update = row["updated_at"]
            if row["status"] == "Finished" or row["status"].startswith("Stopped"):
                return
        if exited:
            return
        time.sleep(0.1)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", required=True, type=Path)
    parser.add_argument("--in-place", action="store_true", help="Allow verified replacement of round clips")
    parser.add_argument("--state", default=Path(__file__).parent / "Archive progress", type=Path)
    parser.add_argument("--non-interactive", action="store_true")
    parser.add_argument("--limit", type=int, default=0)
    parser.add_argument("--list", action="store_true")
    args = parser.parse_args()
    folders = dated_folders(args.root)
    if args.list or args.non_interactive or not folders:
        print("Month order: " + " -> ".join(folder.name for folder in folders), flush=True)
    if args.list or not folders:
        return
    if not args.in_place:
        parser.error("use --in-place to compact the listed round clips")
    args.state.mkdir(parents=True, exist_ok=True)
    # Probe only. The EXE holds the exclusive lock throughout the entire queue.
    with ConsoleProgress() as progress:
        if queue_busy(args.state):
            if args.non_interactive:
                raise SystemExit("An archive job is already running.")
            follow(args.state, progress)
            return
        writer = Path(__file__).with_name("s2dvr-writer.exe")
        command = [writer, "compact", "--in-place", "--state", args.state,
                   "--limit", str(args.limit), "--quiet", *folders]
        with subprocess.Popen(command) as worker:
            follow(args.state, progress, worker, not args.non_interactive)
            raise SystemExit(worker.wait())


if __name__ == "__main__":
    main()
