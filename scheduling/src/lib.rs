//! Shared admission policy. The caller owns execution, ordering and commit boundaries.
mod storage;
pub mod topology;

use std::{path::Path, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Workload {
    Compact,
    Parse,
    Replay,
    Trim,
    Upgrade,
    Download,
}

/// Prefer performance cores for CPU work and respect process CPU restrictions.
pub fn cpu_threads() -> usize {
    static CORES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let performance = *CORES.get_or_init(|| topology::get_processor_topology().p_cores.len());
    let allowed = std::thread::available_parallelism().map_or(1, usize::from);
    if performance == 0 {
        allowed
    } else {
        performance.min(allowed)
    }
}

pub struct Scheduler {
    workload: Workload,
    storage: &'static str,
    readers: usize,
    ceiling: usize,
    target: usize,
    rate: Option<f64>,
    slow_samples: u8,
}

impl Scheduler {
    pub fn new(workload: Workload, path: &Path, workers: usize) -> Self {
        let (storage, readers) = storage::storage(path);
        Self::with_profile(
            workload,
            storage,
            readers,
            workers.max(1).min(cpu_threads()),
        )
    }

    fn with_profile(
        workload: Workload,
        storage: &'static str,
        readers: usize,
        cpus: usize,
    ) -> Self {
        use Workload::*;
        // Compute-heavy jobs can overlap CPU work even on a single rotating disk.
        let storage_cap = match storage {
            "HDD" => 4,
            "Network" => 3,
            "SSD" => 8,
            "NVMe" => 16,
            _ => 4,
        };
        let ceiling = match workload {
            Compact => (cpus * 2).clamp(2, 24),
            Download => cpus.min(storage_cap).min(8),
            Trim => cpus.min(storage_cap).min(12),
            Parse | Replay | Upgrade => cpus.min(storage_cap),
        };
        let target = match workload {
            Compact => ceiling.min(4),
            Download => ceiling.min(3),
            _ => ceiling,
        };
        Self {
            workload,
            storage,
            readers: readers.min(cpus),
            ceiling,
            target,
            rate: None,
            slow_samples: 0,
        }
    }

    pub fn storage(&self) -> &'static str {
        self.storage
    }
    pub fn readers(&self) -> usize {
        self.readers
    }
    pub fn ceiling(&self) -> usize {
        self.ceiling
    }
    pub fn target(&self) -> usize {
        self.target
    }

    pub fn budget(&self) -> u64 {
        let memory = topology::available_memory_bytes();
        if self.workload == Workload::Compact {
            return memory.map_or(64 << 20, |n| (n / 8).min(512 << 20));
        }
        memory.map_or(256 << 20, |n| n / 10 * 6)
    }

    /// Admit a contiguous prefix, always allowing one oversized item to make progress.
    pub fn count(&self, estimates: impl IntoIterator<Item = u64>) -> usize {
        let mut free = self.budget();
        let mut count = 0;
        for bytes in estimates.into_iter().take(self.target) {
            if count != 0 && bytes > free {
                break;
            }
            free = free.saturating_sub(bytes);
            count += 1;
        }
        count
    }

    /// Work is submitted in input order. Each callback must finish its range before
    /// returning so we can resample memory without counting old buffers twice.
    pub fn batches<E>(
        &mut self,
        total: usize,
        estimate: impl Fn(usize) -> u64,
        mut process: impl FnMut(std::ops::Range<usize>) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut offset = 0;
        while offset < total {
            let width = self.count((offset..total).map(&estimate));
            let started = std::time::Instant::now();
            process(offset..offset + width)?;
            self.observe(width, started.elapsed());
            offset += width;
        }
        Ok(())
    }

    /// File sizes vary. Require repeated slow windows before reducing parallelism,
    /// then probe one extra slot on recovery. Ignore partial windows and empty hits.
    pub fn observe(&mut self, completed: usize, elapsed: Duration) {
        if completed == 0 || elapsed.is_zero() {
            return;
        }
        let speed = completed as f64 / elapsed.as_secs_f64();
        let previous = self.rate.unwrap_or(speed);
        let rate = previous * 0.75 + speed * 0.25;
        self.rate = Some(rate);
        if self.workload == Workload::Compact {
            self.target = (rate * 1.5).ceil().clamp(1.0, self.ceiling as f64) as usize;
        } else if completed >= self.target {
            if speed < previous * 0.7 {
                self.slow_samples += 1;
                if self.slow_samples >= 2 {
                    self.target = (self.target - 1).max(1);
                    self.slow_samples = 0;
                }
            } else {
                self.slow_samples = 0;
                if speed >= previous * 0.95 {
                    self.target = (self.target + 1).min(self.ceiling);
                }
            }
        }
    }
}

/// Budget both input and converted buffers, plus per-job decoding scratch.
pub fn upgrade_bytes(bytes: u64, compressed: bool) -> u64 {
    bytes
        .saturating_mul(if compressed { 16 } else { 4 })
        .max(128 << 20)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn policy_respects_storage_cpu_and_pressure() {
        let mut plan = Scheduler::with_profile(Workload::Parse, "HDD", 1, 16);
        assert_eq!(plan.target(), 4);
        assert_eq!(plan.count([1, u64::MAX, 1]), 1);
        assert_eq!(plan.count([u64::MAX, 1]), 1);
        assert_eq!(plan.count([]), 0);
        plan.observe(4, Duration::from_secs(1));
        plan.observe(4, Duration::from_secs(4));
        plan.observe(4, Duration::from_secs(4));
        assert_eq!(plan.target(), 3);
        plan.observe(3, Duration::from_millis(400));
        assert_eq!(plan.target(), 4);
        assert_eq!(
            Scheduler::with_profile(Workload::Upgrade, "NVMe", 8, 2).ceiling(),
            2
        );
        assert_eq!(
            Scheduler::with_profile(Workload::Trim, "Network", 2, 12).ceiling(),
            3
        );
    }
    #[test]
    fn windows_keep_order_isolate_large_items_and_propagate_failure() {
        let mut schedule = Scheduler::with_profile(Workload::Trim, "SSD", 4, 3);
        let sizes = [1, 2, u64::MAX, 3, 4, 5];
        let mut seen = Vec::new();
        let result = schedule.batches(
            sizes.len(),
            |i| sizes[i],
            |range| {
                let stop = range.start == 2;
                seen.push(range);
                if stop {
                    Err("stop")
                } else {
                    Ok(())
                }
            },
        );
        assert_eq!(result, Err("stop"));
        assert_eq!(seen, [0..2, 2..3]);
    }

    #[test]
    fn compaction_tracks_measured_speed_and_skips_empty_samples() {
        let mut plan = Scheduler::with_profile(Workload::Compact, "HDD", 1, 16);
        plan.observe(8, Duration::from_secs(2));
        assert_eq!(plan.target(), 6);
        plan.observe(0, Duration::from_secs(80));
        assert_eq!(plan.target(), 6);
        assert_eq!(plan.readers(), 1);
    }
}
