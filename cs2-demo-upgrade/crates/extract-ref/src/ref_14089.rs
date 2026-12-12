use anyhow::{Context, Result, ensure};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use cs2_demo_upgrade_core::demo::{self, Demo};
use serde::Serialize;
use std::path::{Path, PathBuf};

use crate::common::{
	ExtractedHeader, extract_header_and_schema, map_file, verify_header_invariance, write_pretty_json,
};

const TARGET_14089: u32 = 14089;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Reference14089Json {
	patch_version: u32,
	build_num: u32,
	max_classes: u32,
	send_tables: String,
	class_info: String,
}

fn extract_14089_one(path: &Path) -> Result<ExtractedHeader> {
	let map = map_file(path)?;
	let demo = Demo::parse(&map).with_context(|| format!("parse {}", path.display()))?;
	let (header, schema) = extract_header_and_schema(&demo, TARGET_14089)?;
	ensure!(
		!schema.classes.iter().any(|c| c.name == "CCSGOViewModel"),
		"14089 schema unexpectedly contains CCSGOViewModel"
	);
	Ok(header)
}

pub(crate) fn run_14089(demos: &[PathBuf], output: &Path) -> Result<()> {
	let first_path = &demos[0];
	let reference =
		extract_14089_one(first_path).with_context(|| format!("extract reference from {}", first_path.display()))?;

	for other_path in &demos[1..] {
		let candidate = extract_14089_one(other_path)
			.with_context(|| format!("extract reference from {}", other_path.display()))?;
		verify_header_invariance(first_path, &reference, other_path, &candidate)?;
	}

	let json = Reference14089Json {
		patch_version: reference.patch_version,
		build_num: reference.build_num,
		max_classes: reference.max_classes,
		send_tables: BASE64.encode(&reference.send_tables),
		class_info: BASE64.encode(&reference.class_info),
	};
	write_pretty_json(output, &json)?;

	println!(
		"wrote {} ({} demo(s) verified invariant: patch {}, build {}, max_classes {}, send_tables {} bytes, class_info {} bytes)",
		output.display(),
		demos.len(),
		demo::format_patch(reference.patch_version as i32),
		reference.build_num,
		reference.max_classes,
		reference.send_tables.len(),
		reference.class_info.len(),
	);
	Ok(())
}
