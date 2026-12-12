pub(crate) mod ag2;

use crate::codec::{Bits, FieldValue, Path};
use crate::demo::stringtable::TableFormat;
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, HashSet};

const REF_14089_BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/14089_reference.bin"));
const MANIFEST_14089_BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/14089_manifest.bin"));
const PHASE2_WEAPONS_14089_BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/14089_phase2_weapons.bin"));
const MESH_GROUPS_14089_BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/14089_mesh_groups.bin"));
const TARGET_14155_BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/14155_target.bin"));
const REMAP_14155_BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/14155_remap.bin"));
const MESH_GROUPS_14155_BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/14155_mesh_groups.bin"));
const WEAPON_SKELETONS_14155_BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/14155_weapon_skeletons.bin"));
const AG2_14155_BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/14155_ag2.bin"));

pub(crate) struct Reference14089 {
	pub(crate) patch_version: u32,
	pub(crate) build_num: u32,
	pub(crate) max_classes: u32,
	pub(crate) send_tables: Vec<u8>,
	pub(crate) class_info: Vec<u8>,
}

pub(crate) struct PackedTable {
	pub(crate) format: TableFormat,
	pub(crate) data_compressed: bool,
	pub(crate) entries: Vec<(String, Vec<u8>)>,
}

pub(crate) struct AnimAssetDataDef {
	pub(crate) format: TableFormat,
	pub(crate) data_compressed: bool,
	pub(crate) worldmodel_graph_key: String,
	pub(crate) worldmodel_graph_version: u32,
	pub(crate) worldmodel_graph_resources: Vec<String>,
	pub(crate) character_skeleton_key: String,
	pub(crate) character_skeleton_data: Vec<u8>,
}

pub(crate) struct Target14155 {
	pub(crate) patch_version: u32,
	pub(crate) build_num: u32,
	pub(crate) max_classes: u32,
	pub(crate) send_tables: Vec<u8>,
	pub(crate) class_info: Vec<u8>,
	pub(crate) anim_task_types: PackedTable,
	pub(crate) anim_asset_data: AnimAssetDataDef,
	pub(crate) pawn_static_ag2: Vec<FieldValue>,
	pub(crate) baseline_defaults: Vec<(String, Vec<FieldValue>)>,
}

pub(crate) struct Remap14155 {
	pub(crate) id_map: BTreeMap<u64, u64>,
	pub(crate) path_map: BTreeMap<u64, String>,
	pub(crate) known_ids: HashSet<u64>,
}

struct Cursor<'a> {
	data: &'a [u8],
	pos: usize,
}

impl<'a> Cursor<'a> {
	fn new(data: &'a [u8]) -> Self {
		Self { data, pos: 0 }
	}

	fn read_u8(&mut self) -> Result<u8> {
		let &byte = self.data.get(self.pos).context("packed asset truncated")?;
		self.pos += 1;
		Ok(byte)
	}

	fn read_bool(&mut self) -> Result<bool> {
		match self.read_u8()? {
			0 => Ok(false),
			1 => Ok(true),
			other => anyhow::bail!("invalid packed bool {other}"),
		}
	}

	fn read_u16(&mut self) -> Result<u16> {
		let bytes = self
			.data
			.get(self.pos..self.pos + 2)
			.context("packed asset truncated")?;
		self.pos += 2;
		Ok(u16::from_le_bytes(bytes.try_into().unwrap()))
	}

	fn read_opt_u16(&mut self) -> Result<Option<u16>> {
		let raw = self.read_u16()?;
		Ok((raw != u16::MAX).then_some(raw))
	}

	fn read_u32(&mut self) -> Result<u32> {
		let bytes = self
			.data
			.get(self.pos..self.pos + 4)
			.context("packed asset truncated")?;
		self.pos += 4;
		Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
	}

	fn read_i32(&mut self) -> Result<i32> {
		let bytes = self
			.data
			.get(self.pos..self.pos + 4)
			.context("packed asset truncated")?;
		self.pos += 4;
		Ok(i32::from_le_bytes(bytes.try_into().unwrap()))
	}

	fn read_f32(&mut self) -> Result<f32> {
		Ok(f32::from_bits(self.read_u32()?))
	}

	fn read_u64(&mut self) -> Result<u64> {
		let bytes = self
			.data
			.get(self.pos..self.pos + 8)
			.context("packed asset truncated")?;
		self.pos += 8;
		Ok(u64::from_le_bytes(bytes.try_into().unwrap()))
	}

