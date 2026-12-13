use anyhow::{Context, Result};

pub mod bits;
pub mod frame;
pub mod info;
pub mod netmsg;
pub mod packet;
pub mod provenance;
pub mod pb;
pub mod stringtable;
pub mod verify;
pub mod writer;

pub use frame::{Demo, Frame, cmd};
pub use info::{DemoHeaderInfo, DemoTrailerInfo};
pub use netmsg::{NetMessage, Stream};
pub use writer::DemoWriter;

pub fn patch_version(demo: &Demo<'_>) -> Result<i32> {
	let header = demo
		.first(cmd::FILE_HEADER)
		.context("demo has no DEM_FileHeader")?
		.data()?;
	Ok(pb::get_varint(&header, packet::field::FILE_HEADER_PATCH_VERSION)?.map_or(0, pb::int32))
}

pub fn format_patch(patch: i32) -> String {
	if patch >= 10_000 {
		format!(
			"{}.{}.{}.{}",
			patch / 10_000,
			(patch / 100) % 100,
			(patch / 10) % 10,
			patch % 10
		)
	} else {
		patch.to_string()
	}
}
