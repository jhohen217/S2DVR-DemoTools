//! Compact already-cut rounds. Only the two short-header offsets may change in retained bytes.
mod platform;

use crate::frame;
use anyhow::{ensure, Context, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;

#[derive(clap::Args)]
pub(crate) struct Args {
    /// Folders to process in order. Only direct *_r<number>.dem children are eligible.
    #[arg(required = true)]
    folders: Vec<PathBuf>,
    /// Directory for the exclusive queue lock, controls, progress and per-folder journals.
    #[arg(long)]
    state: PathBuf,
    /// Explicitly allow verified atomic replacement of existing round clips.
    #[arg(long, required = true)]
    in_place: bool,
    /// Stop after this many checks, including checkpoint hits (zero is unlimited).
    #[arg(long, default_value_t = 0)]
    limit: usize,
    /// Publish status.json without printing progress to stdout.
    #[arg(long)]
    quiet: bool,
}

fn round_clip(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    let Some((prefix, suffix)) = stem.rsplit_once('_') else {
        return false;
    };
    let Some(round) = suffix.strip_prefix(['r', 'R']) else {
        return false;
    };
    ext.eq_ignore_ascii_case("dem")
        && !prefix.is_empty()
        && !round.is_empty()
        && round.bytes().all(|b| b.is_ascii_digit())
}

fn clips(folder: &Path) -> Result<Vec<PathBuf>> {
    ensure!(folder.symlink_metadata()?.is_dir(), "expected a directory");
    let mut files = Vec::new();
    for item in fs::read_dir(folder)? {
        let item = item?;
        if item.file_type()?.is_file() && item.file_name().to_str().is_some_and(round_clip) {
            files.push(item.path());
        }
    }
    files.sort_by_cached_key(|p| p.file_name().unwrap().to_ascii_lowercase());
    Ok(files)
}

type Fingerprint = (u64, u64);

fn fingerprint(meta: &fs::Metadata) -> Result<Fingerprint> {
    ensure!(meta.is_file(), "expected a regular file");
    let nanos = meta.modified()?.duration_since(UNIX_EPOCH)?.as_nanos();
    Ok((meta.len(), nanos.try_into()?))
}

#[derive(Serialize, Deserialize)]
struct Checkpoint {
    name: String,
    fingerprint: Fingerprint,
}

fn journal(path: &Path) -> Result<HashMap<String, Fingerprint>> {
    let mut known = HashMap::new();
    if path.try_exists()? {
        for line in BufReader::new(File::open(path)?).lines() {
            // A partial final record after interruption simply requires another inspection.
            if let Ok(entry) = serde_json::from_str::<Checkpoint>(&line?) {
                known.insert(entry.name, entry.fingerprint);
            }
        }
    }
    Ok(known)
}

fn strip(data: &mut Vec<u8>) -> Result<()> {
    let (frames, end) = frame::scan(data)?;
    ensure!(end == data.len(), "trailing partial frame");
    ensure!(
        frames
            .first()
            .is_some_and(|f| f.cmd == frame::CMD_FILE_HEADER),
        "missing file header"
    );
    let mut targets = [
        (8, frame::CMD_FILE_INFO, false),
        (12, frame::CMD_SPAWN_GROUPS, false),
    ];
    let original: [u8; frame::HEADER_LEN] = data[..frame::HEADER_LEN].try_into()?;
    let mut dest = frame::HEADER_LEN;
    for f in frames {
        let start = f.frame_offset as usize;
        for (slot, cmd, found) in &mut targets {
            let offset = u32::from_le_bytes(original[*slot..*slot + 4].try_into()?);
            if start == offset as usize {
                ensure!(f.cmd == *cmd, "unexpected demo offset target");
                data[*slot..*slot + 4].copy_from_slice(&u32::try_from(dest)?.to_le_bytes());
                *found = true;
            }
        }
        if !frame::is_animation(f.cmd) {
            let end = f.end_offset as usize;
            if start != dest {
                data.copy_within(start..end, dest);
            }
            dest += end - start;
        }
    }
    ensure!(targets.iter().all(|t| t.2), "unsupported demo offsets");
    data.truncate(dest);
    Ok(())
}

struct Input {
    path: PathBuf,
    original: Fingerprint,
}

fn prepare(input: &Input) -> Result<Vec<u8>> {
    let mut file = File::open(&input.path)?;
    ensure!(platform::single_link(&file)?, "linked file");
    ensure!(
        fingerprint(&file.metadata()?)? == input.original,
        "source changed before read"
    );
    let mut data = Vec::new();
    data.try_reserve_exact(input.original.0.try_into()?)?;
    data.resize(input.original.0.try_into()?, 0);
    file.read_exact(&mut data)?;
    strip(&mut data)?;
    Ok(data)
}

fn publish(input: &Input, data: &[u8]) -> Result<Fingerprint> {
    let path = &input.path;
    let check_source = || -> Result<()> {
        ensure!(
            fingerprint(&path.symlink_metadata()?)? == input.original,
            "source changed while processing"
        );
        ensure!(platform::single_link(&File::open(path)?)?, "linked file");
        Ok(())
    };
    if data.len() as u64 == input.original.0 {
        check_source()?;
        return Ok(input.original);
    }
    let mut temp = NamedTempFile::new_in(path.parent().context("missing parent")?)?;
    temp.write_all(data)?;
    temp.as_file().sync_all()?;
    let mut staged = temp.reopen()?;
    ensure!(
        staged.metadata()?.len() == data.len() as u64,
        "wrong output length"
    );
    let mut buffer = vec![0; 256 << 10];
    for chunk in data.chunks(buffer.len()) {
        staged.read_exact(&mut buffer[..chunk.len()])?;
        ensure!(
            &buffer[..chunk.len()] == chunk,
            "written demo did not match retained bytes"
        );
    }
    drop(staged);
    check_source()?;
    let written = temp.persist(path).map_err(|err| err.error)?;
    drop(written);
    let result = fingerprint(&path.symlink_metadata()?)?;
    ensure!(result.0 == data.len() as u64, "published file size changed");
    Ok(result)
}

#[derive(Default, Serialize)]
struct Status {
    host: String,
    pid: u32,
    date_folders: Vec<String>,
    folder: String,
    total: usize,
    folder_checked: usize,
    remaining: usize,
    queue_remaining: usize,
    queue_eta_seconds: Option<u64>,
    checked: usize,
    compacted: usize,
    inspected: usize,
    skipped: usize,
    errors: usize,
    bytes_saved: u64,
    input_bytes: u64,
    demos_per_second: f64,
    status: &'static str,
    updated_at: f64,
    file: Option<String>,
    storage: &'static str,
    batch_size: usize,
    read_threads: usize,
    #[serde(skip)]
    active: Duration,
}

impl Status {
    fn show(&mut self, args: &Args, status: &'static str) -> Result<()> {
        self.status = status;
        self.remaining = self.total - self.folder_checked;
        self.updated_at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64();
        if !self.active.is_zero() {
            self.demos_per_second = self.inspected as f64 / self.active.as_secs_f64();
        }
        self.queue_eta_seconds = if self.queue_remaining == 0 {
            Some(0)
        } else if self.inspected >= 5 && self.demos_per_second > 0.0 {
            Some((self.queue_remaining as f64 / self.demos_per_second).ceil() as u64)
        } else {
            None
        };
        let next = args.state.join("status.next");
        fs::write(&next, serde_json::to_vec(&self)?)?;
        for attempt in 0..=5 {
            match fs::rename(&next, args.state.join("status.json")) {
                Ok(()) => break,
                Err(e) if attempt < 5 && e.kind() == io::ErrorKind::PermissionDenied => {
                    std::thread::sleep(Duration::from_millis(40));
                }
                Err(e) => return Err(e.into()),
            }
        }
        if !args.quiet {
            println!(
                "{status} {} {}/{} | {:.2} demos/s | {} errors | {} left in queue",
                self.folder,
                self.folder_checked,
                self.total,
                self.demos_per_second,
                self.errors,
                self.queue_remaining
            );
        }
        Ok(())
    }

    fn stop_requested(&mut self, args: &Args) -> Result<bool> {
        let pause = args.state.join("pause");
        let stop = args.state.join("stop");
        if pause.try_exists()? && !stop.try_exists()? {
            self.show(args, "Paused")?;
            while pause.try_exists()? && !stop.try_exists()? {
                std::thread::sleep(Duration::from_millis(100));
            }
            if !stop.try_exists()? {
                self.show(args, "Running")?;
            }
        }
        Ok(stop.try_exists()? || (args.limit > 0 && self.checked >= args.limit))
    }
}

// Aim for short read bursts. Memory and CPU limits take precedence over measured speed.
fn batch_target(rate: f64, cpus: usize) -> usize {
    let cap = (cpus * 2).clamp(2, 24);
    if rate == 0.0 {
        return cap.min(4);
    }
    (rate * 1.5).ceil().clamp(1.0, cap as f64) as usize
}

pub(crate) fn run(args: &Args) -> Result<()> {
    ensure!(args.in_place, "compact requires --in-place");
    fs::create_dir_all(&args.state)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(args.state.join("queue.lock"))?;
    lock.try_lock().context("archive queue already locked")?;
    for flag in ["stop", "pause"] {
        match fs::remove_file(args.state.join(flag)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    let mut row = Status {
        host: std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_default(),
        pid: std::process::id(),
        ..Status::default()
    };
    let mut queue = Vec::new();
    for folder in &args.folders {
        let name = folder
            .file_name()
            .and_then(|n| n.to_str())
            .context("expected a named folder")?
            .to_owned();
        ensure!(
            !row.date_folders
                .iter()
                .any(|n| n.eq_ignore_ascii_case(&name)),
            "duplicate folder name {name}"
        );
        row.date_folders.push(name.clone());
        let files = clips(folder).with_context(|| format!("listing {}", folder.display()))?;
        row.queue_remaining += files.len();
        queue.push((folder, name, files));
    }
    let cpus = std::thread::available_parallelism().map_or(1, usize::from);
    let mut errors = OpenOptions::new()
        .create(true)
        .append(true)
        .open(args.state.join("errors.log"))?;
    let mut io_errors = 0;
    for (folder, name, files) in queue {
        row.folder = name;
        row.total = files.len();
        row.folder_checked = 0;
        row.file = None;
        let (storage, threads) = platform::storage(folder);
        row.storage = storage;
        row.read_threads = threads.min(cpus);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(row.read_threads)
            .build()?;
        let journal_path = args.state.join(format!("{}.jsonl", row.folder));
        let known = journal(&journal_path)?;
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&journal_path)?;
        row.show(args, "Running")?;
        let mut last = Instant::now();
        let mut rate = 0.0;
        while row.folder_checked < files.len() {
            if row.stop_requested(args)? {
                return row.show(args, "Stopped");
            }
            let mut target = batch_target(rate, cpus);
            if args.limit != 0 {
                target = target.min(args.limit - row.checked);
            }
            let budget = platform::budget();
            let mut buffered = 0_u64;
            let mut batch = Vec::new();
            for path in files[row.folder_checked..].iter().take(target) {
                let meta = path
                    .symlink_metadata()
                    .map_err(anyhow::Error::from)
                    .and_then(|m| fingerprint(&m));
                let name = path.file_name().unwrap().to_str().unwrap();
                let cached = meta.as_ref().is_ok_and(|fp| known.get(name) == Some(fp));
                let bytes = if cached {
                    0
                } else {
                    meta.as_ref().map_or(0, |fp| fp.0)
                };
                if !batch.is_empty() && bytes > budget.saturating_sub(buffered) {
                    break;
                }
                buffered += bytes;
                batch.push((path, meta, cached));
            }
            row.batch_size = batch.len();
            let started = Instant::now();
            let prepared: Vec<_> = pool.install(|| {
                batch
                    .into_par_iter()
                    .map(|(path, meta, cached)| {
                        let result = meta.and_then(|original| {
                            if cached {
                                return Ok(None);
                            }
                            let input = Input {
                                path: path.clone(),
                                original,
                            };
                            let data = prepare(&input)?;
                            Ok(Some((input, data)))
                        });
                        (path, result)
                    })
                    .collect()
            });
            let mut elapsed = started.elapsed();
            let before = row.inspected;
            for (path, result) in prepared {
                if row.stop_requested(args)? {
                    return row.show(args, "Stopped");
                }
                let write_start = Instant::now();
                let name = path.file_name().unwrap().to_str().unwrap().to_owned();
                row.file = Some(name.clone());
                let result = result.and_then(|item| match item {
                    Some((input, data)) => Ok(Some((input.original.0, publish(&input, &data)?))),
                    None => Ok(None),
                });
                match result {
                    Ok(entry) => {
                        io_errors = 0;
                        if let Some((size, fingerprint)) = entry {
                            row.inspected += 1;
                            row.input_bytes += size;
                            row.bytes_saved += size - fingerprint.0;
                            if size != fingerprint.0 {
                                row.compacted += 1;
                            } else {
                                row.skipped += 1;
                            }
                            writeln!(
                                log,
                                "{}",
                                serde_json::to_string(&Checkpoint { name, fingerprint })?
                            )?;
                        } else {
                            row.skipped += 1;
                        }
                    }
                    Err(err) => {
                        row.errors += 1;
                        io_errors = if err.is::<io::Error>() {
                            io_errors + 1
                        } else {
                            0
                        };
                        writeln!(errors, "{} - {err:#}", path.display())?;
                    }
                }
                elapsed += write_start.elapsed();
                row.checked += 1;
                row.folder_checked += 1;
                row.queue_remaining -= 1;
                if io_errors >= 5 {
                    row.show(args, "Stopped after repeated I/O errors")?;
                    anyhow::bail!("five consecutive I/O errors");
                }
            }
            let inspected = row.inspected - before;
            if inspected > 0 {
                row.active += elapsed;
                let speed = inspected as f64 / elapsed.as_secs_f64().max(0.001);
                rate = if rate == 0.0 {
                    speed
                } else {
                    0.75 * rate + 0.25 * speed
                };
            }
            if last.elapsed() >= Duration::from_secs(2) {
                row.show(args, "Running")?;
                last = Instant::now();
            }
        }
        row.show(args, "Folder complete")?;
    }
    row.show(args, "Finished")?;
    ensure!(
        row.errors == 0,
        "{} clips failed; see errors.log",
        row.errors
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(animation: bool) -> Vec<u8> {
        let mut demo = frame::MAGIC.to_vec();
        demo.resize(frame::HEADER_LEN, 0);
        demo.extend([1, 0, 0]);
        if animation {
            demo.extend([16 | 64, 0, 2, 99, 98]);
        }
        demo.extend([7, 1, 3, 1, 2, 3]);
        let groups = demo.len() as u32;
        demo.extend([15, 1, 0]);
        if animation {
            demo.extend([17, 1, 1, 99]);
        }
        let info = demo.len() as u32;
        demo.extend([2, 1, 0]);
        demo[8..12].copy_from_slice(&info.to_le_bytes());
        demo[12..16].copy_from_slice(&groups.to_le_bytes());
        demo
    }

    #[test]
    fn preserves_raw_frames_and_repairs_both_offsets() {
        let mut data = sample(true);
        strip(&mut data).unwrap();
        assert_eq!(data, sample(false));
        strip(&mut data).unwrap();
        assert_eq!(data, sample(false));
        data.push(1);
        assert!(strip(&mut data).is_err());
        let mut invalid = sample(true);
        invalid[8..12].fill(0);
        assert!(strip(&mut invalid).is_err());
    }

    #[test]
    fn checked_publication_rejects_changed_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip_r1.dem");
        fs::write(&path, sample(true)).unwrap();
        let original = fingerprint(&path.metadata().unwrap()).unwrap();
        let input = Input { path, original };
        let data = prepare(&input).unwrap();
        fs::write(&input.path, b"changed").unwrap();
        assert!(publish(&input, &data).is_err());
        assert_eq!(fs::read(&input.path).unwrap(), b"changed");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn round_filter_and_batch_limits() {
        for file in [
            "full.dem",
            "sample_r.dem",
            "sample_r1.dem.zst",
            "_r1.dem",
            "full_r2a.dem",
        ] {
            assert!(!round_clip(file));
        }
        assert!(round_clip("1-foo_R12.DEM"));
        assert_eq!(batch_target(2.0, 8), 3);
        assert_eq!(batch_target(20.0, 2), 4);
        assert_eq!(batch_target(100.0, 32), 24);
    }
}
