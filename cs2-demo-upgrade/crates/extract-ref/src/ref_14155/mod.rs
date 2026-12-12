mod anim;
mod baseline;

use anyhow::{Context, Result, ensure};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use cs2_demo_upgrade_core::codec::{self, Bits, EntityClasses, Path as FieldPath, Schema};
use cs2_demo_upgrade_core::convert::field_ops;
use cs2_demo_upgrade_core::convert::port_14155;
use cs2_demo_upgrade_core::convert::schema_map::{NamedSchema, PAWN_CLASS_NAME};
use cs2_demo_upgrade_core::convert::string_tables::{
	self, ANIM_ASSET_DATA_TABLE, ANIM_TASK_TYPES_TABLE, INSTANCE_BASELINE_TABLE,
};
use cs2_demo_upgrade_core::demo::packet::{self, msg};
use cs2_demo_upgrade_core::demo::stringtable::{self, TableFormat};
use cs2_demo_upgrade_core::demo::{self, Demo, cmd};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::common::{
	ExtractedHeader, extract_header_and_schema, map_file, verify_header_invariance, write_pretty_json,
};
use anim::{
	CHARACTER_SKELETON_KEY, ExtractedAnimAssetData, ExtractedAnimTaskTypes, FoldedStringTable, WORLDMODEL_GRAPH_KEY,
	is_pawn_static_ag2_field, parse_worldmodel_graph,
};
use baseline::{
	ClassBaselineDefaultsJson, EncodedFieldJson, ExtractedField, apply_baseline_entries, derive_baseline_defaults,
	load_prev_schema,
};

const EXPECTED_ANIM_TASK_TYPES: usize = 16;
const MAX_SAMPLED_PAWNS: usize = 20;

