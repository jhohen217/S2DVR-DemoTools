# S2DVR DemoTools

Windows command-line tools for parsing, trimming and upgrading Counter-Strike 2 demos. You can run them independently of S2DVR. Download the [Windows x64 package](https://github.com/jhohen217/S2DVR-DemoTools/releases) and extract the entire archive into a new directory.

## Try it on a recording

Run PowerShell from the extracted folder. Use a new output filename and retain the original recording.

```powershell
.\VersionUpgrade.exe verify match.dem
.\demo-writer.exe trim match.dem --round 12 -o round12.dem
.\VersionUpgrade.exe trim match.dem --round-list 12,13,14 --output-directory clips --upgrade
.\VersionUpgrade.exe match.dem -o converted.dem --verify
.\Demoparser.exe --help
.\light-demo-probe.exe --help
```

| Executable | Role |
| --- | --- |
| Demoparser | Batch processing, round selection, highlight collections, DuckDB catalogs and S2R export |
| demo-writer | Native trimming, inspection and verification |
| VersionUpgrade | 14155 conversion, batch upgrades, Workshop mapping and recovery of inspection data from earlier 14201 conversions |
| light-demo-probe | Experimental lighting snapshots and same-schema light transfer |

The parser and writer discover VersionUpgrade beside their executables. Set S2DVR_VERSION_UPGRADE to an absolute executable path to override discovery. Plain parsing and trimming do not require conversion. The converter upgrades protocols 13948–14141, preserves 14155 and newer, and rejects unsupported gaps. A clean structural check cannot establish that a recording contains a complete live round or that a particular game build can play it.

## Build from source

Use stable Rust for x86_64-pc-windows-msvc, the Visual Studio C++ build tools with a Windows SDK, and PowerShell. Run from the repository root.

```powershell
.\build.ps1 -Test -Package
```

Omit -Test to build without running tests. The first build compiles bundled DuckDB. The script uses separate Cargo workspaces with locked dependencies and stages the four tools in dist/windows-x64. The package flag creates dist/S2DVR-DemoTools-windows-x64.zip from an explicit file list. Checked-in generated protocol sources support ordinary builds. S2DVR_UPGRADE_CACHE can override the default temporary cache directory.

For a local integration check, pass an uncompressed legacy recording and a valid round. This requires Python 3.11 or later.

```powershell
python scripts/verify-suite.py match.dem --round 12 --baseline C:\previous\VersionUpgrade.exe
```

The optional collection browser can be built from demoparser with `cargo build --release --locked --bin CollectionBrowser`. The older S2R fixture generators are [archived in the original fork](https://github.com/jhohen217/demoparser/tree/ff9e156fca420ed93c6c0165c7fa6f303d8b5cb0/src/demoparser_rust/src/bin). Keep frozen reader fixtures separate from current writer output.

Use [the converter guide](cs2-demo-upgrade/README.md), [S2R format](demoparser/docs/S2R_FORMAT.md), [download settings](demoparser/docs/FACEIT_DOWNLOADS.md) and [source provenance](UPSTREAM.toml) for details. Copy config.ini.example to config.ini only if you want local overrides. Keep credentials, recordings and generated databases outside source control.

## Source and licenses

This repository is the maintained source for the suite. The parser and writer share src/parser and src/csgoproto. The converter CLI depends on the same demo-writer crate. See [MIT](LICENSE-MIT.txt) for the parser and writer and [GPL-3.0-or-later](cs2-demo-upgrade/LICENSE) for the converter. The parser calls the separately built converter through a binary pipe. Each release includes a corresponding source archive alongside the Windows package. Keep both license files and provide corresponding source when redistributing the converter.

Upstream-specific patches can still be submitted through the [parser fork](https://github.com/jhohen217/demoparser) and [converter fork](https://github.com/jhohen217/cs2-demo-upgrade). Historical audit programs and experimental reports remain in those repositories.
