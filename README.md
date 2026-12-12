# S2DVR DemoTools

Windows command-line tools for parsing, trimming and upgrading Counter-Strike 2 demos. You can run them independently of S2DVR. Download the [Windows x64 package](https://github.com/jhohen217/S2DVR-DemoTools/releases) and extract the entire archive into a new directory.

## Try it on a recording

Run PowerShell from the extracted folder. Use a new output filename and retain the original recording.

```powershell
.\s2dvr-upgrade.exe verify match.dem
.\s2dvr-writer.exe trim match.dem --round 12 -o round12.dem
.\s2dvr-writer.exe trim match.dem --round 12 --upgrade -o round12-upgraded.dem
.\s2dvr-upgrade.exe trim match.dem --round-list 12,13,14 --output-directory clips --upgrade
.\s2dvr-upgrade.exe match.dem -o converted.dem --verify
.\s2dvr-parser.exe --help
.\s2dvr-writer.exe light --help
```

| Executable | Role |
| --- | --- |
| s2dvr-parser | FACEIT downloads, batch processing, round selection, highlight collections, DuckDB catalogs and S2R export |
| s2dvr-writer | Native trimming, inspection, verification and experimental light transfers |
| s2dvr-upgrade | 14155 conversion, batch upgrades, Workshop mapping and recovery of inspection data from earlier 14201 conversions |

The parser and writer discover s2dvr-upgrade beside their executables. Set S2DVR_VERSION_UPGRADE to an absolute executable path to override discovery. Plain parsing and trimming do not require conversion. The converter upgrades protocols 13948–14141, preserves 14155 and newer, and rejects unsupported gaps. A clean structural check cannot establish that a recording contains a complete live round or that a particular game build can play it.

## Insert a weapon inspect

Use `weapon-inspect` for a first-person animation in a new demo. CS2 plays it without HLAE. Use the player pawn's entity ID and ticks from the file you are editing. A trimmed round has its own tick coordinates.

```powershell
.\s2dvr-writer.exe props round.dem --tick 950 --props entity_id,active_weapon_name
.\s2dvr-writer.exe weapon-inspect round.dem --entity 810 --list
.\s2dvr-writer.exe weapon-inspect round.dem --entity 810 --tick 950,1500 -o round-inspects.dem
```

The numbers above are examples. Pick starts inside listed idle windows. The writer resolves the active item, its entity serial and the recorded server clock independently at each start. The default maximum is 320 ticks (five seconds). Use `--duration-ticks 128` for a two-second cap. This caps the animation state, leaving the native animation speed unchanged. A recorded action can end it earlier. The JSON report gives the start and exclusive end of each edit.

Start playback in the player's first-person view before the first edited tick. Jumping straight into an inspect may show idle until another animation starts. This edits recorded playback only. It leaves recorded input, shots and game events intact, so input-based analytics do not see a new button press. Legacy recordings without gameplay animation fields need conversion first. A missing idle transition, a checkpoint, an unsupported item or unavailable server timing can limit the available windows.

The parser executable also accepts `weapon-inspect`. Use `s2dvr-upgrade repair-inspects` for recovering existing input evidence from compatible older conversions.

### Capture a window of an inspect

To show frames 60 through 149 at 30 fps, set the first visible demo tick with `--tick`. Frame numbers start at zero and the end is exclusive. These are elapsed frames at your chosen frame rate, independent of the model's authored animation frames.

```powershell
.\s2dvr-writer.exe weapon-inspect round.dem --entity 810 --tick 1078 --inspect-frames 60:150 --fps 30 -o tail.dem
```

For this example, start first-person playback before tick 950. The inspect runs at normal speed for two seconds before capture. Record from tick 1078 up to, but excluding, tick 1270. The JSON report gives the animation trigger in `start` and the recording range in `capture.start` and `capture.end_exclusive`, plus equivalent server ticks. Frame boundaries round to the nearest 64 Hz demo tick. The writer rejects intervals that do not fit the idle window, including the lead-in, or cross a gap in the server clock.

If there is little time before the cut, add `--lead-in-ticks 16`. This starts the example at tick 1062 and plays the opening at 8x for a quarter second. Normal speed resumes at tick 1078. The writer requires an unambiguous playback rate field and refuses to overwrite an existing rate change. Use the normal lead-in for the closest pose match.

Both methods play the opening before the cut. Seeking directly to the requested tick can miss the animation. The demo keeps the lead-in, so use the capture range to leave it out of a video. CS2 controls the pose and natural animation length. A long window may include idle frames. Use `--duration-ticks` only with the original start-tick mode.

## Download FACEIT demos

The Windows package includes FACEIT support in `s2dvr-parser.exe`. Copy `faceit.ini.example` to `faceit.ini` alongside the parser and fill in your own Data API key and Downloads token. Use a writable output location. Your existing credential file is separate from the release.

```powershell
.\s2dvr-parser.exe fetch --help
.\s2dvr-parser.exe fetch "<FACEIT match room URL>" --mode download --output .\matches
.\s2dvr-parser.exe fetch --nickname PLAYER --limit 5 --mode trim --output .\matches
```

Use `--mode parse` to generate replay data, or `--matches-file` for a batch. The optional CollectionBrowser source includes a download panel. See the [FACEIT guide](demoparser/docs/FACEIT_DOWNLOADS.md) for queue management and credential options.

## Build from source

Use stable Rust for x86_64-pc-windows-msvc, the Visual Studio 2022 C++ build tools (v143) with a Windows SDK, and PowerShell. Run from the repository root.

```powershell
.\build.ps1 -Test -Package
```

Omit -Test to build without running tests. The first build compiles bundled DuckDB. The script uses separate Cargo workspaces with locked dependencies and stages the three tools in dist/windows-x64. The package flag creates dist/S2DVR-DemoTools-windows-x64.zip from an explicit file list. Checked-in generated protocol sources support ordinary builds. S2DVR_UPGRADE_CACHE can override the default temporary cache directory.

For a local integration check, pass an uncompressed legacy recording and a valid round. This requires Python 3.11 or later.

```powershell
python scripts/verify-suite.py match.dem --round 12 --baseline C:\previous\VersionUpgrade.exe
```

The optional collection browser can be built from demoparser with `cargo build --release --locked --bin s2dvr-browser`. The older S2R fixture generators are [archived in the original fork](https://github.com/jhohen217/demoparser/tree/ff9e156fca420ed93c6c0165c7fa6f303d8b5cb0/src/demoparser_rust/src/bin). Keep frozen reader fixtures separate from current writer output.

To exercise light injection, add `--light donor.dem ENTITY TICK` to the verification command. Choose a static omni, barn or rect light whose class is unused in the upgraded clip. The donor and clip must share a schema and both contain the requested tick. The check reads back the injected entity and compares its fields, allowing the hierarchy ID to change.

Use [the converter guide](cs2-demo-upgrade/README.md), [S2R format](demoparser/docs/S2R_FORMAT.md), [download settings](demoparser/docs/FACEIT_DOWNLOADS.md) and [source provenance](UPSTREAM.toml) for details. Copy config.ini.example to config.ini only if you want local overrides. Keep credentials, recordings and generated databases outside source control.

## Source and licenses

This repository is the maintained source for the suite. The parser and writer share src/parser and src/csgoproto. The converter CLI depends on the same demo-writer crate. See [MIT](LICENSE-MIT.txt) for the parser and writer and [GPL-3.0-or-later](cs2-demo-upgrade/LICENSE) for the converter. The parser calls the separately built converter through a binary pipe. Each release includes a corresponding source archive alongside the Windows package. Keep both license files and provide corresponding source when redistributing the converter.

Upstream-specific patches can still be submitted through the [parser fork](https://github.com/jhohen217/demoparser) and [converter fork](https://github.com/jhohen217/cs2-demo-upgrade). Historical audit programs and experimental reports remain in those repositories.
