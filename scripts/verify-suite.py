"""Exercise the staged Windows tools on one local legacy match. Leaves the input untouched."""
import argparse
import os
import hashlib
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
    args = parser.parse_args()
    tools = args.tools.resolve()
    source = args.match.resolve()
    before = digest(source)
    os.environ.pop("S2DVR_VERSION_UPGRADE", None)
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp)

        def run(program, *argv):
            subprocess.run([program, *argv], cwd=folder, check=True, stdin=subprocess.DEVNULL)

        upgrade = tools / "s2dvr-upgrade.exe"
        trim = ["trim", source, "--round", str(args.round)]
        run(tools / "s2dvr-writer.exe", *trim, "-o", "raw.dem")
        run(upgrade, *trim, "--upgrade", "-o", "combined.dem")
        run(tools / "s2dvr-writer.exe", *trim, "--upgrade", "-o", "writer.dem")
        run(tools / "s2dvr-parser.exe", "fetch", "--help")
        run(upgrade, "raw.dem", "--verify", "-o", "converted.dem")
        run(tools / "s2dvr-parser.exe", "upgrade", "raw.dem", "--out", "receipt")
        run(upgrade, "verify", "combined.dem", "--roundtrip-limit", "2000")
        for action in ("snapshot", "inject"):
            run(tools / "s2dvr-writer.exe", "light", action, "--help")
        outputs = ["combined.dem", "writer.dem", "converted.dem", "receipt/candidate.dem"]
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
