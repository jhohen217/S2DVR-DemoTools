"""Compare two parser builds on local .dem clips. Requires Python 3.11+ and duckdb."""
import argparse
from datetime import datetime
import hashlib
from pathlib import Path
import re
from shutil import copy2
from statistics import median
import subprocess
import tempfile
import time

import duckdb


def snapshot(root):
    output = root / "output"
    files = {}
    for path in output.rglob("*.s2r"):
        with path.open("rb") as stream:
            files[path.relative_to(output)] = hashlib.file_digest(stream, "sha256").hexdigest()

    tables = {}
    for path in output.rglob("*.duckdb"):
        with duckdb.connect(str(path), read_only=True) as db:
            for (name,) in db.execute("SHOW TABLES").fetchall():
                query = db.execute('SELECT * FROM "' + name.replace('"', '""') + '"')
                columns = tuple((desc[0], str(desc[1])) for desc in query.description)
                keep = [i for i, (col, _) in enumerate(columns)
                        if col not in {"created_at", "written_at", "applied_at", "last_updated"}]
                # Preserve duplicate rows. Parallel writes can change their physical order.
                rows = (tuple(row[i] for i in keep) for row in query.fetchall())
                tables[path.relative_to(output), name] = columns, sorted(rows, key=repr)
    if not files or not any(rows for (_, name), (_, rows) in tables.items() if name == "kill_collections"):
        raise RuntimeError("Expected both highlight collections and S2R output")
    return files, tables


def measure(binary, folder, source, config):
    folder.mkdir()
    parser = copy2(binary, folder / "s2dvr-parser.exe")
    (folder / "config.ini").write_text(config, encoding="utf-8")
    start = time.perf_counter()
    run = subprocess.run([parser, source], cwd=folder, stdin=subprocess.DEVNULL,
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                         encoding="utf-8", errors="replace")
    elapsed = time.perf_counter() - start
    processed = re.search(r"Demos processed successfully: (\d+)", run.stdout)
    if (run.returncode or "Demos failed: 0" not in run.stdout or not processed
            or int(processed[1]) != len(list(source.glob("*.dem")))):
        raise RuntimeError(run.stdout[-3000:])

    writes = []
    for stamp, event in re.findall(r"^\[([0-9: .-]+)\] \[INFO\] (Starting DuckDB write phase|DuckDB write phase completed)",
                                   run.stdout, re.MULTILINE):
        instant = datetime.fromisoformat(stamp)
        if event.startswith("Starting"):
            write_start = instant
        else:
            writes.append((instant - write_start).total_seconds())
    if not writes:
        raise RuntimeError("Missing DuckDB write timings")
    return (elapsed, sum(writes)), snapshot(folder)


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("input", type=Path, help="One clip or a folder containing .dem clips")
    args.add_argument("--baseline", required=True, type=Path)
    args.add_argument("--candidate", default=Path("dist/windows-x64/s2dvr-parser.exe"), type=Path)
    args.add_argument("--runs", type=int, default=3)
    options = args.parse_args()
    clips = sorted(options.input.glob("*.dem")) if options.input.is_dir() else [options.input]
    if options.runs < 1 or not clips or any(p.suffix.lower() != ".dem" for p in clips):
        args.error("Supply at least one .dem clip and a positive run count")
    config = """[Paths]
ParserOutput = ./output
ram_unzip = true
[Parser]
process_tick_data = true
PadTicks = 0
TrackAllPlayers = 1
Aces = true
Quads = true
Triples = true
Multi = true
Doubles = true
Singles = true
[Downloader]
batch_size = 32
[Batch]
threads = 2
autoclose = 1
"""
    builds = [("baseline", options.baseline), ("candidate", options.candidate)]
    timings = {name: [] for name, _ in builds}
    expected = None
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp) / "clips"
        source.mkdir()
        for clip in clips:
            copy2(clip, source)
        for i in range(options.runs):
            for name, binary in builds[::1 if i % 2 == 0 else -1]:
                times, actual = measure(binary, Path(tmp) / f"{name}-{i}", source, config)
                timings[name].append(times)
                print(f"{name} {i+1}   wall {times[0]:.3f}s   writes {times[1]:.3f}s", flush=True)
                if expected is None:
                    expected = actual
                for label, left, right in zip(("S2R", "table"), expected, actual):
                    for key in left.keys() | right.keys():
                        if left.get(key) != right.get(key):
                            raise RuntimeError(f"{name} run {i+1} differs in {label} {key}")
    files, tables = expected
    rows = sum(len(data) for _, data in tables.values())
    print(f"Matched {len(files)} S2R files and {rows} rows in {len(tables)} tables excluding run timestamps")
    for name, samples in timings.items():
        wall, writes = map(median, zip(*samples))
        print(f"{name} median   wall {wall:.3f}s   writes {writes:.3f}s")


if __name__ == "__main__":
    main()