	fn read_bytes(&mut self) -> Result<&'a [u8]> {
		let len = self.read_u32()? as usize;
		let bytes = self
			.data
			.get(self.pos..self.pos + len)
			.context("packed asset truncated")?;
		self.pos += len;
		Ok(bytes)
	}

	fn read_str(&mut self) -> Result<String> {
		let bytes = self.read_bytes()?;
		String::from_utf8(bytes.to_vec()).context("packed asset contains invalid UTF-8")
	}

	fn read_table_header(&mut self, name: &str) -> Result<(TableFormat, bool)> {
		let flags = self.read_i32()?;
		let fixed_size = self.read_bool()?;
		let size_bits = self.read_i32()?;
		let varint_bitcounts = self.read_bool()?;
		let data_compressed = self.read_bool()?;
		Ok((
			TableFormat {
				name: name.to_owned(),
				flags,
				fixed_size,
				size_bits,
				varint_bitcounts,
			},
			data_compressed,
		))
	}

	fn read_field_values(&mut self) -> Result<Vec<FieldValue>> {
		let count = self.read_u32()? as usize;
		let mut out = Vec::with_capacity(count);
		for _ in 0..count {
			let depth = usize::from(self.read_u8()?);
			ensure!((1..=6).contains(&depth), "invalid packed field path depth {depth}");
			let mut indices = [0i32; 6];
			for slot in &mut indices[..depth] {
				*slot = self.read_i32()?;
			}
			let bit_len = self.read_u32()? as usize;
			let bytes = self.read_bytes()?;
			ensure!(
				bit_len.div_ceil(8) == bytes.len(),
				"packed field bit_len {bit_len} does not match byte length {}",
				bytes.len()
			);
			out.push(FieldValue {
				path: Path::from_slice(&indices[..depth]),
				value: Bits::from_bytes(bytes, bit_len),
			});
		}
		Ok(out)
	}

	fn finish(&self) -> Result<()> {
		ensure!(
			self.pos == self.data.len(),
			"packed asset has {} trailing bytes",
			self.data.len() - self.pos
		);
		Ok(())
	}
}

fn decompress(blob: &[u8], label: &str) -> Result<Vec<u8>> {
	snap::raw::Decoder::new()
		.decompress_vec(blob)
		.with_context(|| format!("decompress embedded asset {label}"))
}

pub(crate) fn reference_14089() -> Result<Reference14089> {
	let raw = decompress(REF_14089_BLOB, "14089_reference")?;
	let mut cur = Cursor::new(&raw);
	let patch_version = cur.read_u32()?;
	let build_num = cur.read_u32()?;
	let max_classes = cur.read_u32()?;
	let send_tables = cur.read_bytes()?.to_vec();
	let class_info = cur.read_bytes()?.to_vec();
	cur.finish()?;
	Ok(Reference14089 {
		patch_version,
		build_num,
		max_classes,
		send_tables,
		class_info,
	})
}

fn load_string_list(blob: &[u8], label: &str) -> Result<Vec<String>> {
	let raw = decompress(blob, label)?;
	let mut cur = Cursor::new(&raw);
	let count = cur.read_u32()? as usize;
	let mut out = Vec::with_capacity(count);
	for _ in 0..count {
		out.push(cur.read_str()?);
	}
	cur.finish()?;
	Ok(out)
}

pub(crate) fn manifest_14089() -> Result<Vec<String>> {
	load_string_list(MANIFEST_14089_BLOB, "14089_manifest")
}

pub(crate) fn phase2_weapons_14089() -> Result<Vec<String>> {
	load_string_list(PHASE2_WEAPONS_14089_BLOB, "14089_phase2_weapons")
}

fn load_string_list_map(blob: &[u8], label: &str) -> Result<Vec<(String, Vec<String>)>> {
	let raw = decompress(blob, label)?;
	let mut cur = Cursor::new(&raw);
	let count = cur.read_u32()? as usize;
	let mut out = Vec::with_capacity(count);
	for _ in 0..count {
		let path = cur.read_str()?;
		let item_count = cur.read_u32()? as usize;
		let mut items = Vec::with_capacity(item_count);
		for _ in 0..item_count {
			items.push(cur.read_str()?);
		}
		out.push((path, items));
	}
	cur.finish()?;
	Ok(out)
}

pub(crate) fn mesh_groups_14089() -> Result<Vec<(String, Vec<String>)>> {
	load_string_list_map(MESH_GROUPS_14089_BLOB, "14089_mesh_groups")
}

