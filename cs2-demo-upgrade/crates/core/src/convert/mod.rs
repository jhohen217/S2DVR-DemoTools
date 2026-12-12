#[cfg(feature = "pack-assets")]
pub(crate) mod bench;
#[cfg(feature = "pack-assets")]
pub(crate) mod common;
pub mod field_ops;
#[cfg(feature = "pack-assets")]
pub(crate) mod manifest;
#[cfg(feature = "pack-assets")]
mod pipeline;
#[cfg(all(feature = "pack-assets", not(target_arch = "wasm32")))]
pub(crate) mod pool;
#[cfg(feature = "pack-assets")]
pub mod port_14089;
#[cfg(feature = "pack-assets")]
pub mod port_14130;
pub mod port_14155;
#[cfg(feature = "pack-assets")]
pub(crate) mod progress;
#[cfg(feature = "pack-assets")]
pub(crate) mod resource;
pub mod schema_map;
pub mod string_tables;

#[cfg(all(feature = "pack-assets", feature = "bench-timings"))]
pub use bench::{BenchTimings, StageTimings};
#[cfg(feature = "pack-assets")]
pub use pipeline::{TARGET_PATCH, UpgradeReport, is_supported_patch, upgrade};
#[cfg(feature = "pack-assets")]
pub use port_14155::check_output;
#[cfg(feature = "pack-assets")]
pub use progress::Progress;

/// Opt-in checks that redo work to confirm the output; guards against writing bad data always run.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Verify {
	#[default]
	Off,
	On,
}
