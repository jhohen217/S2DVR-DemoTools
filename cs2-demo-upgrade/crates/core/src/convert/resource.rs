use crate::codec::{Bits, FieldValue, Path, Schema};
use crate::convert::field_ops::{self, FieldEditor};
use crate::convert::schema_map::{NamedSchema, PAWN_CLASS_NAME};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, HashMap};

const RESOURCE_ID_SEED: u64 = 0xEDAB_CDEF;
const MODEL_STATE_PREFIX: &str = "m_skeletonInstance.m_modelState";

// Source 2 resource IDs use MurmurHash64B over the lowercase path without the compiled `_c` suffix.
fn murmur64b(data: &[u8], seed: u64) -> u64 {
	const MULTIPLIER: u32 = 0x5BD1_E995;
	let mix = |hash: u32, word: u32| -> u32 {
		let mut k = word.wrapping_mul(MULTIPLIER);
		k ^= k >> 24;
		k = k.wrapping_mul(MULTIPLIER);
		hash.wrapping_mul(MULTIPLIER) ^ k
	};
	let read_word = |bytes: &[u8]| u32::from_le_bytes(bytes[..4].try_into().unwrap());

	let mut h1 = (seed as u32) ^ data.len() as u32;
	let mut h2 = (seed >> 32) as u32;
	let mut rest = data;

	while rest.len() >= 8 {
		h1 = mix(h1, read_word(rest));
		h2 = mix(h2, read_word(&rest[4..]));
		rest = &rest[8..];
	}
	if rest.len() >= 4 {
		h1 = mix(h1, read_word(rest));
		rest = &rest[4..];
	}
	if !rest.is_empty() {
		for (i, &byte) in rest.iter().enumerate().rev() {
			h2 ^= u32::from(byte) << (8 * i);
		}
		h2 = h2.wrapping_mul(MULTIPLIER);
	}

	h1 ^= h2 >> 18;
	h1 = h1.wrapping_mul(MULTIPLIER);
	h2 ^= h1 >> 22;
	h2 = h2.wrapping_mul(MULTIPLIER);
	h1 ^= h2 >> 17;
	h1 = h1.wrapping_mul(MULTIPLIER);
	h2 ^= h1 >> 19;
	h2 = h2.wrapping_mul(MULTIPLIER);

	(u64::from(h1) << 32) | u64::from(h2)
}

pub(crate) fn resource_id(path: &str) -> u64 {
	murmur64b(path.to_ascii_lowercase().as_bytes(), RESOURCE_ID_SEED)
}

// Compiled model mesh groups (`<group>_@<choice>_#&<mesh>`), indexed in order of first appearance.
pub(crate) struct BodyGroupLayout {
	group_names: Vec<String>,
	// Bit index `i` in `m_MeshGroupMask` corresponds to `mesh_entries[i] = (group_index, choice_value)`.
	mesh_entries: Vec<(usize, u32)>,
}

impl BodyGroupLayout {
	fn parse(model_path: &str, mesh_names: &[String]) -> Result<Self> {
		let mut layout = Self {
			group_names: Vec::new(),
			mesh_entries: Vec::with_capacity(mesh_names.len()),
		};
		for mesh in mesh_names {
			let (group_name, rest) = mesh
				.split_once("_@")
				.with_context(|| format!("{model_path}: invalid mesh group {mesh:?}"))?;
			let choice: u32 = rest
				.split('_')
				.next()
				.unwrap_or("")
				.parse()
				.with_context(|| format!("{model_path}: invalid choice in mesh group {mesh:?}"))?;
			let group_idx = layout.group_index(group_name).unwrap_or_else(|| {
				layout.group_names.push(group_name.to_string());
				layout.group_names.len() - 1
			});
			layout.mesh_entries.push((group_idx, choice));
		}
		Ok(layout)
	}

	fn group_count(&self) -> usize {
		self.group_names.len()
	}

	fn group_index(&self, name: &str) -> Option<usize> {
		self.group_names.iter().position(|g| g == name)
	}

	fn choice_count(&self, group_idx: usize) -> u32 {
		self.mesh_entries.iter().filter(|&&(g, _)| g == group_idx).count() as u32
	}

	fn mask_for_choices(&self, choices: &[u32]) -> u64 {
		self.mesh_entries
			.iter()
			.enumerate()
			.filter(|(_, (group_idx, choice))| choices.get(*group_idx) == Some(choice))
			.fold(0u64, |mask, (bit, _)| mask | (1u64 << bit))
	}
}

pub(crate) fn load_body_group_map(entries: &[(String, Vec<String>)]) -> Result<HashMap<u64, BodyGroupLayout>> {
	let mut map = HashMap::with_capacity(entries.len());
	for (path, mesh_names) in entries {
		map.insert(resource_id(path), BodyGroupLayout::parse(path, mesh_names)?);
	}
	Ok(map)
}

#[derive(Clone, Copy)]
struct AppearancePaths {
	pawn_class: u32,
	model: Path,
	mesh_mask: Path,
	body_group_choices: Path,
	has_defuser: Path,
	econ_gloves: Path,
}

#[derive(Clone, Copy, Default)]
struct PawnAppearance {
	model_id: u64,
	has_defuser: bool,
	has_custom_gloves: bool,
}

