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

        def check_history(src, dst, operation, edited, synthetic):
            prior = read_json(upgrade, "metadata", src)
            meta = read_json(upgrade, "metadata", dst)
            if (meta["edits"][:-1] != prior["edits"] or meta["edits"][-1]["type"] != operation
                    or meta["edits"][-1]["input_sha256"] != digest(folder / src).hex().upper()
                    or meta["source_sha256"] != prior["source_sha256"] or meta["original_map"] != prior["original_map"]
                    or meta["edited"] != edited or meta["synthetic_gameplay"] != synthetic):
                raise RuntimeError(f"Incorrect edit history after {operation}")
            depth = prior["undo_steps"] + 1 if edited else 0
            if meta["undo_steps"] != depth or read_json(writer, "history", dst)["undo_steps"] != depth:
                raise RuntimeError(f"Incorrect undo depth after {operation}")
            if depth:
                name = "undo-" + Path(dst).name
                report = read_json(writer, "undo", dst, "-o", name)
                if (digest(folder / name) != digest(folder / src) or report["undone"] != [operation]
                        or report["sha256"] != digest(folder / src).hex().upper()):
                    raise RuntimeError(f"Incorrect undo after {operation}")
            return meta

        def rejected(*args):
            result = subprocess.run([writer, *args, "-o", "invalid.dem"], cwd=folder, capture_output=True)
            if not result.returncode or (folder / "invalid.dem").exists():
                raise RuntimeError(f"Invalid toggle published a file: {args}")
            return result.stderr

        def shared_frames(name):
            # Finalizing removes just the recovery fields from the trailer.
            shared = "shared-" + name
            read_json(writer, "finalize", name, "-o", shared)
            hist = read_json(parser_exe, "history", shared)
            if hist["undo_steps"] or not hist["edited"] or hist["edits"][-1]["type"] != "finalize":
                raise RuntimeError("Shared copy lost its edit label or retained undo")
            return split_header(folder / shared)[1]

        def baseline_frames(name):
            # An older writer can preserve an existing patch from its input
            # even though it never generates one for its own new edit.
            with (folder / name).open("rb") as f:
                f.seek(8)
                offset = int.from_bytes(f.read(4), "little")
                f.seek(offset)
                if b"S2RU\x01" in f.read():
                    return shared_frames(name)
            return split_header(folder / name)[1]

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
                if read_json(tool, *argv, "-o", other) != report or (
                        digest(folder / other) != expected if prefix == "alias" else
                        baseline_frames(other) != shared_frames(name)):
                    raise RuntimeError(f"{name} differs for {tool}")
            verify_demo(name)
            check_history(argv[1], name, argv[0].replace("-", "_"), True, True)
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
            if trimmed["source_sha256"] != before.hex().upper() or trimmed["original_map"]["workshop_id"] != origin["workshop_id"]:
                raise RuntimeError("Missing source fingerprint or Workshop ID")
            for path in ("converted.dem", "combined.dem", "writer.dem", "receipt/candidate.dem"):
                meta = check_history("raw.dem", path, "upgrade", False, False)
                if (meta["trim_version"], meta["upgrade_version"], meta["model_repair_version"]) != (release, release, None):
                    raise RuntimeError(f"{path} lost the trim or upgrade version")
                info = read_json(upgrade, "map-version", path)
                if any(info[key] != origin[key] for key in ("map", "lookup_patch", "workshop_id")):
                    raise RuntimeError(f"{path} lost the original map identity")
                if info["header_patch"] != origin["lookup_patch"] or info["server_protocol"] != 14155:
                    raise RuntimeError(f"{path} did not select the historical map by default")
            run(writer, "trim", "converted.dem", "--round", str(args.round), "-o", "retrim.dem")
            retrimmed = check_history("converted.dem", "retrim.dem", "trim", False, False)
            if retrimmed["upgrade_version"] != release:
                raise RuntimeError("Re-trimming lost the upgrade version")
            target = "de_nuke" if origin["map"] != "de_nuke" else "de_train"
            run(writer, "retarget", "converted.dem", "--map", target, "-o", "swap.dem")
            swapped = check_history("converted.dem", "swap.dem", "map_swap", True, False)
            if swapped["edits"][-1]["details"]["to"] != target or swapped["original_patch"] != origin["lookup_patch"]:
                raise RuntimeError("Wrong map swap details")
            if subprocess.run([writer, "retarget", "converted.dem", "--map", target, "--force", "-o", "converted.dem"],
                              cwd=folder, capture_output=True).returncode == 0:
                raise RuntimeError("Retarget accepted the source as output")
            run(upgrade, "converted.dem", "--verify", "-o", "again.dem")
            run(upgrade, "raw.dem", "--no-map-compat", "-o", "current.dem")
            current = read_json(upgrade, "map-version", "current.dem")
            if current["header_patch"] != current["server_protocol"] or current["lookup_patch"] != origin["lookup_patch"]:
                raise RuntimeError("Current-map override changed recording metadata")
            run(upgrade, "map-version", "current.dem", "-o", "playback.dem")
            check_history("current.dem", "playback.dem", "map_version", False, False)
            if (digest(folder / "converted.dem") != digest(folder / "again.dem")
                    or split_header(folder / "converted.dem")[1] != split_header(folder / "playback.dem")[1]):
                raise RuntimeError("Playback conversion was not idempotent")
            subprocess.run([upgrade, "raw.dem", "--verify", "-o", "legacy-models.dem"],
                           cwd=folder, check=True, stdin=subprocess.DEVNULL,
                           env={**os.environ, "S2DVR_LEGACY_MODELS": "1"})
            audit = read_json(upgrade, "repair-models", "legacy-models.dem")
            if audit["stale_paths"]:
                read_json(upgrade, "repair-models", "legacy-models.dem", "-o", "fixed.dem")
                repaired = check_history("legacy-models.dem", "fixed.dem", "repair_models", False, False)
                if (repaired["model_repair_version"] != release or repaired["upgrade_version"] != release
                        or split_header(folder / "fixed.dem")[1] != split_header(folder / "converted.dem")[1]):
                    raise RuntimeError("Model repair did not preserve versions and gameplay frames")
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
                if shared_frames("window.dem") != shared_frames("direct.dem"):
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
                error = rejected("disable", "switch-inspect.dem", "--edit", "1", "--mode", "strict")
                if b"conflict at edit #2" not in error:
                    raise RuntimeError("Missing dependent inspection conflict")
                linked = read_json(parser_exe, "disable", "switch-inspect.dem", "--edit", "1", "-o", "linked.dem")
                if (linked["mode"] != "cascade" or linked["affected"] != [1, 2]
                        or linked["history"]["redo_id"] != 1 or linked["history"]["edits"][-1]["blocked_by"] != 1):
                    raise RuntimeError("Incorrect dependent inspection state")
                read_json(writer, "redo", "linked.dem", "-o", "linked-on.dem")
                read_json(writer, "enable", "linked.dem", "--edit", "2", "-o", "child-on.dem")
                for restored in ("linked-on.dem", "child-on.dem"):
                    if digest(folder / restored) != digest(folder / "switch-inspect.dem"):
                        raise RuntimeError("Linked switch and inspection did not restore exactly")
                read_json(writer, "disable", "linked.dem", "--edit", "2", "-o", "keep.dem")
                kept = read_json(writer, "enable", "keep.dem", "--edit", "1", "-o", "kept.dem")["history"]
                if kept["redo_id"] != 2 or kept["undo_steps"] != 1:
                    raise RuntimeError("Restoring switch enabled a manually disabled inspection")
                adaptive = read_json(parser_exe, "disable", "switch-inspect.dem", "--edit", "1",
                                     "--mode", "adaptive", "-o", "adaptive.dem")
                if adaptive["adapted"] not in ([], [2]) or adaptive["affected"] != [1, 2]:
                    raise RuntimeError("Unexpected adaptive inspection report")
                entry = adaptive["history"]["edits"][-1]
                if adaptive["adapted"]:
                    details = entry["details"]
                    if (details["adapted_for"] != 1 or details["authored_windows"] != [report]
                            or abs(details["windows"][0]["start"] - report["start"]) > 64
                            or entry.get("disabled_at")):
                        raise RuntimeError("Lost original inspection or exceeded adaptation limits")
                elif entry.get("blocked_by") != 1:
                    raise RuntimeError("Missing Cascade fallback")
                verify_demo("adaptive.dem")
                read_json(writer, "enable", "adaptive.dem", "--edit", "1", "-o", "original.dem")
                if digest(folder / "original.dem") != digest(folder / "switch-inspect.dem"):
                    raise RuntimeError("Adaptive inspection did not restore exactly")
                read_json(writer, "disable", "switch-inspect.dem", "--edit", "2", "-o", "idle.dem")
                off = read_json(writer, "undo", "idle.dem", "--edit", "1", "-o", "inactive.dem")["history"]
                if off["edited"] or off["synthetic_gameplay"] or off["undo_steps"] or off["redo_id"] != 1:
                    raise RuntimeError("Disabled edits changed gameplay classification or redo order")
                read_json(parser_exe, "redo", "inactive.dem", "-o", "redo-switch.dem")
                read_json(writer, "redo", "redo-switch.dem", "-o", "redo-inspect.dem")
                if digest(folder / "redo-inspect.dem") != digest(folder / "switch-inspect.dem"):
                    raise RuntimeError("Redo changed the switch or inspection")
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
            lit = check_history("combined.dem", "lit.dem", "light_inject", True, False)
            light = lit["edits"][-1]["details"]
            if (light["new_entity"] != report["new_entity"] or light["donor_sha256"] != digest(donor).hex().upper()
                    or light["injected"] != report["injected"] or light["donor_tick"] != int(tick)):
                raise RuntimeError("Light edit history disagrees with the donor or readback")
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
        if args.check_map:
            first = "lit.dem" if args.light else "combined.dem"
            run(writer, "retarget", first, "--map", target, "-o", "chain.dem")
            history = read_json(writer, "history", "chain.dem")
            result = read_json(parser_exe, "undo", "chain.dem", "--all", "-o", "clean.dem")
            expected = ["map_swap", "light_inject"] if args.light else ["map_swap"]
            if (result["undone"] != expected or history["undo_steps"] != len(expected)
                    or digest(folder / "clean.dem") != digest(folder / "combined.dem")):
                raise RuntimeError("Undo all did not restore the clean clip")
            if args.light:
                disabled = read_json(writer, "undo", "chain.dem", "--edit", "1", "-o", "unlit.dem")["history"]
                if (disabled["stack_depth"] != 2 or disabled["undo_steps"] != 1 or disabled["redo_id"] != 1
                        or disabled["edits"][-1]["id"] != 2 or disabled["edits"][-1]["details"]["to"] != target):
                    raise RuntimeError("Removing a light lost the later map swap")
                rejected("disable", "unlit.dem", "--edit", "1")
                rejected("enable", "unlit.dem", "--edit", "9999")
                read_json(parser_exe, "enable", "unlit.dem", "--edit", "1", "-o", "relit.dem")
                if digest(folder / "relit.dem") != digest(folder / "chain.dem"):
                    raise RuntimeError("Re-enabled light or replayed swap differs")
                shared_frames("unlit.dem")
                rejected("enable", "shared-unlit.dem", "--edit", "1")
                if b"S2RE\x01" in (folder / "shared-unlit.dem").read_bytes():
                    raise RuntimeError("Finalized copy still contains an edit recipe")
            shared_frames("chain.dem")
            bad = bytearray((folder / "chain.dem").read_bytes())
            bad[-1] ^= 1
            (folder / "corrupt.dem").write_bytes(bad)
            for src in ("corrupt.dem", "shared-chain.dem", "combined.dem"):
                if (subprocess.run([writer, "undo", src, "--all", "-o", "invalid.dem"],
                                   cwd=folder, capture_output=True).returncode == 0 or (folder / "invalid.dem").exists()):
                    raise RuntimeError(f"Incorrectly allowed undo of {src}")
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
            if split_header(folder / "reference.dem")[1] != split_header(folder / "raw.dem")[1]:
                raise RuntimeError("Trim differs from the previous build")
            run(baseline, "reference.dem", "--verify", "-o", "expected.dem")
            if split_header(folder / "expected.dem")[1] != split_header(folder / "converted.dem")[1]:
                raise RuntimeError("Upgraded frames differ from baseline")
        if len({digest(folder / path) for path in outputs}) != 1:
            raise RuntimeError("Conversion paths produced different demo bytes")
        if digest(source) != before:
            raise RuntimeError("Input changed")
        print("Verified staged suite and matching output hashes")


if __name__ == "__main__":
    main()
