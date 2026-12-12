use cs2_demo_upgrade_core::convert::{self, Verify};
use cs2_demo_upgrade_core::demo::{self, Demo};
use serde::Serialize;
use std::io::Cursor;
use tsify::{Ts, Tsify};
use wasm_bindgen::prelude::*;

#[derive(Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct DemoHeaderInfo {
	pub map: String,
	pub server: String,
	pub patch_version: i32,
	pub patch_version_formatted: String,
	pub build: i32,
	pub supported: bool,
	pub file_info_offset: u32,
}

#[derive(Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct DemoTrailerInfo {
	pub length: String,
	pub length_seconds: f32,
	pub ticks: i32,
	pub total_frames: u32,
}

#[derive(Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeProgress {
	pub stage: &'static str,
	pub done: usize,
	pub total: usize,
}

#[derive(Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeResult {
	#[serde(with = "serde_bytes")]
	#[tsify(type = "Uint8Array")]
	pub data: Vec<u8>,
	pub patch_from: i32,
	pub patch_from_formatted: String,
	pub patch_to: u32,
	pub patch_to_formatted: String,
	pub bytes_out: u64,
	pub bytes_in: u64,
	pub frames: usize,
}

#[wasm_bindgen]
extern "C" {
	#[wasm_bindgen(typescript_type = "((progress: UpgradeProgress) => void)")]
	pub type ProgressCallback;
}

fn format_err(err: impl std::fmt::Display) -> JsError {
	JsError::new(&format!("{err:#}"))
}

impl From<demo::DemoHeaderInfo> for DemoHeaderInfo {
	fn from(h: demo::DemoHeaderInfo) -> Self {
		Self {
			map: h.map_name,
			server: h.server_name,
			patch_version: h.patch_version,
			patch_version_formatted: demo::format_patch(h.patch_version),
			build: h.build_num,
			supported: convert::is_supported_patch(h.patch_version),
			file_info_offset: h.file_info_offset,
		}
	}
}

impl From<demo::DemoTrailerInfo> for DemoTrailerInfo {
	fn from(t: demo::DemoTrailerInfo) -> Self {
		Self {
			length: demo::info::format_duration(t.playback_seconds),
			length_seconds: t.playback_seconds,
			ticks: t.playback_ticks,
			total_frames: t.total_frames,
		}
	}
}

#[wasm_bindgen(js_name = parseDemoHeader)]
pub fn parse_demo_header(head: &[u8]) -> Result<Ts<DemoHeaderInfo>, JsError> {
	let header = demo::info::parse_header(head).map_err(format_err)?;
	DemoHeaderInfo::from(header).into_ts().map_err(format_err)
}

#[wasm_bindgen(js_name = parseDemoTrailer)]
pub fn parse_demo_trailer(tail: &[u8]) -> Result<Ts<DemoTrailerInfo>, JsError> {
	let trailer = demo::info::parse_trailer(tail).map_err(format_err)?;
	DemoTrailerInfo::from(trailer).into_ts().map_err(format_err)
}

#[wasm_bindgen(js_name = upgradeDemo)]
pub fn upgrade_demo(data: &[u8], on_progress: Option<ProgressCallback>) -> Result<Ts<UpgradeResult>, JsError> {
	let callback = on_progress
		.map(|cb| JsValue::from(cb).dyn_into::<js_sys::Function>())
		.transpose()
		.map_err(|_| JsError::new("onProgress must be a function"))?;

	let demo = Demo::parse(data).map_err(format_err)?;
	let out = Cursor::new(Vec::with_capacity(data.len()));
	let bytes_in = data.len();

	let mut emit = |progress: convert::Progress| {
		if let Some(cb) = &callback
			&& let Ok(val) = serde_wasm_bindgen::to_value(&UpgradeProgress {
				stage: progress.stage,
				done: progress.done,
				total: progress.total,
			}) {
			let _ = cb.call1(&JsValue::NULL, &val);
		}
	};

	let (cursor, report) = convert::upgrade(&demo, out, Verify::Off, 1, &mut emit).map_err(format_err)?;

	UpgradeResult {
		data: cursor.into_inner(),
		patch_from: report.patch_from,
		patch_from_formatted: demo::format_patch(report.patch_from),
		patch_to: report.patch_to,
		patch_to_formatted: demo::format_patch(report.patch_to as i32),
		bytes_out: report.bytes_out,
		bytes_in: bytes_in as u64,
		frames: report.port_14155.frames,
	}
	.into_ts()
	.map_err(format_err)
}