// Recomputes pawn `m_MeshGroupMask` and `m_nBodyGroupChoices` from model mesh-group layouts,
// defuser state, and custom gloves while keeping `DEM_FullPacket` checkpoints isolated.
pub(crate) struct PawnAppearanceTracker<'a> {
	target_schema: &'a Schema,
	layouts: HashMap<u64, BodyGroupLayout>,
	paths: Option<AppearancePaths>,
	baseline: PawnAppearance,
	live_pawns: BTreeMap<i32, PawnAppearance>,
	unknown_models: u64,
}

impl<'a> PawnAppearanceTracker<'a> {
	pub(crate) fn new(
		target_schema: &'a Schema,
		target_named: &NamedSchema,
		layouts: HashMap<u64, BodyGroupLayout>,
	) -> Self {
		let paths = target_named.class_id(PAWN_CLASS_NAME).and_then(|pawn_class| {
			let model_key = format!("{MODEL_STATE_PREFIX}/m_hModel");
			let mask_key = format!("{MODEL_STATE_PREFIX}/m_MeshGroupMask");
			let choices_key = format!("{MODEL_STATE_PREFIX}/m_nBodyGroupChoices");
			Some(AppearancePaths {
				pawn_class,
				model: target_named.find_path(pawn_class, &["CBodyComponent", &model_key])?,
				mesh_mask: target_named.find_path(pawn_class, &["CBodyComponent", &mask_key])?,
				body_group_choices: target_named.find_path(pawn_class, &["CBodyComponent", &choices_key])?,
				has_defuser: target_named.find_path(pawn_class, &["m_pItemServices", "m_bHasDefuser"])?,
				econ_gloves: target_named.find_path(pawn_class, &["m_EconGloves/m_iItemDefinitionIndex"])?,
			})
		});
		Self {
			target_schema,
			layouts,
			paths,
			baseline: PawnAppearance::default(),
			live_pawns: BTreeMap::new(),
			unknown_models: 0,
		}
	}

	pub(crate) fn is_pawn_class(&self, target_class: u32) -> bool {
		self.paths.is_some_and(|p| p.pawn_class == target_class)
	}

	pub(crate) fn record_baseline(&mut self, target_class: u32, fields: &[FieldValue]) -> Result<()> {
		let Some(paths) = self.paths.filter(|p| p.pawn_class == target_class) else {
			return Ok(());
		};
		let mut appearance = PawnAppearance::default();
		for field in fields {
			if field.path == paths.model {
				appearance.model_id =
					field_ops::decode_u64(self.target_schema, target_class, &paths.model, &field.value)?;
			} else if field.path == paths.has_defuser {
				appearance.has_defuser =
					field_ops::decode_u64(self.target_schema, target_class, &paths.has_defuser, &field.value)? != 0;
			} else if field.path == paths.econ_gloves {
				appearance.has_custom_gloves =
					field_ops::decode_u64(self.target_schema, target_class, &paths.econ_gloves, &field.value)? != 0;
			}
		}
		self.baseline = appearance;
		Ok(())
	}

	fn compute_mask_and_choices(&self, appearance: PawnAppearance) -> Option<(u64, Vec<u32>)> {
		let layout = self.layouts.get(&appearance.model_id)?;
		let mut choices = vec![0u32; layout.group_count()];
		if let Some(group) = layout.group_index("defusekit") {
			choices[group] = u32::from(appearance.has_defuser);
		}
		if let Some(group) = layout.group_index("default_gloves") {
			choices[group] = u32::from(appearance.has_custom_gloves);
		}
		if let Some(group) = layout.group_index("first_or_third_person") {
			// Layouts without a hide-gloves variant use choice 1 for `firstperson_default`.
			choices[group] = u32::from(appearance.has_custom_gloves && layout.choice_count(group) > 2);
		}
		Some((layout.mask_for_choices(&choices), choices))
	}

	pub(crate) fn apply_to_entity(
		&mut self,
		entity_index: i32,
		target_class: u32,
		fields: &mut Vec<FieldValue>,
		is_create: bool,
		is_full_packet: bool,
	) -> Result<()> {
		let Some(paths) = self.paths.filter(|p| p.pawn_class == target_class) else {
			return Ok(());
		};

		let mut appearance = if is_create {
			self.baseline
		} else {
			self.live_pawns.get(&entity_index).copied().unwrap_or(self.baseline)
		};
		let mut touched = is_create;

		for field in fields.iter() {
			if field.path == paths.model {
				appearance.model_id =
					field_ops::decode_u64(self.target_schema, target_class, &paths.model, &field.value)?;
			} else if field.path == paths.has_defuser {
				appearance.has_defuser =
					field_ops::decode_u64(self.target_schema, target_class, &paths.has_defuser, &field.value)? != 0;
			} else if field.path == paths.econ_gloves {
				appearance.has_custom_gloves =
					field_ops::decode_u64(self.target_schema, target_class, &paths.econ_gloves, &field.value)? != 0;
			} else if field.path != paths.mesh_mask
				&& !field.path.as_slice().starts_with(paths.body_group_choices.as_slice())
			{
				continue;
			}
			touched = true;
		}

		if !is_full_packet {
			self.live_pawns.insert(entity_index, appearance);
		}
		if !touched {
			return Ok(());
		}

		match self.compute_mask_and_choices(appearance) {
			Some((mask, choices)) => {
				let mut editor = FieldEditor::new(fields);
				editor.upsert(paths.mesh_mask, Bits::varint(mask));
				editor.set_body_group_choices(&paths.body_group_choices, &choices);
			}
			None if appearance.model_id != 0 => {
				self.unknown_models += 1;
			}
			None => {}
		}
		Ok(())
	}

	pub(crate) fn unknown_model_count(&self) -> u64 {
		self.unknown_models
	}
}
