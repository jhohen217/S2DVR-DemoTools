# s2dvr-upgrade 2.0

This fork uses [ChetdeJong's CS2 Demo Upgrade](https://github.com/ChetdeJong/cs2-demo-upgrade/tree/0224e04c3e3631e232bcbe640263fa0b2f23a403) for conversion and DemoWriter for trimming. The CLI accepts files, directories and multiple inputs. This vendored CLI links the shared ../demo-writer library.

| Source protocol | Ordinary conversion |
| --- | --- |
| 13948 through 14141 | Upgrade to 14155 |
| 14155 and newer, including 14201 | Preserve the existing format and bytes |
| Other versions | Reject conversion. Plain trimming remains independent of the conversion range. |

## Quick start

Build with stable Rust and Cargo. The Windows executable goes into ../target/release. Use separate output paths to preserve source recordings.

~~~powershell
cargo build --release --locked -p cs2-demo-upgrade
s2dvr-upgrade match.dem -o converted.dem --verify
s2dvr-upgrade matches -o converted --threads 16 --verify --json
s2dvr-upgrade trim match.dem --round 12 -o round.dem
s2dvr-upgrade trim match.dem --round 12 --upgrade -o converted-round.dem --json-report round.json
s2dvr-upgrade trim match.dem --rounds 12-14 -o range.dem
s2dvr-upgrade trim match.dem --round-list 12,13,14 --output-directory clips --upgrade
s2dvr-upgrade trim match.dem --ticks 67315-69747 -o window.dem
s2dvr-upgrade match.dem --out checked
s2dvr-upgrade verify converted-round.dem --roundtrip-limit 2000
~~~

Round numbers follow the live match after restarts. Earlier labels may include a discarded knife round. Use --dry-run to check ticks before migrating saved selections. Trims can include earlier state from the nearest checkpoint. For highlights, trim first to avoid converting the entire match. Use --round-list to share a source parse.

## Verification and compatibility

- --verify checks the output layout, schema, entities, tables and reconstructed animation recipes. With six or more threads per file the verifier reads completed writes concurrently, then checks the finalized header and frame sequence. The reported final verification time excludes work performed during conversion.
- --out produces candidate.dem and upgrade-receipt.json. --audit-only leaves the candidate unwritten. Batch --skip-existing checks saved hashes against the input and output. Hashless receipts cannot provide cache hits. Offline checks do not establish in-game playback.
- New conversions use current CS2 model paths and resource IDs. For older clients that still use the phase2 assets, set `$env:S2DVR_LEGACY_MODELS = "1"` before starting the tools. Normal conversion passes already upgraded files through unchanged. Run `s2dvr-upgrade repair-models old.dem` to count retired paths in the signon manifest. A positive `stale_paths` count indicates a playback risk on current clients. For an existing 14155 or 14201 conversion, use `s2dvr-upgrade repair-models old.dem -o fixed.dem` to update the registrations and model handles without the source match. This requires a new output file. It preserves the existing map selection and ticks and cannot restore unrelated missing data.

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

- Conversions request the compatible historical stock map by default when a mapping exists. Steam access and a Workshop download may be required. Use `--no-map-compat` on a file or folder conversion for the current map. Both modes retain the recording patch and build. For older conversions use `s2dvr-upgrade map-version converted.dem --source match.dem -o playback.dem`, then `s2dvr-upgrade verify playback.dem --map-compat`.
- s2dvr-upgrade repair-inspects earlier-14201.dem -o repaired.dem recovers inspection starts from retained input history before map rewriting. Missing inputs and exact original poses cannot be inferred reliably. Conversion and trimming order can affect reconstructed poses.
- The 14201 conversion target and external profile overrides are retired. DemoWriter consumers discover s2dvr-upgrade beside their executable or via an absolute S2DVR_VERSION_UPGRADE path. Plain trimming needs no helper.

## Performance

See [release timings and replay validation](PERFORMANCE.md) for the full match, compact batch, raw trims and combined mode.

## Regression checks

~~~powershell
cargo test --locked -p cs2-demo-upgrade -p cs2-demo-upgrade-core -p extract-ref -p cs2-demo-upgrade-wasm
cargo test --manifest-path ../demo-writer/Cargo.toml --lib --locked
$env:CS2_LEGACY_DEMO = (Resolve-Path match.dem).Path
$env:CS2_LEGACY_ROUND = "12"
cargo test --release --locked -p cs2-demo-upgrade --test upgrade -- --include-ignored
~~~

The optional recording test checks byte parity between one-step and two-step trims, serial and parallel verification, passthrough, final header offsets and receipt output. Recordings are not distributed.

# Technical overview

## CS2 Demo structure

Because a newer CS2 only recognize its own schema and animation contract, upgrading a demo means translating the schema, rewriting every affected entity and baseline to match it, updating asset references, and recreating any new state the older server never recorded.


| Demo Component | Role |
| --- | --- |
| **File header & server info** | Declares the game patch version, build number, class count, and the session resource manifest (which models, particles, and assets to precache). |
| **Entity schema (`SendTables` & `ClassInfo`)** | Describes every entity class (players, weapons, grenades, map props) and the bit layout used to serialize each field. |
| **String tables & baselines** | Lookup tables for game assets, animation definitions, and instancebaseline default entity states that newly created entities inherit from. |
| **Packet frames (net messages)** | Tick by tick stream of game events, user messages (particles, effects), and delta-compressed entity creates, updates, and deletions. |
| **Full-packet checkpoints** | Periodic self-contained snapshots that allow seeking without replaying from the start of the demo. |


## Conversion process

`cs2-demo-upgrade` streams frames through a chain of in-memory upgrade stages in a single pass:

1. **File inspection.** Header getting parsed to validate supported range of patch vesion (`1.39.4.8`–`1.41.4.1`).
2. **Build stage chain.** Based on the patch version, the core decides what stages to run and precomputes schema mappings between source and target classes.
3. **Stream frames.** Each frame flows through the active stages. Unmodified frames pass straight through without decompression or recompression.
4. **Re-encode & write.** Modified frames are re-packed, compressed as needed, and written to a temporary `.partial` file alongside the destination path.
5. **Save & optional verify.** Once conversion finishes, the `.partial` file is renamed to the final output. With optional `--verify`, extra decode-back and structural checks run during and after conversion.

## Conversion stages

There were 3 breaking CS2 updates, and depending on demo version it goes through 1, 2, or all 3 stages. Across schema changing updates (Stages 1 and 3), the converter updates headers, swaps entity schemas, translates baselines and entities, updates resource manifests, and remaps moved asset ids. Each stage then handles what is specific to that update:

### Stage 1: pre 1.40.8.9 to 1.40.8.9 (Viewmodel & first AnimGraph2 update)

Patch `1.40.8.9` removed legacy separate viewmodel entities and moved weapons to AnimGraph2 models under `phase2/` paths.

- **Class & model updates**: Drops removed classes (such as old viewmodels and obsolete panorama entities) and remaps weapon models to their `phase2` AG2 equivalents.
- **Gameplay state recreation**: Tracks player positions across ticks to recreate pawn velocity, runs a weapon state machine to generate `1.40.8.9` weapon animation states (deploy, idle, shoot, reload, inspect, grenade pull/throw, C4 plant), updates player body-group mesh masks, and fixes legacy silenced gunshot sound ids.

### Stage 2: 1.40.8.9–1.41.2.9 to 1.41.3.0 (Weapon Model Path Cleanup)

Patch `1.41.3.0` moved `phase2` weapon models back to standard paths without changing the entity schema. Stage 2 bumps the version to `1.41.3.0`, swaps `phase2` weapon resource ids to their standard variantss on live entities, and watches `instancebaseline` entries so newly created weapons inheriting a `phase2` model get the standard model injected.

### Stage 3: Up to 1.41.4.1 to 1.41.5.5 (Second AG2 update & particle effects)

Patch `1.41.5.5` moved third-person player animation onto server serialized AnimGraph2 pose recipes, reorganized character asset paths and player skeleton bones, and moved weapon muzzle flashes and magazine drops onto explicit user messages.

- **Skeleton & animation tables**: Translates hit/ragdoll bone indices to the `1.41.5.5` player skeleton and injects the required animation lookup tables (worldmodel graph resources, character skeleton, and weapon skeletons).
- **Weapon & pawn linking**: Populates static AG2 controller fields on pawns, links each living pawn's secondary skeleton to its active weapon, switches held weapons into secondary-skeleton animation mode, and strips legacy sequence fields.
- **AG2 simulation & pose recipes**: Tracks each player's movement, view angles, stance, weapon actions, and damage events tick by tick, feeds them into a evaluator running CS2's worldmodel animation graphs and clips, and writes compact cached pose recipes (delta-updated each tick and reset on death).
- **Recreated weapon effects**: Emits muzzle-flash/shell-ejection particle messages and reload-timed magazine-drop messages into each tick's packet stream.

## Assets preparation & build packing

Upgrading demos requires Valve's schemas, model paths, skeletons, and animation graphs. These assets are extracted once into `data/*.json`, then packed into compressed binary blobs embedded directly into the executable during build process.


| Source | Tooling | Assets |
| --- | --- | --- |
| **CS2 game installs (VPKs)** | Scripts in `./scripts/` with `Source2Viewer-CLI` | Patch manifests, `phase2` weapon lists, model/resource remap tables, agent mesh groups, weapon skeletons, bone masks, and stripped AG2 graphs and clips. |
| **Native reference demos (`1.40.8.9`, `1.41.4.1`, `1.41.5.5`)** | `extract-ref` crate | Server-side structures unavailable in VPKs: entity schemas, invariant baseline defaults, animation lookup tables, and static AG2 pawn defaults—cross-checked across multiple demos to avoid leaking match-specific state. |


## Notes

- Research and *most* of the code in this project are AI-assisted.
- Thanks to [LaihoE/demoparser](https://github.com/LaihoE/demoparser) and [related projects](https://github.com/LaihoE/demoparser#acknowledgements) for researching on CS2 demo format, that made this tool possible.
- This project does not accept PRs without prior discussion.
- This project does not provide any technical support, but you are free to create an issue to report bugs.

# License notes

The source code of `cs2-demo-upgrade` is licensed under the **GNU General Public License v3.0 or later (GPL-3.0-or-later)**. You are free to use, modify, and redistribute it under the terms of the GPLv3, with no warranty.

This is an unofficial tool and is not affiliated with or endorsed by Valve. The GPL license applies only to this project's code; structural metadata extracted from CS2 files and demos (schemas, asset paths, skeleton and animation graph definitions in `data/`) remain the property of Valve and is used solely for demo compatibility conversion.

(C) 2026 ChetdeJong
