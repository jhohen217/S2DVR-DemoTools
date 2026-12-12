mod build_ag2;
mod build_ag2_types;

use anyhow::{Context, Result, ensure};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const REFERENCE_14089: &str = "14089_reference";
const MANIFEST_14089: &str = "14089_manifest";
const PHASE2_WEAPONS_14089: &str = "14089_phase2_weapons";
const MESH_GROUPS_14089: &str = "14089_mesh_groups";
const TARGET_14155: &str = "14155_target";
const REMAP_14155: &str = "14155_remap";
const MESH_GROUPS_14155: &str = "14155_mesh_groups";
const GRAPHS_14155: &str = "14155_graphs";
const CLIPS_14155: &str = "14155_clips";
const BONE_MASKS_14155: &str = "14155_bone_masks";
const WEAPON_SKELETONS_14155: &str = "14155_weapon_skeletons";
const AG2_14155: &str = "14155_ag2";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reference14089Json {
	patch_version: u32,
	build_num: u32,
	max_classes: u32,
	send_tables: String,
	class_info: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TableEntryJson {
	key: String,
	data: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnimTaskTypesJson {
	flags: i32,
	fixed_size: bool,
	size_bits: i32,
	varint_bitcounts: bool,
	data_compressed: bool,
	entries: Vec<TableEntryJson>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnimAssetDataJson {
	flags: i32,
	fixed_size: bool,
	size_bits: i32,
	varint_bitcounts: bool,
	data_compressed: bool,
	worldmodel_graph_key: String,
	worldmodel_graph_version: u32,
	worldmodel_graph_resources: Vec<String>,
	character_skeleton_key: String,
	character_skeleton_data: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FieldDefaultJson {
	path: Vec<i32>,
	bit_len: u32,
	bits: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BaselineClassJson {
	class_name: String,
	fields: Vec<FieldDefaultJson>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target14155Json {
	patch_version: u32,
	build_num: u32,
	max_classes: u32,
	send_tables: String,
	class_info: String,
	anim_task_types: AnimTaskTypesJson,
	anim_asset_data: AnimAssetDataJson,
	pawn_static_ag2: Vec<FieldDefaultJson>,
	baseline_defaults: Vec<BaselineClassJson>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemapPathJson {
	new_path: String,
	old_id: String,
	new_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Remap14155Json {
	paths: Vec<RemapPathJson>,
	dirs: BTreeMap<String, String>,
	known_ids: Vec<String>,
}

fn write_u8(out: &mut Vec<u8>, value: u8) {
	out.push(value);
}

fn write_bool(out: &mut Vec<u8>, value: bool) {
	write_u8(out, u8::from(value));
}

fn write_u16(out: &mut Vec<u8>, value: u16) {
	out.extend_from_slice(&value.to_le_bytes());
}

fn write_opt_u16(out: &mut Vec<u8>, value: i32, node_count: usize, ctx: &str) -> Result<()> {
	if value == -1 {
		write_u16(out, u16::MAX);
		return Ok(());
	}
	write_node_idx(out, value, node_count, ctx)
}

fn write_node_idx(out: &mut Vec<u8>, value: i32, node_count: usize, ctx: &str) -> Result<()> {
	let idx = usize::try_from(value).with_context(|| format!("{ctx}: negative node index {value}"))?;
	ensure!(idx < node_count, "{ctx}: node index {idx} >= {node_count}");
	write_u16(out, u16::try_from(idx).context("node index exceeds u16")?);
	Ok(())
}

fn write_u32(out: &mut Vec<u8>, value: u32) {
	out.extend_from_slice(&value.to_le_bytes());
}

fn write_i32(out: &mut Vec<u8>, value: i32) {
	out.extend_from_slice(&value.to_le_bytes());
}

fn write_f32(out: &mut Vec<u8>, value: f32) {
	ensure_finite(value);
	out.extend_from_slice(&value.to_bits().to_le_bytes());
}

fn ensure_finite(value: f32) {
	assert!(value.is_finite(), "non-finite f32 in packed asset: {value}");
}

fn write_u64(out: &mut Vec<u8>, value: u64) {
	out.extend_from_slice(&value.to_le_bytes());
}

fn write_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
	write_u32(out, u32::try_from(bytes.len()).expect("asset slice exceeds u32"));
	out.extend_from_slice(bytes);
}

fn write_str(out: &mut Vec<u8>, value: &str) {
	write_bytes(out, value.as_bytes());
}

fn write_snappy(out_dir: &Path, name: &str, raw: &[u8]) -> Result<()> {
	let compressed = snap::raw::Encoder::new()
		.compress_vec(raw)
		.with_context(|| format!("compress {name}"))?;
	let dest = out_dir.join(format!("{name}.bin"));
	fs::write(&dest, compressed).with_context(|| format!("write {}", dest.display()))
}

fn read_json<T: for<'de> Deserialize<'de>>(data_dir: &Path, name: &str) -> Result<T> {
	let path = data_dir.join(format!("{name}.json"));
	println!("cargo:rerun-if-changed={}", path.display());
	let text = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
	serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))
}

fn pack_14089_reference(data_dir: &Path, out_dir: &Path, name: &str) -> Result<()> {
	let json: Reference14089Json = read_json(data_dir, name)?;
	let send_tables = BASE64
		.decode(&json.send_tables)
		.with_context(|| format!("decode {name}.json sendTables"))?;
	let class_info = BASE64
		.decode(&json.class_info)
		.with_context(|| format!("decode {name}.json classInfo"))?;

	let mut buf = Vec::with_capacity(20 + send_tables.len() + class_info.len());
	write_u32(&mut buf, json.patch_version);
	write_u32(&mut buf, json.build_num);
	write_u32(&mut buf, json.max_classes);
	write_bytes(&mut buf, &send_tables);
	write_bytes(&mut buf, &class_info);
	write_snappy(out_dir, name, &buf)
}

fn pack_string_list(data_dir: &Path, out_dir: &Path, name: &str) -> Result<()> {
	let items: Vec<String> = read_json(data_dir, name)?;
	let mut buf = Vec::new();
	write_u32(&mut buf, u32::try_from(items.len()).expect("string list exceeds u32"));
	for item in &items {
		write_str(&mut buf, item);
	}
	write_snappy(out_dir, name, &buf)
}

fn pack_string_list_map(data_dir: &Path, out_dir: &Path, name: &str) -> Result<()> {
	let map: BTreeMap<String, Vec<String>> = read_json(data_dir, name)?;
	let mut buf = Vec::new();
	write_u32(&mut buf, u32::try_from(map.len()).expect("string list map exceeds u32"));
	for (key, items) in &map {
		write_str(&mut buf, key);
		write_u32(&mut buf, u32::try_from(items.len()).expect("string list exceeds u32"));
		for item in items {
			write_str(&mut buf, item);
		}
	}
	write_snappy(out_dir, name, &buf)
}

fn write_field_defaults(out: &mut Vec<u8>, fields: &[FieldDefaultJson], ctx_name: &str) -> Result<()> {
	write_u32(
		out,
		u32::try_from(fields.len()).expect("field default list exceeds u32"),
	);
	for (idx, field) in fields.iter().enumerate() {
		anyhow::ensure!(
			!field.path.is_empty() && field.path.len() <= 6,
			"{ctx_name}[{idx}] invalid path length {}",
			field.path.len()
		);
		let decoded = BASE64
			.decode(&field.bits)
			.with_context(|| format!("decode {ctx_name}[{idx}] bits"))?;
		anyhow::ensure!(
			(field.bit_len as usize).div_ceil(8) == decoded.len(),
			"{ctx_name}[{idx}] bit_len {} byte count mismatch with decoded length {}",
			field.bit_len,
			decoded.len()
		);
		write_u8(out, u8::try_from(field.path.len()).unwrap());
		for &step in &field.path {
			write_i32(out, step);
		}
		write_u32(out, field.bit_len);
		write_bytes(out, &decoded);
	}
	Ok(())
}

fn pack_14155_target(data_dir: &Path, out_dir: &Path, name: &str) -> Result<Vec<String>> {
	let json: Target14155Json = read_json(data_dir, name)?;
	let send_tables = BASE64
		.decode(&json.send_tables)
		.with_context(|| format!("decode {name}.json sendTables"))?;
	let class_info = BASE64
		.decode(&json.class_info)
		.with_context(|| format!("decode {name}.json classInfo"))?;

	let mut buf = Vec::new();
	write_u32(&mut buf, json.patch_version);
	write_u32(&mut buf, json.build_num);
	write_u32(&mut buf, json.max_classes);
	write_bytes(&mut buf, &send_tables);
	write_bytes(&mut buf, &class_info);

	let tasks = &json.anim_task_types;
	write_i32(&mut buf, tasks.flags);
	write_bool(&mut buf, tasks.fixed_size);
	write_i32(&mut buf, tasks.size_bits);
	write_bool(&mut buf, tasks.varint_bitcounts);
	write_bool(&mut buf, tasks.data_compressed);
	write_u32(
		&mut buf,
		u32::try_from(tasks.entries.len()).expect("animTaskTypes entries exceed u32"),
	);
	for (idx, entry) in tasks.entries.iter().enumerate() {
		let data = BASE64
			.decode(&entry.data)
			.with_context(|| format!("decode {name}.json animTaskTypes.entries[{idx}].data"))?;
		write_str(&mut buf, &entry.key);
		write_bytes(&mut buf, &data);
	}

	let anim = &json.anim_asset_data;
	let skel_data = BASE64
		.decode(&anim.character_skeleton_data)
		.with_context(|| format!("decode {name}.json animAssetData.characterSkeletonData"))?;
	write_i32(&mut buf, anim.flags);
	write_bool(&mut buf, anim.fixed_size);
	write_i32(&mut buf, anim.size_bits);
	write_bool(&mut buf, anim.varint_bitcounts);
	write_bool(&mut buf, anim.data_compressed);
	write_str(&mut buf, &anim.worldmodel_graph_key);
	write_u32(&mut buf, anim.worldmodel_graph_version);
	write_u32(
		&mut buf,
		u32::try_from(anim.worldmodel_graph_resources.len()).expect("worldmodelGraphResources exceed u32"),
	);
	for res in &anim.worldmodel_graph_resources {
		write_str(&mut buf, res);
	}
	write_str(&mut buf, &anim.character_skeleton_key);
	write_bytes(&mut buf, &skel_data);

	write_field_defaults(&mut buf, &json.pawn_static_ag2, "pawnStaticAg2")?;

	write_u32(
		&mut buf,
		u32::try_from(json.baseline_defaults.len()).expect("baselineDefaults exceed u32"),
	);
	for cls in &json.baseline_defaults {
		write_str(&mut buf, &cls.class_name);
		write_field_defaults(&mut buf, &cls.fields, &format!("baselineDefaults[{}]", cls.class_name))?;
	}

	write_snappy(out_dir, name, &buf)?;
	Ok(json.anim_asset_data.worldmodel_graph_resources)
}

fn pack_14155_remap(data_dir: &Path, out_dir: &Path, name: &str) -> Result<()> {
	let json: Remap14155Json = read_json(data_dir, name)?;
	anyhow::ensure!(!json.dirs.is_empty(), "{name}.json dirs is empty");

	let mut buf = Vec::new();
	write_u32(
		&mut buf,
		u32::try_from(json.paths.len()).expect("remap paths exceed u32"),
	);
	for (idx, entry) in json.paths.iter().enumerate() {
		let old_id: u64 = entry
			.old_id
			.parse()
			.with_context(|| format!("parse {name}.json paths[{idx}].oldId"))?;
		let new_id: u64 = entry
			.new_id
			.parse()
			.with_context(|| format!("parse {name}.json paths[{idx}].newId"))?;
		write_u64(&mut buf, old_id);
		write_u64(&mut buf, new_id);
		write_str(&mut buf, &entry.new_path);
	}

	write_u32(
		&mut buf,
		u32::try_from(json.known_ids.len()).expect("knownIds exceed u32"),
	);
	for (idx, raw_id) in json.known_ids.iter().enumerate() {
		let id: u64 = raw_id
			.parse()
			.with_context(|| format!("parse {name}.json knownIds[{idx}]"))?;
		write_u64(&mut buf, id);
	}

	write_snappy(out_dir, name, &buf)
}

fn main() -> Result<()> {
	println!("cargo:rerun-if-changed=build.rs");
	println!("cargo:rerun-if-changed=build_ag2.rs");
	println!("cargo:rerun-if-changed=build_ag2_types.rs");
	let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").context("CARGO_MANIFEST_DIR")?);
	let data_dir = manifest_dir
		.parent()
		.and_then(Path::parent)
		.context("workspace root not found")?
		.join("data");
	let out_dir = PathBuf::from(env::var("OUT_DIR").context("OUT_DIR")?);
	if env::var_os("CARGO_FEATURE_PACK_ASSETS").is_none() {
		return Ok(());
	}

	pack_14089_reference(&data_dir, &out_dir, REFERENCE_14089)?;
	pack_string_list(&data_dir, &out_dir, MANIFEST_14089)?;
	pack_string_list(&data_dir, &out_dir, PHASE2_WEAPONS_14089)?;
	pack_string_list_map(&data_dir, &out_dir, MESH_GROUPS_14089)?;
	let worldmodel_resources = pack_14155_target(&data_dir, &out_dir, TARGET_14155)?;
	pack_14155_remap(&data_dir, &out_dir, REMAP_14155)?;
	pack_string_list_map(&data_dir, &out_dir, MESH_GROUPS_14155)?;
	pack_string_list_map(&data_dir, &out_dir, WEAPON_SKELETONS_14155)?;
	build_ag2::pack_14155_ag2(&data_dir, &out_dir, &worldmodel_resources)?;

	Ok(())
}
