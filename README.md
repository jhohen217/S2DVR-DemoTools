# S2DVR DemoTools

Windows command-line tools for parsing, trimming and upgrading Counter-Strike 2 demos. You can run them independently of S2DVR. Download the [Windows x64 package](https://github.com/jhohen217/S2DVR-DemoTools/releases) and extract the entire archive into a new directory.

[What changed in the upgrader](cs2-demo-upgrade/README.md) · [Conversion benchmarks](cs2-demo-upgrade/PERFORMANCE.md#verified-conversion-speed-vs-upstream-v102)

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

The parser and writer discover s2dvr-upgrade beside their executables. Set S2DVR_VERSION_UPGRADE to an absolute executable path to override discovery. Plain parsing and trimming do not require conversion. The converter upgrades protocols 13948–14141, preserves 14155 and newer, and rejects unsupported gaps. Round discovery and parser checks skip the compressed contents of animation headers and animation data. They cannot detect corruption confined to those payloads. A clean structural check cannot establish that a recording contains a complete live round or that a particular game build can play it.

### Automatic scheduling

The native tools size work from the processor, available memory, storage and workload. On Windows the shared scheduler prefers performance cores and distinguishes rotating drives, SSDs, NVMe and network shares. It checks available memory again before admitting more work and adapts to completed batches. The parser keeps prefetched batches intact. A split can increase the reported batch count. Single-file operations process the file supplied to them.

Pass the whole queue in one invocation so the scheduler can see it. The parser accepts directories or a UTF-8 file with one input path per line via `--input-list`. With `--control-dir` set, it checks for `pause` and `stop` files at batch boundaries. Run .\Run-Trimmer.ps1 -InputDirectory D:\matches to trim compressed matches with your parser configuration. It preserves source files, uses Enter to pause or resume and Q to stop at a batch boundary.

Leave threads and max_concurrent_files at zero for automatic parsing. A positive max_concurrent_files sets the number of files per batch up to the parsing pool size. Upgrade worker and thread options set CPU limits. Fetch uses automatic download concurrency and parse handoff sizing by default. Use positive --concurrency and --parse-batch-size values for explicit limits.

### Compact existing round clips

```powershell
.\s2dvr-writer.exe compact --in-place --state .\progress .\December24 .\January25
```

`compact` on the writer or parser processes the named folders in order. It replaces only direct `*_r<number>.dem` files after removing legacy animation frames 16 and 17, correcting the two file offsets and comparing every staged byte with the retained data. Use it for clips where you intend to discard those records. Already compact clips are skipped. Each batch adapts to available memory, CPU count and observed speed. Windows uses sequential reads on rotating disks and bounded parallel reads on SSDs and network shares.

Use the same `--state` directory to resume. It contains the queue lock, per-folder checkpoints, `status.json` and `errors.log`. Create an empty `pause` file there to pause between replacements, remove it to resume, or create `stop` to stop. Use distinct folder names within one state directory. `--limit N` counts checked files including checkpoint hits.

For the Windows console, place `scripts/Compact-Archive.py` beside the writer executable. Use `python Compact-Archive.py --root D:/ --list` to preview the dated folders in chronological order. Replace `--list` with `--in-place` to run. Enter pauses or resumes, and Q requests a stop after the current clip. The progress bar counts all clips handled in the current folder, including skips. The ETA covers the queue. Checkpoint hits do not count toward the processing rate.

## Historical CS2 maps

The upgrader and parser look for Valve's compatibility table in the installed CS2 game directory, including Steam library folders. Set `S2DVR_CS2_GAME_DIR` to the directory containing `gameinfo.gi` to prefer another installation. If no table is readable they use the bundled 1.42.0.1 table.

```powershell
.\s2dvr-upgrade.exe map-version .\match.dem
.\s2dvr-upgrade.exe .\match.dem -o .\converted.dem --verify
.\s2dvr-upgrade.exe verify .\converted.dem
.\s2dvr-upgrade.exe .\match.dem -o .\current-map.dem --no-map-compat
```

New conversions retain the recording patch and build in protobuf header field 51001 (S2MV version 1). A missing map name can be recovered from consistent signon ServerInfo messages. For a stock map with a known compatibility range, conversions (including trim and upgrade) now keep the recording patch in the file header, with protocol 14155 in ServerInfo. CS2 may ask to download the historical map from Workshop. Use `--no-map-compat` for an ordinary file or folder conversion that targets the installed map. The former `--map-compat` flag remains accepted. For earlier conversions, supply `--source original.dem` or `--source-patch 14082` to `map-version` when known. Custom maps are excluded. CS2 playback depends on Steam and map availability.

New conversions use current CS2 model paths and resource IDs. For older clients that still use the phase2 assets, set `$env:S2DVR_LEGACY_MODELS = "1"` before starting the tools. Normal conversion passes already upgraded files through unchanged. Run `s2dvr-upgrade repair-models old.dem` to count retired paths in the signon manifest. A positive `stale_paths` count indicates a playback risk on current clients. For an existing 14155 or 14201 conversion, use `s2dvr-upgrade repair-models old.dem -o fixed.dem` to update the registrations and model handles without the source match. This requires a new output file. It preserves the existing map selection and ticks and cannot restore unrelated missing data.

Run `s2dvr-upgrade metadata clip.dem` to read the DemoTools release used for the last trim, protocol upgrade and model repair. Starting in v1.6.0, each operation updates its own optional protobuf header field (51002, 51003 and 51004 respectively). Each contains `S2DT`, byte `01` and the release string from `VERSION`. Unknown versions appear as `null`. A pass-through preserves the existing fields. The metadata is descriptive and can be removed by other software. It contains no filenames, local paths or timestamps.

### Edit history

Starting with v1.7.0, the same command also reports `source_sha256`, `original_map`, `edits`, `edited` and `synthetic_gameplay`. Keep a clean copy and write each creative edit to a separate output. The first tracked operation records the SHA-256 of its uncompressed input demo and the map identity available then. A historical Workshop item describes a compatible patch range. Its optional CRC identifies the local Workshop file, which may differ from the exact server build.

Each operation adds its version, input SHA-256 and a summary. Ticks refer to that operation's input. The history distinguishes three cases.

- Trims, upgrades, compatibility map selection and repairs record processing without marking gameplay edited.
- Map swaps and injected lights mark the copy edited. Light entries describe the donor, snapshot digest, target entity and injection points.
- Synthetic inspections, switches, suppressions and general entity edits also set `synthetic_gameplay`. The collection writer keeps these clips browsable and excludes them from map and weapon totals.

The demo header stores this history in length-delimited field 51005 as `S2EH`, byte `01` and UTF-8 JSON. Writers reject unreadable history or history over 512 KiB. These records describe operations. Undo data is stored separately. Read-only commands and pass-through copies add no operations.

### Selective undo and redo

Starting in v1.9.0, `history` gives each creative edit a one-based `id` within the file's history. Processing records do not use IDs. IDs stay in order while toggling. `stack_depth` counts all entries after the most recent permanent boundary, `undo_steps` counts the active ones, and `redo_id` is the most recently disabled entry in that range excluding automatically disabled dependents. A non-null `disabled_at` is the order in which the edit was disabled.

For example, if edit 1 is a light followed by a switch and an inspection, turn off the light and keep the later actions.

```powershell
s2dvr-writer history edited.dem
s2dvr-writer undo edited.dem --edit 1 -o unlit.dem
s2dvr-writer redo unlit.dem -o relit.dem
```

Use the explicit controls to toggle an edit regardless of redo order.

```powershell
s2dvr-writer disable edited.dem --edit 1 -o off.dem
s2dvr-writer enable off.dem --edit 1 -o on.dem
```

Selective undo is equivalent to disabling the selected entry. It retains the information needed to enable it later. The original v1.8.0 `undo` and `undo --all` commands still restore exact earlier file bytes. A restored file cannot include a redo record for a future change. Use selective undo if you intend to redo.

### Handling dependent edits

Version 1.10.0 adds `--mode` to selective undo, disable, enable and redo. The writer recognizes inspections that start on a switched item during the switch interval on the same player. It checks every reverse patch and rebuilds the affected edits in order. It can also recover edits from v1.8.0 files with undo data. Lights use their recorded checkpoint and need no donor file.

- **Cascade** (default) switches dependent inspections off with their switch. Enabling the switch restores those inspections. Manually disabled edits stay off. Disable an automatically disabled inspection again to keep it off independently. Enabling an inspection can restore its prerequisites.
- **Strict** stops if the requested change would invalidate a later inspection. Disable that inspection first, then disable its switch.
- **Adaptive** tries to keep an inspection active on the same player. It prefers the original item, then the nearest verified idle interval within 64 ticks. The active item can change. If the full requested duration cannot fit, Cascade applies. Restoring the switch returns the inspection to its original schedule.

```powershell
s2dvr-writer disable edited.dem --edit 1 --mode strict -o checked.dem
s2dvr-writer disable edited.dem --edit 1 --mode adaptive -o adapted.dem
```

The result lists `affected` and `adapted` IDs. History records an automatic disable in `blocked_by`. Adapted inspections retain `details.authored_windows` and `details.adapted_for` alongside their current windows. A conflict stops the operation before publishing a file.

Independent scalar writes in the same packet can replay separately when the writer can reconstruct the original gameplay bytes exactly and verify entity identity, field path and prior value. This covers up to 256 ordinary scalar writes across eight entities spanning at most 2,048 ticks each. Creation, unsupported values and ambiguous edits use the existing frame checks. Same-field conflicts can still block a toggle. Other low-level edits and suppressions replay only on matching frames. Overlaps, unsupported frame insertions or removals, and large frame changes may prevent a toggle. The limit is 16 MiB of replacement frames per edit and 64 MiB across the replayed range. Disabled light, field and packet recipes are compressed in FileInfo field 51007. Finalization removes those recipes and the reverse patches. Only enabled operations affect the edited and synthetic gameplay flags. Replaying with a newer writer can change metadata and encoding.

### Restore the previous file or finalize a copy

As of v1.8.0, the edited `.dem` contains everything needed to undo new creative edits. Keep the working copy if you need to make changes later. The writer also accepts these commands through `s2dvr-parser`.

```powershell
s2dvr-writer history edited.dem
s2dvr-writer undo edited.dem -o previous.dem
s2dvr-writer undo edited.dem --all -o clean.dem
s2dvr-writer finalize edited.dem -o share.dem
```

- `history` reports the recorded operations and `undo_steps`. A zero count means no active step is left to undo. Check `redo_id` for inactive entries. Undo reads the demo alone. A DuckDB or S2R entry carries only the history summary.
- `undo` removes the most recent edit. Repeat it on the result to go farther back. `--all` reverses the consecutive creative edits in newest-first order. Each step checks the edited file and verifies the restored SHA-256 against the recorded input before publishing a new file. Existing paths are refused.
- Map swaps, injected lights, inspection windows, switches, suppression and recorded entity edits are reversible. Trim, upgrade, map compatibility selection, repairs and finalization are boundaries. Finish these processing steps before creative work. For example, after trimming, upgrading and adding a light, undo returns the upgraded trim. Earlier edits recorded by v1.7.0 have no recovery data.
- **Sharing a reversible file also shares the bytes that were replaced or suppressed.** Use `finalize` for a copy without DemoTools recovery patches. It keeps the visible history, map identity, edit labels and gameplay classification. This is not an anonymizer. Keep the working file separately.

Each patch uses a length-delimited field 51006 at the end of `DEM_FileInfo`, with marker `S2RU`, byte `01`, a Zstandard-compressed reverse patch and SHA-256 of the file up to the digest. The writer compares frame bytes, copies unchanged ranges and stores original bytes from changed ranges. Space depends on the edit. Limits are 256 consecutive steps, 128 MiB per uncompressed patch and 64 MiB for the final FileInfo. If limits are exceeded the edit fails before publication. Third-party rewrites may remove or invalidate patches. Hashes detect damage and do not prove authorship.

DuckDB schema 7 adds nullable `demo_sources.map_metadata` JSON. S2R stores a `map_metadata` object. Both record the map, source patch and build, custom-map flag, compatibility ceiling, Workshop ID and the Workshop map CRC32 when present locally. Existing catalogs migrate without guessing missing values. Reimport from the original demo to populate missing provenance.

## Compressed recordings

Standard conversion, verification and trimming accept .dem.gz and .dem.zst files directly. For example, running `s2dvr-upgrade.exe match.dem.gz --verify` writes `match_upgraded.dem` without extracting a sibling `match.dem`. Conversion always writes an uncompressed recording. A folder containing multiple inputs with the same output name needs separate conversion runs or distinct output paths.

The parser reads all gzip members and Zstandard frames. With `ram_unzip = false`, each archive gets a private temporary directory under `unzip_dir` or beside the archive. The parser removes its temporary files when the batch ends, including failed extractions. Standalone disk extraction refuses to replace an existing file. The parser exits with an error when every attempted demo fails. For mixed batches, check the reported failure count.

## Switch weapons in a replay

Use `weapon-switch` to draw a different item from a player's recorded inventory for a section of first-person playback. Both `s2dvr-writer` and `s2dvr-parser` accept the command. Start with the pawn ID, then list available replacements at the desired demo tick. Entity IDs and ticks are specific to the file being edited.

```powershell
.\s2dvr-writer.exe weapon-timeline round.dem -o timeline.csv
.\s2dvr-writer.exe weapon-inspect round.dem --entity 810 --list
.\s2dvr-writer.exe weapon-switch round.dem --entity 810 --tick 950 --list
.\s2dvr-writer.exe weapon-switch round.dem --entity 810 --tick 950 --weapon 1023 --until 1350 -o switched.dem
.\s2dvr-writer.exe weapon-inspect switched.dem --entity 810 --tick 1020 --duration-ticks 300 -o switched-inspect.dem
```

In this example CS2 holsters the original at tick 950 and starts drawing entity 1023. The optional last command adds an inspect after that draw. At tick 1350 the original starts its own draw. Play in first person from before tick 950 to see both transitions.

- `--weapon` takes an entity ID from the switch list. The recorded item supplies its own model, finish and stickers. This command cannot create an item the player does not carry.
- `ready` and `original_ready` mark the scheduled idle ticks. Use a later tick for an inspect. Both `earliest_return` and `latest_return` are inclusive. Timing comes from a recorded draw when available, with an estimate from deployment data or the item category otherwise.
- Choose a quiet window. Both draws must fit without crossing an existing action, inventory change, death, checkpoint or missing clock tick. An empty list means there is no supported replacement with enough room at that tick. The output must be a new file.
- The edit changes first-person playback. It preserves recorded shots, input commands and events. Third-person body poses and TrueView input prediction can follow the original recording. Legacy demos need gameplay animation fields from the upgrader.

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

Omit -Test to build without running tests. The first build compiles bundled DuckDB. The script builds the three executables together from the root Cargo workspace and lockfile and stages the three tools in dist/windows-x64. The package flag creates dist/S2DVR-DemoTools-windows-x64.zip from an explicit file list. Checked-in generated protocol sources support ordinary builds. S2DVR_UPGRADE_CACHE can override the default temporary cache directory.

For a local integration check, pass an uncompressed legacy recording and a valid round. This requires Python 3.11 or later.

```powershell
python scripts/verify-suite.py match.dem --round 12 --baseline C:\previous\s2dvr-upgrade.exe
```

For a stock map with a known historical Workshop version, add `--check-map` to verify that all conversion paths retain the recording identity. The byte-for-byte `--baseline` check expects the same metadata format.

To check animation editing, add `--weapon-inspect PAWN TICK` or `--weapon-switch PAWN TICK WEAPON UNTIL` with values from the upgraded round. The suite compares the writer and parser reports and output bytes. Add `--baseline-writer C:\previous\s2dvr-writer.exe` to check the edits against an earlier release that supports the selected commands.

To compare catalog writes and replay generation with an earlier parser, install the Python duckdb package and use a folder of short .dem clips that contain highlights. The check copies the inputs to temporary storage, alternates two builds for three runs each with two parser threads and fresh outputs, and reports median elapsed time and time spent writing DuckDB. It compares S2R bytes and all catalog rows, ignoring row order and run timestamps. Write timings exclude final metadata updates and checkpoints.

```powershell
python scripts/verify-storage.py .\clips --baseline C:\previous\s2dvr-parser.exe
python scripts/verify-storage.py .\highlight.dem --baseline C:\previous\s2dvr-parser.exe --check-archive
```

The Windows build with `-Test` runs parser tests that need no recording. Three additional suites in `src/parser` use a local `test_demo.dem` fixture with SHA-256 `84a1a4191302bdd2a3bbb5a727842093744b1fb1a228aeec630369e44b622cb2`. Run `cargo test --locked --lib` from that directory with the fixture present. The recording is excluded from releases.

The optional collection browser builds with `cargo build --release --locked -p collection_browser --bin s2dvr-browser`. The optional DemoWriter inventory audit and generated-body restore experiments require `--features demo-writer/research`. The standard tools omit those experiments. Run `cargo test --locked -p demo-writer --lib --features research` to exercise them. The older S2R fixture generators are [archived in the original fork](https://github.com/jhohen217/demoparser/tree/ff9e156fca420ed93c6c0165c7fa6f303d8b5cb0/src/demoparser_rust/src/bin). Keep frozen reader fixtures separate from current writer output.

To exercise light injection, add `--light donor.dem ENTITY TICK` to the verification command. Choose a static omni, barn or rect light whose class is unused in the upgraded clip. The donor and clip must share a schema and both contain the requested tick. The check reads back the injected entity and compares its fields, allowing the hierarchy ID to change.

Use [the converter guide](cs2-demo-upgrade/README.md), [S2R format](demoparser/docs/S2R_FORMAT.md), [download settings](demoparser/docs/FACEIT_DOWNLOADS.md) and [source provenance](UPSTREAM.toml) for details. For local overrides place config.ini beside the parser or in its working directory. The Windows build script also copies an existing demoparser/config.ini to the local release directory and excludes it from the distribution archive. Direct Cargo builds leave local settings alone. Keep credentials, recordings and generated databases outside source control.

## Source and licenses

This repository is the maintained source for the suite. The parser and writer share src/parser and src/csgoproto. The converter CLI depends on the same demo-writer crate. See [MIT](LICENSE-MIT.txt) for the parser and writer and [GPL-3.0-or-later](cs2-demo-upgrade/LICENSE) for the converter. The parser calls the separately built converter through a binary pipe. Each release includes a corresponding source archive alongside the Windows package. Keep both license files and provide corresponding source when redistributing the converter.

The [upgrader](cs2-demo-upgrade/README.md) is maintained here. The [archived standalone converter](https://github.com/jhohen217/cs2-demo-upgrade) preserves earlier releases of the source, benchmarks and experiments. The [parser fork](https://github.com/jhohen217/demoparser) remains available for upstream parser contributions.