pub(crate) fn mesh_groups_14155() -> Result<Vec<(String, Vec<String>)>> {
	load_string_list_map(MESH_GROUPS_14155_BLOB, "14155_mesh_groups")
}

pub(crate) fn weapon_skeletons_14155() -> Result<Vec<(String, Vec<String>)>> {
	load_string_list_map(WEAPON_SKELETONS_14155_BLOB, "14155_weapon_skeletons")
}

pub(crate) fn ag2_bundle_14155() -> Result<ag2::Ag2Bundle> {
	let raw = decompress(AG2_14155_BLOB, "14155_ag2")?;
	ag2::Ag2Bundle::decode(&raw)
}

pub(crate) fn target_14155() -> Result<Target14155> {
	let raw = decompress(TARGET_14155_BLOB, "14155_target")?;
	let mut cur = Cursor::new(&raw);
	let patch_version = cur.read_u32()?;
	let build_num = cur.read_u32()?;
	let max_classes = cur.read_u32()?;
	let send_tables = cur.read_bytes()?.to_vec();
	let class_info = cur.read_bytes()?.to_vec();

	let (task_fmt, task_compressed) = cur.read_table_header("AnimTaskTypes")?;
	let task_count = cur.read_u32()? as usize;
	let mut task_entries = Vec::with_capacity(task_count);
	for _ in 0..task_count {
		let key = cur.read_str()?;
		let data = cur.read_bytes()?.to_vec();
		task_entries.push((key, data));
	}
	let anim_task_types = PackedTable {
		format: task_fmt,
		data_compressed: task_compressed,
		entries: task_entries,
	};

	let (anim_fmt, anim_compressed) = cur.read_table_header("AnimAssetData")?;
	let worldmodel_graph_key = cur.read_str()?;
	let worldmodel_graph_version = cur.read_u32()?;
	let resource_count = cur.read_u32()? as usize;
	let mut worldmodel_graph_resources = Vec::with_capacity(resource_count);
	for _ in 0..resource_count {
		worldmodel_graph_resources.push(cur.read_str()?);
	}
	let character_skeleton_key = cur.read_str()?;
	let character_skeleton_data = cur.read_bytes()?.to_vec();
	ensure!(
		!worldmodel_graph_key.is_empty()
			&& !worldmodel_graph_resources.is_empty()
			&& !character_skeleton_key.is_empty()
			&& !character_skeleton_data.is_empty(),
		"14155_target AnimAssetData section is incomplete"
	);
	let anim_asset_data = AnimAssetDataDef {
		format: anim_fmt,
		data_compressed: anim_compressed,
		worldmodel_graph_key,
		worldmodel_graph_version,
		worldmodel_graph_resources,
		character_skeleton_key,
		character_skeleton_data,
	};

	let pawn_static_ag2 = cur.read_field_values()?;
	ensure!(!pawn_static_ag2.is_empty(), "14155_target pawnStaticAg2 is empty");

	let baseline_count = cur.read_u32()? as usize;
	let mut baseline_defaults = Vec::with_capacity(baseline_count);
	for _ in 0..baseline_count {
		let class_name = cur.read_str()?;
		let fields = cur.read_field_values()?;
		baseline_defaults.push((class_name, fields));
	}

	cur.finish()?;
	Ok(Target14155 {
		patch_version,
		build_num,
		max_classes,
		send_tables,
		class_info,
		anim_task_types,
		anim_asset_data,
		pawn_static_ag2,
		baseline_defaults,
	})
}

pub(crate) fn remap_14155() -> Result<Remap14155> {
	let raw = decompress(REMAP_14155_BLOB, "14155_remap")?;
	let mut cur = Cursor::new(&raw);
	let path_count = cur.read_u32()? as usize;
	let mut id_map = BTreeMap::new();
	let mut path_map = BTreeMap::new();
	for _ in 0..path_count {
		let old_id = cur.read_u64()?;
		let new_id = cur.read_u64()?;
		let new_path = cur.read_str()?;
		id_map.insert(old_id, new_id);
		path_map.insert(old_id, new_path);
	}

	let known_count = cur.read_u32()? as usize;
	let mut known_ids = HashSet::with_capacity(known_count);
	for _ in 0..known_count {
		known_ids.insert(cur.read_u64()?);
	}

	cur.finish()?;
	Ok(Remap14155 {
		id_map,
		path_map,
		known_ids,
	})
}
