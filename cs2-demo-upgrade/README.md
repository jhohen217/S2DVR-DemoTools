# S2DVR Upgrade · What changed

**[Download DemoTools](https://github.com/jhohen217/S2DVR-DemoTools/releases/latest)** · [Command guide](USAGE.md) · [Benchmark details](PERFORMANCE.md#verified-conversion-against-chetdejong-v102)

## Updates in DemoTools through v1.10.0

- **Compressed inputs.** Convert `.dem.gz` and `.dem.zst` recordings directly alongside ordinary `.dem` files.
- **Historical maps by default.** Resolve compatible Workshop maps from the installed CS2 compatibility table or the bundled fallback. Keep the source patch and build. Use `--no-map-compat` for the current map. A compatible map can differ from the exact version the server used.
- **Model repair.** New conversions update retired model paths and resource IDs. `repair-models` can fix affected 14155 and 14201 copies without the original demo.
- **Embedded history.** `metadata` reports trim, upgrade and repair versions, the original map and recorded edits when available. The parser carries history into DuckDB and S2R.
- **Reversible edits in the [companion writer](../README.md#selective-undo-and-redo).** Toggle individual edits, including lighting, map swaps, switches and inspections. Cascade restores linked edits together. Strict rejects conflicts. Adaptive can move an inspection up to 64 ticks or use another active item on the same player. Independent scalar changes can share a packet when their original values are verifiable.

## Changes from ChetdeJong v1.0.2

| Feature | What changed |
| --- | --- |
| Round and tick trimming | Extract a live round, consecutive rounds, a list of separate clips or a tick range. Round numbering accounts for match restarts. Preview the selection with `--dry-run`. |
| Trim and upgrade | Convert only the selected footage with `trim --upgrade`. Multiple clips from one match share the same source parse. |
| Conversion speed | Reuse decoded entity updates, packet streams and animation fields. With at least six threads per file, verification reads completed output while conversion continues. |
| Batch processing | Use up to 16 workers for batches of eight or more clips up to 16 MiB each. Larger or mixed inputs share the thread budget across up to four files. |
| Seeking in trimmed demos | Preserve sparse baseline updates across checkpoints and verify that the correct entity classes are available after a seek. |
| Extra verification | Use `verify --roundtrip-limit` to decode and re-encode a selected number of packets with DemoWriter. |
| Modern recordings | Pass demos on protocol 14155 or newer through byte for byte during ordinary conversion. This includes existing 14201 files. |
| Inspection recovery | Recover inspection starts from retained player inputs in older 14201 conversions with `repair-inspects`. Missing inputs and exact original poses cannot be reconstructed. |
| Automation | Write a candidate and a JSON receipt with `--out`, audit without saving a candidate, or skip previously verified files when their hashes match. A binary pipe connects the converter to other tools. |

## Verified conversion speed

In a [five-run comparison](PERFORMANCE.md#verified-conversion-against-chetdejong-v102), the DemoTools v1.10.0 upgrader ran **1.74×** as fast on a full match, **1.59×** on one round and **2.41×** on a batch of 22 clips. Both tools targeted 1.41.5.5 with verification enabled.

## Credits and license

Based on [ChetdeJong’s v1.0.2](https://github.com/ChetdeJong/cs2-demo-upgrade/tree/0224e04c3e3631e232bcbe640263fa0b2f23a403). See the [original conversion stages](https://github.com/ChetdeJong/cs2-demo-upgrade/blob/0224e04c3e3631e232bcbe640263fa0b2f23a403/README.md#conversion-stages) and [LaihoE’s demo format research](https://github.com/LaihoE/demoparser).

Copyright © 2026 ChetdeJong. [GPL-3.0-or-later](LICENSE), without warranty. Valve retains ownership of its game data. This project is unofficial and has no affiliation with Valve.
