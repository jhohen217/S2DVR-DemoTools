"""Exercise the staged Windows tools on one local legacy match. Leaves the input untouched."""
import argparse
import csv
import os
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").digest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("match", type=Path)
    parser.add_argument("--round", type=int, required=True)
    parser.add_argument("--tools", type=Path, default=Path("dist/windows-x64"))
    parser.add_argument("--baseline", type=Path, help="Previous s2dvr-upgrade.exe for comparison")
    parser.add_argument("--light", nargs=3, metavar=("DONOR", "ENTITY", "TICK"),
                        help="Roundtrip a same-schema static light through the upgraded clip")
    parser.add_argument("--weapon-inspect", nargs=2, metavar=("PAWN", "TICK"), type=int,
                        help="Test a known idle window on the upgraded round")
    parser.add_argument("--weapon-switch", nargs=4, metavar=("PAWN", "TICK", "WEAPON", "UNTIL"), type=int,
                        help="Test a known inventory change and return on the upgraded round")
    args = parser.parse_args()
    tools = args.tools.resolve()
    source = args.match.resolve()
    before = digest(source)
    os.environ.pop("S2DVR_VERSION_UPGRADE", None)
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp)

        def run(program, *argv):
            subprocess.run([program, *argv], cwd=folder, check=True, stdin=subprocess.DEVNULL)

        writer = tools / "s2dvr-writer.exe"
        upgrade = tools / "s2dvr-upgrade.exe"
        trim = ["trim", source, "--round", str(args.round)]
        run(writer, *trim, "-o", "raw.dem")
        run(upgrade, *trim, "--upgrade", "-o", "combined.dem")
        run(writer, *trim, "--upgrade", "-o", "writer.dem")
        run(tools / "s2dvr-parser.exe", "fetch", "--help")
        run(upgrade, "raw.dem", "--verify", "-o", "converted.dem")
        run(tools / "s2dvr-parser.exe", "upgrade", "raw.dem", "--out", "receipt")
        run(upgrade, "verify", "combined.dem", "--roundtrip-limit", "2000")
        if args.weapon_inspect:
            pawn, tick = map(str, args.weapon_inspect)
            request = ["weapon-inspect", "combined.dem", "--entity", pawn]
            run(writer, *request, "--list")
            for exe, name in ((writer, "edited.dem"), (tools / "s2dvr-parser.exe", "alias.dem")):
                run(exe, *request, "--tick", tick, "-o", name)
            edited = digest(folder / "edited.dem")
            if edited == digest(folder / "combined.dem") or edited != digest(folder / "alias.dem"):
                raise RuntimeError("Expected identical inspection edits from both entry points")
            run(writer, "verify", "edited.dem")
            run(writer, "roundtrip", "edited.dem")
            # A normal lead-in should reproduce the exact start and duration of a direct edit.
            start = int(tick)
            end = min(32, json.loads(subprocess.check_output(
                [writer, *request, "--tick", tick, "--duration-ticks", "32", "-o", "direct.dem"],
                cwd=folder, stdin=subprocess.DEVNULL))[0]["end"] - start)
            if end >= 5:
                frame_args = [*request, "--tick", str(start + 4), "--inspect-frames", f"4:{end}", "--fps", "64"]
                run(writer, *frame_args, "-o", "window.dem")
                if digest(folder / "window.dem") != digest(folder / "direct.dem"):
                    raise RuntimeError("Normal inspect lead-in differs from the direct edit")
                report = json.loads(subprocess.check_output(
                    [tools / "s2dvr-parser.exe", *frame_args, "--lead-in-ticks", "2", "-o", "fast.dem"],
                    cwd=folder, stdin=subprocess.DEVNULL))[0]
                capture = report["capture"]
                if (report["start"], capture["start"], capture["end_exclusive"], capture["lead_in_rate"]) != (
                        start + 2, start + 4, start + end, 2.0):
                    raise RuntimeError("Incorrect accelerated inspect interval")
                run(writer, "verify", "fast.dem")
                run(writer, "roundtrip", "fast.dem")
        if args.weapon_switch:
            pawn, tick, weapon, until = args.weapon_switch
            request = ["weapon-switch", "combined.dem", "--entity", str(pawn), "--tick", str(tick)]
            options = json.loads(subprocess.check_output([writer, *request, "--list"], cwd=folder))
            choice = next(item for item in options["choices"] if item["weapon"] == weapon)
            request += ["--weapon", str(weapon)]
            for tool, name in ((writer, "switch.dem"), (tools / "s2dvr-parser.exe", "alias-switch.dem")):
                run(tool, *request, "--until", str(until), "-o", name)
            if digest(folder / "switch.dem") != digest(folder / "alias-switch.dem"):
                raise RuntimeError("Switch edits differ between entry points")
            run(writer, "verify", "switch.dem")
            run(writer, "roundtrip", "switch.dem")
            run(writer, "weapon-timeline", "switch.dem", "-o", "switched.csv")
            with (folder / "switched.csv").open(newline="") as stream:
                actual = [(int(row["tick"]), row["weapon_entity"]) for row in csv.DictReader(stream)
                          if row["pawn_entity"] == str(pawn) and tick <= int(row["tick"]) <= until]
            if actual != [(tick, str(weapon)), (until, str(options["original"]))]:
                raise RuntimeError(f"Unexpected active weapon history {actual}")
            if until > choice["ready"] + 2:
                report = json.loads(subprocess.check_output(
                    [writer, "weapon-inspect", "switch.dem", "--entity", str(pawn),
                     "--tick", str(choice["ready"] + 1), "-o", "switch-inspect.dem"], cwd=folder))[0]
                if report["weapon_entity"] != weapon or report["end"] > until:
                    raise RuntimeError("Inspection did not respect the switch interval")
            for invalid in (choice["earliest_return"] - 1, choice["latest_return"] + 1):
                result = subprocess.run([writer, *request, "--until", str(invalid), "-o", "invalid.dem"],
                                        cwd=folder, capture_output=True)
                if result.returncode == 0 or (folder / "invalid.dem").exists():
                    raise RuntimeError("An invalid return tick produced an output")
        for action in ("snapshot", "inject"):
            run(writer, "light", action, "--help")
        if args.light:
            donor, entity, tick = args.light
            donor = Path(donor).resolve()
            run(writer, "light", "snapshot", donor, entity, tick, "donor.json")
            report = json.loads(subprocess.check_output(
                [writer, "light", "inject", "combined.dem", donor, "donor.json", "lit.dem"],
                cwd=folder, stdin=subprocess.DEVNULL))
            run(writer, "verify", "lit.dem")
            run(writer, "roundtrip", "lit.dem")
            run(writer, "light", "snapshot", "lit.dem", str(report["new_entity"]), tick, "readback.json")
            original, restored = (json.loads((folder / f).read_bytes()) for f in ("donor.json", "readback.json"))
            for key in ("class_id", "serial", "unknown", "baseline"):
                if original[key] != restored[key]:
                    raise RuntimeError(f"Injected light differs in {key}")
            for left, right in zip(original["fields"], restored["fields"], strict=True):
                if left["name"] == "m_nHierarchyId":
                    if left["path"] != right["path"] or right["value"] != f'U32({report["new_entity"]})':
                        raise RuntimeError("Light hierarchy was not remapped")
                elif left != right:
                    raise RuntimeError(f'Injected light differs at {left["path"]}')
        outputs = ["combined.dem", "writer.dem", "converted.dem", "receipt/candidate.dem"]
        # Exercise the binary pipe with both a legacy clip and a verified pass-through.
        for name in ("raw.dem", "converted.dem"):
            output = f"pipe-{name}"
            with (folder / name).open("rb") as src, (folder / output).open("wb") as dst:
                subprocess.run([upgrade, "convert-stdio", "2"], cwd=folder, check=True, stdin=src, stdout=dst)
            outputs.append(output)
        if args.baseline:
            baseline = args.baseline.resolve()
            run(baseline, *trim, "-o", "reference.dem")
            if digest(folder / "reference.dem") != digest(folder / "raw.dem"):
                raise RuntimeError("Trim differs from the previous build")
            run(baseline, "reference.dem", "--verify", "-o", "expected.dem")
            outputs.append("expected.dem")
        if len({digest(folder / path) for path in outputs}) != 1:
            raise RuntimeError("Conversion paths produced different demo bytes")
        if digest(source) != before:
            raise RuntimeError("Input changed")
        print("Verified staged suite and matching output hashes")


if __name__ == "__main__":
    main()
