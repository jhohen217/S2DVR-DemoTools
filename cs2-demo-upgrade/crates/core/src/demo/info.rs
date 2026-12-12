use crate::demo::frame::{HEADER_LEN, cmd, parse_file_header, read_frame};
use crate::demo::packet::field;
use crate::demo::pb;
use anyhow::{Context, Result, ensure};

#[derive(Clone, Debug)]
pub struct DemoHeaderInfo {
	pub map_name: String,
	pub server_name: String,
	pub patch_version: i32,
	pub build_num: i32,
	pub file_info_offset: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct DemoTrailerInfo {
	pub playback_seconds: f32,
	pub playback_ticks: i32,
	pub total_frames: u32,
}

pub fn format_duration(seconds: f32) -> String {
	let total = if seconds.is_finite() && seconds > 0.0 {
		seconds.round() as u64
	} else {
		0
	};

	let hours = total / 3600;
	let minutes = (total % 3600) / 60;
	let secs = total % 60;

	if hours > 0 {
		format!("{hours:02}:{minutes:02}:{secs:02}")
	} else {
		format!("{minutes:02}:{secs:02}")
	}
}

pub fn parse_header(head: &[u8]) -> Result<DemoHeaderInfo> {
	let (file_info_offset, _) = parse_file_header(head)?;
	let (frame, _) = read_frame(head, HEADER_LEN, 0).context("truncated DEM_FileHeader frame")?;
	ensure!(
		frame.cmd == cmd::FILE_HEADER,
		"expected DEM_FileHeader as first frame, got {}",
		frame.name()
	);
	let payload = frame.data()?;
	let patch_version = pb::get_varint(&payload, field::FILE_HEADER_PATCH_VERSION)?.map_or(0, pb::int32);
	let build_num = pb::get_varint(&payload, field::FILE_HEADER_BUILD_NUM)?.map_or(0, pb::int32);
	let map_name = pb::get_str(&payload, field::FILE_HEADER_MAP_NAME)?
		.unwrap_or_default()
		.to_string();
	let server_name = pb::get_str(&payload, field::FILE_HEADER_SERVER_NAME)?
		.unwrap_or_default()
		.to_string();

	Ok(DemoHeaderInfo {
		map_name,
		server_name,
		patch_version,
		build_num,
		file_info_offset,
	})
}

pub fn parse_trailer(tail: &[u8]) -> Result<DemoTrailerInfo> {
	let (frame, _) = read_frame(tail, 0, 0).context("truncated DEM_FileInfo frame")?;
	ensure!(
		frame.cmd == cmd::FILE_INFO,
		"expected DEM_FileInfo at file_info_offset, got {}",
		frame.name()
	);
	let payload = frame.data()?;
	let playback_seconds = pb::get_fixed32(&payload, field::FILE_INFO_PLAYBACK_TIME)?.map_or(0.0, f32::from_bits);
	let playback_ticks = pb::get_varint(&payload, field::FILE_INFO_PLAYBACK_TICKS)?.map_or(0, pb::int32);
	let total_frames = pb::get_varint(&payload, field::FILE_INFO_PLAYBACK_FRAMES)?
		.and_then(|v| u32::try_from(v).ok())
		.unwrap_or(0);

	Ok(DemoTrailerInfo {
		playback_seconds,
		playback_ticks,
		total_frames,
	})
}
