"""Exercise the staged Windows tools on one local legacy match. Leaves the input untouched."""
import argparse
import csv
import hashlib
import os
import json
from pathlib import Path
import subprocess
import tempfile


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").digest()


def split_header(path):
    """Return the plain file header and all following frames, excluding file offsets."""
    data = path.read_bytes()
    pos = 16

    def varint():
        nonlocal pos
        value = 0
        for shift in range(0, 70, 7):
            byte = data[pos]
            pos += 1
            value |= (byte & 127) << shift
            if byte < 128:
                return value
        raise ValueError("Invalid demo frame varint")

    if varint() != 1:
        raise ValueError("Expected an uncompressed DEM_FileHeader")
    varint()  # tick
    size = varint()
    return data[pos:pos + size], data[pos + size:]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("match", type=Path)
    parser.add_argument("--round", type=int, required=True)
    parser.add_argument("--tools", type=Path, default=Path("dist/windows-x64"))
    parser.add_argument("--baseline", type=Path, help="Previous s2dvr-upgrade.exe for comparison")
    parser.add_argument("--baseline-writer", type=Path,
                        help="Compare requested animation reports and demo bytes with this older writer")
    parser.add_argument("--light", nargs=3, metavar=("DONOR", "ENTITY", "TICK"),
                        help="Roundtrip a same-schema static light through the upgraded clip")
    parser.add_argument("--weapon-inspect", nargs=2, metavar=("PAWN", "TICK"), type=int,
                        help="Test a known idle window on the upgraded round")
    parser.add_argument("--weapon-switch", nargs=4, metavar=("PAWN", "TICK", "WEAPON", "UNTIL"), type=int,
                        help="Test a known inventory change and return on the upgraded round")
    parser.add_argument("--check-map", action="store_true",
                        help="Check source map provenance using a stock legacy recording with a Workshop mapping")
    args = parser.parse_args()
    tools = args.tools.resolve()
    source = args.match.resolve()
    before = digest(source)
    os.environ.pop("S2DVR_VERSION_UPGRADE", None)
    os.environ.pop("S2DVR_LEGACY_MODELS", None)
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp)

        def run(program, *argv):
            subprocess.run([program, *argv], cwd=folder, check=True, stdin=subprocess.DEVNULL)

        writer = tools / "s2dvr-writer.exe"
        parser_exe = tools / "s2dvr-parser.exe"
        upgrade = tools / "s2dvr-upgrade.exe"

        def read_json(program, *argv):
            return json.loads(subprocess.check_output(
                [program, *argv], cwd=folder, stdin=subprocess.DEVNULL))

        def verify_demo(name):
            run(writer, "verify", name)
            run(writer, "roundtrip", name)

        def compare_edit(name, *argv):
            report = read_json(writer, *argv, "-o", name)
            expected = digest(folder / name)
            if expected == digest(folder / argv[1]):
                raise RuntimeError(f"{name} was not edited")
            executables = [("alias", parser_exe)]
            if args.baseline_writer:
                executables.append(("baseline", args.baseline_writer.resolve()))
            for prefix, tool in executables:
                other = f"{prefix}-{name}"
                if read_json(tool, *argv, "-o", other) != report or digest(folder / other) != expected:
                    raise RuntimeError(f"{name} differs for {tool}")
            verify_demo(name)
            return report

        trim = ["trim", source, "--round", str(args.round)]
        run(writer, *trim, "-o", "raw.dem")
        run(upgrade, *trim, "--upgrade", "-o", "combined.dem")
        run(writer, *trim, "--upgrade", "-o", "writer.dem")
        run(parser_exe, "fetch", "--help")
        run(upgrade, "raw.dem", "--verify", "-o", "converted.dem")
        run(parser_exe, "upgrade", "raw.dem", "--out", "receipt")
        run(upgrade, "verify", "combined.dem", "--roundtrip-limit", "2000")
        if args.check_map:
            release = (Path(__file__).resolve().parents[1] / "VERSION").read_text().strip()
            trimmed = read_json(upgrade, "metadata", "raw.dem")
            if trimmed["trim_version"] != release or trimmed["upgrade_version"] is not None:
                raise RuntimeError("Incorrect version metadata after trimming")
            origin = read_json(upgrade, "map-version", "raw.dem")
            if origin["custom_map"] or not origin["workshop_id"]:
                raise RuntimeError("Choose a stock map with a historical Workshop version")
            for path in ("converted.dem", "combined.dem", "writer.dem", "receipt/candidate.dem"):
                meta = read_json(upgrade, "metadata", path)
                if (meta["trim_version"], meta["upgrade_version"], meta["model_repair_version"]) != (release, release, None):
                    raise RuntimeError(f"{path} lost the trim or upgrade version")
                info = read_json(upgrade, "map-version", path)
                if any(info[key] != origin[key] for key in ("map", "lookup_patch", "workshop_id")):
                    raise RuntimeError(f"{path} lost the original map identity")
                if info["header_patch"] != origin["lookup_patch"] or info["server_protocol"] != 14155:
                    raise RuntimeError(f"{path} did not select the historical map by default")
            run(writer, "trim", "converted.dem", "--round", str(args.round), "-o", "retrim.dem")
            if read_json(upgrade, "metadata", "retrim.dem") != read_json(upgrade, "metadata", "converted.dem"):
                raise RuntimeError("Re-trimming lost the original map or upgrade version")
            run(upgrade, "converted.dem", "--verify", "-o", "again.dem")
            run(upgrade, "raw.dem", "--no-map-compat", "-o", "current.dem")
            current = read_json(upgrade, "map-version", "current.dem")
            if current["header_patch"] != current["server_protocol"] or current["lookup_patch"] != origin["lookup_patch"]:
                raise RuntimeError("Current-map override changed recording metadata")
            run(upgrade, "map-version", "current.dem", "-o", "playback.dem")
            if len({digest(folder / name) for name in ("converted.dem", "again.dem", "playback.dem")}) != 1:
                raise RuntimeError("Playback conversion was not idempotent")
            subprocess.run([upgrade, "raw.dem", "--verify", "-o", "legacy-models.dem"],
                           cwd=folder, check=True, stdin=subprocess.DEVNULL,
                           env={**os.environ, "S2DVR_LEGACY_MODELS": "1"})
            audit = read_json(upgrade, "repair-models", "legacy-models.dem")
            if audit["stale_paths"]:
                read_json(upgrade, "repair-models", "legacy-models.dem", "-o", "fixed.dem")
                expected = read_json(upgrade, "metadata", "converted.dem")
                expected["model_repair_version"] = release
                if read_json(upgrade, "metadata", "fixed.dem") != expected:
                    raise RuntimeError("Model repair lost the original versions")
                fresh_header, fresh_frames = split_header(folder / "converted.dem")
                fixed_header, fixed_frames = split_header(folder / "fixed.dem")
                if fixed_frames != fresh_frames or not fixed_header.startswith(fresh_header):
                    raise RuntimeError("Model repair changed more than the repair stamp and offsets")
                fixed_hash = digest(folder / "fixed.dem")
                if read_json(upgrade, "repair-models", "fixed.dem")["stale_paths"]:
                    raise RuntimeError("Model repair left retired registrations")
                for src, dst in [("fixed.dem", "redundant.dem"), ("legacy-models.dem", "fixed.dem")]:
                    if subprocess.run([upgrade, "repair-models", src, "-o", dst],
                                      cwd=folder, capture_output=True).returncode == 0:
                        raise RuntimeError(f"Unexpected model repair success for {src} -> {dst}")
                if (folder / "redundant.dem").exists() or digest(folder / "fixed.dem") != fixed_hash:
                    raise RuntimeError("Rejected model repair changed the output")
            # A real compatibility pair still needs a valid source marker in automatic mode.
            converted = (folder / "converted.dem").read_bytes()
            marker = b"S2MV\x01"
            if marker not in converted[:1024]:
                raise RuntimeError("Missing playback header marker")
            damaged = folder / "damaged.dem"
            damaged.write_bytes(converted.replace(marker, b"S2MV\x02", 1))
            if subprocess.run([upgrade, "verify", damaged], cwd=folder, capture_output=True).returncode == 0:
                raise RuntimeError("Unmarked protocol mismatch accepted")
            run(upgrade, "verify", "converted.dem")
            run(writer, "verify", "converted.dem")
            run(upgrade, "verify", "playback.dem", "--map-compat")
            copy = read_json(upgrade, "map-version", "playback.dem")
            if copy["header_patch"] != origin["header_patch"] or copy["server_protocol"] != info["server_protocol"]:
                raise RuntimeError("Playback copy did not retain the expected patch pair")
        if args.weapon_inspect:
            pawn, tick = map(str, args.weapon_inspect)
            request = ["weapon-inspect", "combined.dem", "--entity", pawn]
            run(writer, *request, "--list")
            compare_edit("edited.dem", *request, "--tick", tick)
            # A normal lead-in should reproduce the exact start and duration of a direct edit.
            start = int(tick)
            direct = read_json(writer, *request, "--tick", tick, "--duration-ticks", "32", "-o", "direct.dem")
            end = min(32, direct[0]["end"] - start)
            if end >= 5:
                frame_args = [*request, "--tick", str(start + 4), "--inspect-frames", f"4:{end}", "--fps", "64"]
                run(writer, *frame_args, "-o", "window.dem")
                if digest(folder / "window.dem") != digest(folder / "direct.dem"):
                    raise RuntimeError("Normal inspect lead-in differs from the direct edit")
                report = compare_edit("fast.dem", *frame_args, "--lead-in-ticks", "2")[0]
                capture = report["capture"]
                if (report["start"], capture["start"], capture["end_exclusive"], capture["lead_in_rate"]) != (
                        start + 2, start + 4, start + end, 2.0):
                    raise RuntimeError("Incorrect accelerated inspect interval")
        if args.weapon_switch:
            pawn, tick, weapon, until = args.weapon_switch
            request = ["weapon-switch", "combined.dem", "--entity", str(pawn), "--tick", str(tick)]
            options = read_json(writer, *request, "--list")
            choice = next(item for item in options["choices"] if item["weapon"] == weapon)
            request += ["--weapon", str(weapon)]
            compare_edit("switch.dem", *request, "--until", str(until))
            run(writer, "weapon-timeline", "switch.dem", "-o", "switched.csv")
            with (folder / "switched.csv").open(newline="") as stream:
                actual = [(int(row["tick"]), row["weapon_entity"]) for row in csv.DictReader(stream)
                          if row["pawn_entity"] == str(pawn) and tick <= int(row["tick"]) <= until]
            if actual != [(tick, str(weapon)), (until, str(options["original"]))]:
                raise RuntimeError(f"Unexpected active weapon history {actual}")
            if until > choice["ready"] + 2:
                report = compare_edit("switch-inspect.dem", "weapon-inspect", "switch.dem",
                                      "--entity", str(pawn), "--tick", str(choice["ready"] + 1))[0]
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
            report = read_json(writer, "light", "inject", "combined.dem", donor, "donor.json", "lit.dem")
            verify_demo("lit.dem")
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
