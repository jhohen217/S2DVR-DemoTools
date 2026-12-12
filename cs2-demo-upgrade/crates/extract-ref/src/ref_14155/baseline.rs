use anyhow::{Context, Result, ensure};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use cs2_demo_upgrade_core::codec::{self, Bits, Path as FieldPath, Schema, Value};
use cs2_demo_upgrade_core::convert::field_ops;
use cs2_demo_upgrade_core::convert::port_14155;
use cs2_demo_upgrade_core::convert::schema_map::{NamedSchema, SchemaMapper};
use cs2_demo_upgrade_core::convert::string_tables;
use cs2_demo_upgrade_core::demo::stringtable;
use cs2_demo_upgrade_core::demo::{self, Demo};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

use crate::common::map_file;
use crate::ref_14155::Extracted14155;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExtractedField {
	pub(crate) path: FieldPath,
	pub(crate) name: String,
	pub(crate) bits: Bits,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EncodedFieldJson {
	path: Vec<i32>,
	name: String,
	bit_len: usize,
	bits: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClassBaselineDefaultsJson {
	class_name: String,
	pub(crate) fields: Vec<EncodedFieldJson>,
}

impl EncodedFieldJson {
	pub(crate) fn from_extracted(field: &ExtractedField) -> Self {
		Self {
			path: field.path.as_slice().to_vec(),
			name: field.name.clone(),
			bit_len: field.bits.len(),
			bits: BASE64.encode(field.bits.bytes()),
		}
	}
}

pub(crate) fn apply_baseline_entries(
	schema: &Schema,
	index_keys: &mut BTreeMap<i32, Vec<u8>>,
	baselines_by_id: &mut BTreeMap<u32, BTreeMap<FieldPath, Bits>>,
	entries: Vec<stringtable::Entry>,
) -> Result<()> {
	for entry in entries {
		if let Some(key) = entry.key {
			index_keys.insert(entry.index, key.full);
		}
		let (Some(key_bytes), Some(value)) = (index_keys.get(&entry.index), entry.value) else {
			continue;
		};
		let (class_id, suffix) = string_tables::parse_baseline_key(key_bytes)?;
		if suffix.is_some() {
			continue;
		}
		let data = value.data()?;
		let (fields, _) = codec::decode_fields(schema, class_id, &data)
			.with_context(|| format!("decode baseline of {}", schema.class_name(class_id)))?;
		baselines_by_id.insert(class_id, fields.into_iter().map(|f| (f.path, f.value)).collect());
	}
	Ok(())
}

pub(crate) fn load_prev_schema(path: &Path) -> Result<(Schema, NamedSchema)> {
	let map = map_file(path)?;
	let demo = Demo::parse(&map).with_context(|| format!("parse {}", path.display()))?;
	let patch = demo::patch_version(&demo)?;
	ensure!(
		(port_14155::SOURCE_FIRST..=port_14155::SOURCE_LAST).contains(&patch),
		"{} has patch {}, expected {}..={}",
		path.display(),
		demo::format_patch(patch),
		demo::format_patch(port_14155::SOURCE_FIRST),
		demo::format_patch(port_14155::SOURCE_LAST)
	);
	let schema = Schema::from_demo(&demo).with_context(|| format!("read schema from {}", path.display()))?;
	let named = NamedSchema::from_schema(&schema).with_context(|| format!("index schema from {}", path.display()))?;
	Ok((schema, named))
}

fn should_skip_baseline_leaf(leaf_var_name: &str) -> bool {
	leaf_var_name == "m_nDeployTick"
		|| leaf_var_name == "m_nSerializePoseRecipeAG2ActiveSlot"
		|| leaf_var_name.starts_with("m_SerializePoseRecipeAG2")
}

fn is_zero_or_rejected_baseline_value(value: &Value) -> bool {
	match value {
		Value::Bool(false) | Value::U32(0) | Value::I32(0) | Value::U64(0) => true,
		Value::F32(v) if *v == 0.0 => true,
		Value::Vec3(v) if *v == [0.0; 3] => true,
		// Reject all strings: empty strings are default, non-empty strings carry match-specific state.
		Value::String(_) => true,
		_ => false,
	}
}

pub(crate) fn derive_baseline_defaults(
	demos: &[Extracted14155],
	prev_schema: &Schema,
	prev_named: &NamedSchema,
) -> Result<Vec<ClassBaselineDefaultsJson>> {
	let target_schema = &demos[0].schema;
	let target_named = &demos[0].named;
	let mapper = SchemaMapper::new(
		prev_schema,
		target_schema,
		prev_named,
		target_named,
		BTreeMap::new(),
		port_14155::SCHEMA_RULES,
	);

	let mut class_counts: BTreeMap<&str, usize> = BTreeMap::new();
	for demo in demos {
		for class_name in demo.baselines.keys() {
			*class_counts.entry(class_name.as_str()).or_default() += 1;
		}
	}

	let mut out = Vec::new();
	for (class_name, count) in class_counts {
		if count < 2 || prev_named.class_id(class_name).is_none() {
			continue;
		}
		let target_class = target_named
			.class_id(class_name)
			.with_context(|| format!("baseline class {class_name} missing from 14155 schema"))?;
		let class_maps: Vec<&BTreeMap<FieldPath, Bits>> =
			demos.iter().filter_map(|d| d.baselines.get(class_name)).collect();
		let first_map = class_maps[0];

		let mut kept_fields = Vec::new();
		for (path, bits) in first_map {
			if !class_maps[1..].iter().all(|other| other.get(path) == Some(bits)) {
				continue;
			}
			if !mapper.is_new(target_class, path) {
				continue;
			}
			if let Some(leaf) = target_named.leaf_var_name(target_class, path)
				&& should_skip_baseline_leaf(leaf)
			{
				continue;
			}
			let value = field_ops::decode_value(target_schema, target_class, path, bits)?;
			if is_zero_or_rejected_baseline_value(&value) {
				continue;
			}
			let name = target_named.describe_path(target_class, path);
			println!("baselineDefaults: {name} = {value:?}");
			kept_fields.push(EncodedFieldJson {
				path: path.as_slice().to_vec(),
				name,
				bit_len: bits.len(),
				bits: BASE64.encode(bits.bytes()),
			});
		}

		if !kept_fields.is_empty() {
			out.push(ClassBaselineDefaultsJson {
				class_name: class_name.to_string(),
				fields: kept_fields,
			});
		}
	}

	Ok(out)
}