pub(crate) struct Extracted14155 {
	header: ExtractedHeader,
	schema: Schema,
	named: NamedSchema,
	anim_task_types: ExtractedAnimTaskTypes,
	anim_asset_data: ExtractedAnimAssetData,
	pawn_static_ag2: Vec<ExtractedField>,
	baselines: BTreeMap<String, BTreeMap<FieldPath, Bits>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Target14155Json {
	patch_version: u32,
	build_num: u32,
	max_classes: u32,
	send_tables: String,
	class_info: String,
	anim_task_types: AnimTaskTypesJson,
	anim_asset_data: AnimAssetDataJson,
	pawn_static_ag2: Vec<EncodedFieldJson>,
	baseline_defaults: Vec<ClassBaselineDefaultsJson>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AnimTaskTypesJson {
	flags: i32,
	fixed_size: bool,
	size_bits: i32,
	varint_bitcounts: bool,
	data_compressed: bool,
	pub(crate) entries: Vec<StringTableEntryJson>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StringTableEntryJson {
	key: String,
	data: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AnimAssetDataJson {
	flags: i32,
	fixed_size: bool,
	size_bits: i32,
	varint_bitcounts: bool,
	data_compressed: bool,
	worldmodel_graph_key: String,
	worldmodel_graph_version: u32,
	pub(crate) worldmodel_graph_resources: Vec<String>,
	character_skeleton_key: String,
	character_skeleton_data: String,
}

fn extract_14155_one(path: &Path) -> Result<Extracted14155> {
	let map = map_file(path)?;
	let demo = Demo::parse(&map).with_context(|| format!("parse {}", path.display()))?;
	let (header, schema) = extract_header_and_schema(&demo, port_14155::TARGET_PATCH)?;
	let named = NamedSchema::from_schema(&schema)?;

	let pawn_class_id = named
		.class_id(PAWN_CLASS_NAME)
		.context("14155 schema has no CCSPlayerPawn class")?;
	let secondary_slots_path = named
		.find_path(
			pawn_class_id,
			&["CBodyComponent", "m_animationController/m_vecSecondarySkeletonSlotIDs"],
		)
		.context("CCSPlayerPawn missing CBodyComponent.m_animationController/m_vecSecondarySkeletonSlotIDs")?;

	let mut active_tables: Vec<TableFormat> = Vec::new();
	let mut anim_task_types_table = FoldedStringTable::default();
	let mut anim_asset_data_table = FoldedStringTable::default();
	let mut baseline_index_keys: BTreeMap<i32, Vec<u8>> = BTreeMap::new();
	let mut baselines_by_id: BTreeMap<u32, BTreeMap<FieldPath, Bits>> = BTreeMap::new();

	let mut entity_classes = EntityClasses::default();
	let mut sampled_pawns = 0usize;
	let mut pawn_static_ag2: Option<Vec<ExtractedField>> = None;

	for frame in demo
		.frames
		.iter()
		.filter(|f| matches!(f.cmd, cmd::SIGNON_PACKET | cmd::PACKET))
	{
		for message in packet::messages(frame)?.messages {
			match message.msg_type {
				msg::SVC_CLEAR_ALL_STRING_TABLES => {
					active_tables.clear();
					baseline_index_keys.clear();
				}
				msg::SVC_CREATE_STRING_TABLE => {
					let format = string_tables::parse_table_format(&message.payload)?;
					let (data, count, compressed) = string_tables::decode_create_data(&message.payload)?;
					let entries = stringtable::decode(&data, count, &format)?.entries;
					match format.name.as_str() {
						ANIM_TASK_TYPES_TABLE => {
							anim_task_types_table.record_create(format.clone(), compressed, entries);
						}
						ANIM_ASSET_DATA_TABLE => {
							anim_asset_data_table.record_create(format.clone(), compressed, entries);
						}
						INSTANCE_BASELINE_TABLE => {
							baseline_index_keys.clear();
							apply_baseline_entries(&schema, &mut baseline_index_keys, &mut baselines_by_id, entries)?;
						}
						_ => {}
					}
					active_tables.push(format);
				}
				msg::SVC_UPDATE_STRING_TABLE => {
					let (table_id, data, count) = string_tables::decode_update_data(&message.payload)?;
					let format = usize::try_from(table_id)
						.ok()
						.and_then(|id| active_tables.get(id))
						.context("update of unknown string table")?
						.clone();
					match format.name.as_str() {
						ANIM_TASK_TYPES_TABLE => {
							let entries = stringtable::decode(data, count, &format)?.entries;
							anim_task_types_table.fold_entries(entries);
						}
						ANIM_ASSET_DATA_TABLE => {
							let entries = stringtable::decode(data, count, &format)?.entries;
							anim_asset_data_table.fold_entries(entries);
						}
						INSTANCE_BASELINE_TABLE => {
							let entries = stringtable::decode(data, count, &format)?.entries;
							apply_baseline_entries(&schema, &mut baseline_index_keys, &mut baselines_by_id, entries)?;
						}
						_ => {}
					}
				}
				msg::SVC_PACKET_ENTITIES if sampled_pawns < MAX_SAMPLED_PAWNS => {
					let decoded = field_ops::decode_packet_entities(&schema, &mut entity_classes, &message.payload)?;
					for entry in &decoded.entries {
						let codec::Command::Create {
							class_id, ref fields, ..
						} = entry.command
						else {
							continue;
						};
						if class_id != pawn_class_id || sampled_pawns >= MAX_SAMPLED_PAWNS {
							continue;
						}
						let mut overlaid = baselines_by_id.get(&pawn_class_id).cloned().unwrap_or_default();
						for fv in fields {
							overlaid.insert(fv.path, fv.value.clone());
						}
						let slot_count = match overlaid.get(&secondary_slots_path) {
							Some(bits) => field_ops::decode_u32(&schema, pawn_class_id, &secondary_slots_path, bits)?,
							None => 0,
						};
						if slot_count < 1 {
							continue;
						}

						let candidate: Vec<ExtractedField> = overlaid
							.into_iter()
							.filter_map(|(field_path, bits)| {
								let desc = named.describe_path(pawn_class_id, &field_path);
								is_pawn_static_ag2_field(&desc).then_some(ExtractedField {
									path: field_path,
									name: desc,
									bits,
								})
							})
							.collect();
						ensure!(
							!candidate.is_empty(),
							"armed CCSPlayerPawn create at entity {} produced no static AG2 fields",
							entry.index
						);
						if let Some(ref expected) = pawn_static_ag2 {
							ensure!(
								&candidate == expected,
								"armed CCSPlayerPawn static AG2 mismatch at entity {} (sample {})",
								entry.index,
								sampled_pawns + 1
							);
						} else {
							pawn_static_ag2 = Some(candidate);
						}
						sampled_pawns += 1;
					}
				}
				_ => {}
			}
		}
	}

	let task_format = anim_task_types_table
		.format
		.clone()
		.context("demo has no AnimTaskTypes table")?;
	let task_entries = anim_task_types_table.decoded_items(ANIM_TASK_TYPES_TABLE)?;
	ensure!(
		task_entries.len() == EXPECTED_ANIM_TASK_TYPES,
		"expected {EXPECTED_ANIM_TASK_TYPES} {ANIM_TASK_TYPES_TABLE} entries, got {}",
		task_entries.len()
	);
	let anim_task_types = ExtractedAnimTaskTypes {
		flags: task_format.flags,
		fixed_size: task_format.fixed_size,
		size_bits: task_format.size_bits,
		varint_bitcounts: task_format.varint_bitcounts,
		data_compressed: anim_task_types_table.data_compressed,
		entries: task_entries,
	};

	let asset_format = anim_asset_data_table
		.format
		.clone()
		.context("demo has no AnimAssetData table")?;
	let asset_items = anim_asset_data_table.decoded_items(ANIM_ASSET_DATA_TABLE)?;
	// Look up strictly by exact key name; map entities can occupy earlier indices.
	let graph_bytes = asset_items
		.iter()
		.find(|(key, _)| key == WORLDMODEL_GRAPH_KEY)
		.map(|(_, data)| data)
		.with_context(|| format!("{ANIM_ASSET_DATA_TABLE} missing {WORLDMODEL_GRAPH_KEY}"))?;
	let (worldmodel_graph_version, worldmodel_graph_resources) = parse_worldmodel_graph(graph_bytes)?;
	ensure!(
		!worldmodel_graph_resources.is_empty(),
		"{WORLDMODEL_GRAPH_KEY} contains no resources"
	);
	let character_skeleton_data = asset_items
		.into_iter()
		.find(|(key, _)| key == CHARACTER_SKELETON_KEY)
		.map(|(_, data)| data)
		.with_context(|| format!("{ANIM_ASSET_DATA_TABLE} missing {CHARACTER_SKELETON_KEY}"))?;
	ensure!(
		!character_skeleton_data.is_empty(),
		"{CHARACTER_SKELETON_KEY} payload is empty"
	);
	let anim_asset_data = ExtractedAnimAssetData {
		flags: asset_format.flags,
		fixed_size: asset_format.fixed_size,
		size_bits: asset_format.size_bits,
		varint_bitcounts: asset_format.varint_bitcounts,
		data_compressed: anim_asset_data_table.data_compressed,
		worldmodel_graph_version,
		worldmodel_graph_resources,
		character_skeleton_data,
	};

	let pawn_static_ag2 = pawn_static_ag2.context("demo had no armed CCSPlayerPawn creates to sample")?;
	ensure!(sampled_pawns >= 1, "demo had no sampled armed CCSPlayerPawn creates");

	let baselines = baselines_by_id
		.into_iter()
		.map(|(class_id, fields)| (schema.class_name(class_id).to_string(), fields))
		.collect();

	Ok(Extracted14155 {
		header,
		schema,
		named,
		anim_task_types,
		anim_asset_data,
		pawn_static_ag2,
		baselines,
	})
}

pub(crate) fn run_14155(demos: &[PathBuf], prev_demo: &Path, output: &Path) -> Result<()> {
	ensure!(
		demos.len() >= 2,
		"14155 reference extraction requires at least 2 demos, got {}",
		demos.len()
	);
	let (prev_schema, prev_named) = load_prev_schema(prev_demo)?;

	let mut extracted = Vec::with_capacity(demos.len());
	for path in demos {
		extracted
			.push(extract_14155_one(path).with_context(|| format!("extract 14155 reference from {}", path.display()))?);
	}

	let first_path = &demos[0];
	let reference = &extracted[0];
	for (other_path, candidate) in demos[1..].iter().zip(&extracted[1..]) {
		verify_header_invariance(first_path, &reference.header, other_path, &candidate.header)?;
		ensure!(
			candidate.anim_task_types == reference.anim_task_types,
			"AnimTaskTypes mismatch between {} and {}",
			first_path.display(),
			other_path.display()
		);
		ensure!(
			candidate.anim_asset_data == reference.anim_asset_data,
			"AnimAssetData mismatch between {} and {}",
			first_path.display(),
			other_path.display()
		);
		ensure!(
			candidate.pawn_static_ag2 == reference.pawn_static_ag2,
			"pawnStaticAg2 mismatch between {} and {}",
			first_path.display(),
			other_path.display()
		);
	}

	let pawn_class_id = reference
		.named
		.class_id(PAWN_CLASS_NAME)
		.context("14155 schema missing CCSPlayerPawn")?;
	for field in &reference.pawn_static_ag2 {
		let decoded = field_ops::decode_value(&reference.schema, pawn_class_id, &field.path, &field.bits)?;
		println!(
			"pawnStaticAg2: {} ({:?}, {} bits) = {decoded:?}",
			field.name,
			field.path.as_slice(),
			field.bits.len()
		);
	}

	let baseline_defaults = derive_baseline_defaults(&extracted, &prev_schema, &prev_named)?;

	let json = Target14155Json {
		patch_version: reference.header.patch_version,
		build_num: reference.header.build_num,
		max_classes: reference.header.max_classes,
		send_tables: BASE64.encode(&reference.header.send_tables),
		class_info: BASE64.encode(&reference.header.class_info),
		anim_task_types: AnimTaskTypesJson {
			flags: reference.anim_task_types.flags,
			fixed_size: reference.anim_task_types.fixed_size,
			size_bits: reference.anim_task_types.size_bits,
			varint_bitcounts: reference.anim_task_types.varint_bitcounts,
			data_compressed: reference.anim_task_types.data_compressed,
			entries: reference
				.anim_task_types
				.entries
				.iter()
				.map(|(key, data)| StringTableEntryJson {
					key: key.clone(),
					data: BASE64.encode(data),
				})
				.collect(),
		},
		anim_asset_data: AnimAssetDataJson {
			flags: reference.anim_asset_data.flags,
			fixed_size: reference.anim_asset_data.fixed_size,
			size_bits: reference.anim_asset_data.size_bits,
			varint_bitcounts: reference.anim_asset_data.varint_bitcounts,
			data_compressed: reference.anim_asset_data.data_compressed,
			worldmodel_graph_key: WORLDMODEL_GRAPH_KEY.to_string(),
			worldmodel_graph_version: reference.anim_asset_data.worldmodel_graph_version,
			worldmodel_graph_resources: reference.anim_asset_data.worldmodel_graph_resources.clone(),
			character_skeleton_key: CHARACTER_SKELETON_KEY.to_string(),
			character_skeleton_data: BASE64.encode(&reference.anim_asset_data.character_skeleton_data),
		},
		pawn_static_ag2: reference
			.pawn_static_ag2
			.iter()
			.map(EncodedFieldJson::from_extracted)
			.collect(),
		baseline_defaults,
	};
	write_pretty_json(output, &json)?;

	let total_baseline_fields: usize = json.baseline_defaults.iter().map(|c| c.fields.len()).sum();
	println!(
		"wrote {} ({} demos verified invariant: patch {}, build {}, max_classes {}, animTaskTypes {}, worldmodelGraphResources {}, pawnStaticAg2 {}, baselineDefaults {} fields across {} classes)",
		output.display(),
		demos.len(),
		demo::format_patch(reference.header.patch_version as i32),
		reference.header.build_num,
		reference.header.max_classes,
		json.anim_task_types.entries.len(),
		json.anim_asset_data.worldmodel_graph_resources.len(),
		json.pawn_static_ag2.len(),
		total_baseline_fields,
		json.baseline_defaults.len(),
	);
	Ok(())
}
