# FACEIT downloads in s2dvr-parser.exe

s2dvr-parser includes the Rust downloader. The default output root on Windows is D:\. Use --output to choose a different writable location.

## Portable setup

Copy `faceit.ini.example` to `faceit.ini` next to the parser. Leave existing local credentials in place when upgrading. The template contains the following settings.

```ini
[FACEIT]
DataApiKey =
DownloadToken =
DownloadDirectory = .\matches
Concurrency = 0
```

Fill in your own FACEIT Data API key and Downloads API token locally. See the [FACEIT Downloads API guide](https://docs.faceit.com/getting-started/Guides/download-api/) for access requirements. The package contains no credentials.

For separated secrets, `faceit.ini` may contain just this section. Detection order is `faceit.ini`
beside the executable, working-directory `faceit.ini`, executable-directory `config.ini`, then
working-directory `config.ini`. `--credentials <ini>` chooses an explicit credential file;
`--config <ini>` chooses an explicit parser configuration. `FACEIT_API_KEY` and
`FACEIT_DOWNLOAD_TOKEN` override credentials from the INI. `--output` and `--concurrency` override
download defaults. Do not commit a populated credential file; `faceit.ini` is gitignored.

## Commands

```powershell
# One match, download only. UUID, 1-UUID, and FACEIT /room/ links all work.
.\s2dvr-parser.exe fetch 1-cb038819-b0d0-4471-b25c-0e7468ab1eb1

# A batch: catalog collections and produce verified round clips.
.\s2dvr-parser.exe fetch --matches-file ace_matchids_april26.txt --mode trim

# Start trimming and replay/tick parsing as completed downloads become available.
.\s2dvr-parser.exe fetch --matches-file ace_matchids_april26.txt --mode parse --output D:\

# A player's 20 most recent CS2 matches.
.\s2dvr-parser.exe fetch --nickname PLAYER --limit 20 --mode parse

# Full help, or capability discovery for a host app.
.\s2dvr-parser.exe fetch --help
.\s2dvr-parser.exe --capabilities
```

Match text files accept one entry per line or whitespace/comma-separated entries, blank lines,
and `#` comments. Legacy `MM-DD-YY_ACECOUNTQUADCOUNT_1-UUID` and `1-UUID,ISO_TIMESTAMP`
rows are accepted too. CSV timestamps without a timezone are interpreted as UTC. Day prefixes
are ordering hints, marked `date_is_hint` in reports; the four digits after them are counts, not times.
A UUID and its `1-UUID` form are deduplicated, preferring exact timestamps over date hints.
Queue imports accept only `ace.txt`, `ace_*.txt`, or `ace-*.txt` (case insensitive).
`--matches-directory` reads and deduplicates only those ACE files recursively, ignoring QUAD,
general, filtered, and unapproved lists. It fails if there are no ACE lists; `--matches-file` rejects
non-ACE filenames. Explicit match IDs and player history remain available for manual requests.
An ACE filename identifies the source list; FACEIT metadata does not verify its kill count.
Every distinct demo resource
reported by a match is handled, including multiple maps in a series. Downloaded files preserve
the old single-map name, e.g. `D:\April26\1-<uuid>.dem.gz` or `.dem.zst`. Additional maps use
`1-<uuid>-map2.dem.gz`, etc. Month folders use the completed match's UTC month (start time fallback).
Selecting an explicit MonthYY destination, such as `--output D:\March26`, keeps that selected folder.
Valid existing files under these names are reused. The parser keeps its existing round-clip naming.

| Mode | Work after a download completes |
| --- | --- |
| `download` | Save and validate demos; no parser configuration needed |
| `trim` | Catalog enabled collections and write verified playable round DEM clips |
| `parse` | Trim, then generate configured replay/tick assets using the existing parser |

Collection, catalog, and trim filters come from the parser INI. Trim mode selects rounds containing
enabled collections; it is not a request to split every round of every match. Parse mode uses the
existing verified trim and replay workflow. Both modes honor the explicit `DeleteSourceAfterTrim`
setting: source archives are removed only after verified clips and catalog registrations succeed.
Partial selection runs retain originals. The current April/May job is configured for ACE, QUAD,
and MULTI trimming, without replay parsing. April downloads use the ACE source list only.

Anomalous supplies the generated-data root `%LOCALAPPDATA%\ANOMALOUS`. Catalogs live directly
under each registered month, e.g. `ANOMALOUS\April26\QUAD_April26.duckdb`. Replay parsing writes
S2Rs into that month's `ace`, `quad`, and `multi` folders with catalog-relative links. There is no
`_av`, `database`, or `tickcache` layer in the active layout. D: holds DEM archives and clips.
The host requires `folder-storage-v2`, migrates existing registered caches, and removes their old
trees after verified publication. Trim-only mode does not generate S2Rs.

## Batch operation and reruns

Up to `Concurrency` matches download at a time (0 selects automatic concurrency, 1–16 sets a limit). Parser calls are serialized
to avoid simultaneous writes to the same catalog. Ready files are processed as soon as available,
up to `--parse-batch-size` files per parser job (0 uses available memory and throughput, 1–64 sets a limit); downloading continues while
the parser works. Completed maps from a partially failed match can still be parsed.

Transfers stream to unique temporary `.part` files in the destination. The complete compressed
stream and CS2 signature are validated before publishing the final filename. This checks archive
integrity and the signature, not every packet's semantic validity; the parser performs deeper
checks. There is no arbitrary minimum size cutoff. Validation streams to a sink without saving an
extra decompressed copy. gzip, zstd, and raw DEM are supported. Downloads API retries honor numeric
`Retry-After` values; failed transfers retry with freshly signed URLs. Authorization failures are
reported explicitly, and absent demo URLs are reported as unavailable/not ready.

All API calls share one pacing and cooldown gate across concurrent workers. Live Data and Downloads
responses advertised `RateLimit-Limit: 20, 20;w=1`, `RateLimit-Remaining`, and `RateLimit-Reset`.
The gate learns advertised windows with 20% headroom (16 requests/second for that policy), uses
the tightest window, and pauses when the remaining budget is nearly exhausted. Before headers
are available it starts at 10 requests/second. HTTP 429 slows pacing adaptively; sustained successes
gradually restore it. `Retry-After` seconds and HTTP dates are honored without shortening long waits;
exponential retry backoff and small jitter cover missing headers and transient failures. A cooldown
also applies after the last retry so other workers cannot continue hammering the API. Finite download
count/byte quotas stop further signing. Negative quota sentinels are not interpreted as finite caps.
Cancellation interrupts waits. This gate coordinates workers in one process, not other apps using the key.

Rerunning the same batch validates and reuses completed files under these names, then attempts
unfinished work again. Existing corrupt files are reported and kept for inspection; move them aside
to retry. Interrupted partial transfers are removed; transfer-level resume is not implemented.
Ctrl+C cancels downloads and cooperatively cancels parser work. Completed files remain.

Each run writes `faceit-run-<timestamp>.json` in the report directory, updated as results arrive.
Use `--report-directory` to select it; the default is `%LOCALAPPDATA%\ANOMALOUS\jobs\FACEIT`
on Windows (or `logs/FACEIT` beside the executable when LocalAppData is unavailable).
Availability reports use the same directory. Reports stay separate from the demo drive.
It includes file paths, byte counts, SHA-256 hashes, reuse status, download errors, and parser job
errors. It contains no API credentials, signed URLs, or source URLs. Failed jobs or cancellation
produce a nonzero exit status. Empty or unavailable batches are not marked successful downloads.

## Host application and browser integration

S2DVR or another app can drive the same executable through `fetch --matches-file <path> --mode parse
--ndjson`. Download events include `started`, `downloading`, `download_progress`, `match_completed`,
and `retrying`; `fetch_finished` contains the final report. Parser progress uses the existing
s2dvr-parser event protocol. Parser diagnostics can still appear as ordinary stdout lines, so hosts
should handle complete JSON objects and ignore other lines, as for existing parser operations.
Only `fetch_finished` ends the entire job; a parser `finished` event ends an individual parser job.
Capabilities advertise `faceit-fetch`, `faceit-fetch-batch`, `faceit-fetch-pipeline`, and
`faceit-portable-ini`. This change exposes the backend; it does not edit S2DVR's UI.

CollectionBrowser also provides an expandable FACEIT panel with match input, batch-file and folder
pickers, session-only masked credentials, and Download / Download + Trim / Download + Trim + Parse
buttons. It loads the same INI, uses the same library, and registers the destination in its demo
directory list so parsed results can be browsed.

## Find the oldest available demos first

```powershell
# Adaptive availability search, then download + trim + parse oldest confirmed demos first.
.\s2dvr-parser.exe fetch --nickname PLAYER --oldest-available --search-days 365 --limit 20 --mode parse

# Inspect availability and save the queue without full demo transfers.
.\s2dvr-parser.exe fetch --matches-directory .\matches --oldest-available --discover-only

# Search an existing queue and remove only confirmed-unavailable links from that queue.
.\s2dvr-parser.exe fetch --matches-file ace_matchids_april26.txt --oldest-available --purge-expired --mode parse
```

The source is the supplied match list, player history, or both. FACEIT has no global list of all
downloadable demos in this integration. History queries specify explicit date bounds (default 365
days), with dense ranges split rather than exceeding the API's offset limit of 1000. At most 50000
completed history candidates are accepted; exceeding that limit requests a narrower date range.

Availability probes exchange a real demo resource for a signed URL, then request bytes 0–7 from
the CDN and check the archive prefix. Responses are dropped after the prefix, including when a CDN
ignores Range. Full downloads still undergo complete archive validation. A match with any unsaved
downloadable map is available; a match whose complete set of maps is already locally valid is saved.
Only explicit resource HTTP 404/410 responses for all unsaved maps establish unavailability.
Absent demo URLs and inconclusive content are unknown. Permission errors, network failures, and
exhausted rate limits abort discovery rather than moving the expiry boundary or purging links.

Exponential backward jumps bracket availability, binary refinement narrows the bracket, and older
scouts plus adjacent checks look for exceptions. Confirmed available matches enter the queue by
ascending `finished_at`. Default probe budget is 64; `--probe-budget` accepts 2–10000. This is a
sampled search, not a guarantee that availability is perfectly chronological. Older survivors or
holes can exist between unprobed matches; increase the budget to examine more candidates. No fixed
30-day deletion rule or calculated expiry timestamp is used.

`faceit-availability.json` is updated before queue cleanup, with a timestamped copy retained per run.
It records every measured outcome,
the oldest confirmed candidate, the oldest-first queue, budget exhaustion, and the number of older
unchecked candidates. `--discover-only` saves this report without full transfers. Search events are
`availability_probe` and `availability_search_finished`; capability discovery advertises
`faceit-oldest-available` and `faceit-expired-queue-cleanup`.

`--purge-expired` requires an input text file or queue directory. It atomically removes only positively unavailable
entries and keeps comments, other links, and validated local archives. The completed archives on
D: remain useful after the cloud copy expires. Temporary incomplete transfers already self-clean.
