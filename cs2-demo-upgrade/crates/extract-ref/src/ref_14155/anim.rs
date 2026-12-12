use anyhow::{Context, Result, ensure};
use cs2_demo_upgrade_core::demo::stringtable::{self, TableFormat};
use std::collections::BTreeMap;

pub(crate) const WORLDMODEL_GRAPH_KEY: &str = "animation/graphs/worldmodel/worldmodel.vnmgraph";
pub(crate) const CHARACTER_SKELETON_KEY: &str = "animation/skeletons/characters/worldmodel.vnmskel";
const PAWN_STATIC_AG2_SUFFIXES: &[&str] = &[
	"m_animationController/m_nAnimationAlgorithm",
	"m_animationController/m_hGraphDefinitionAG2",
	"m_animationController/m_nSerializePoseRecipeVersionAG2",
	"m_animationController/m_nServerGraphInstanceIteration",
	"m_animationController/m_primaryGraphId",
	"m_animationController/m_vecExternalGraphIds",
	"m_animationController/m_vecExternalGraphIds[]",
	"m_animationController/m_vecExternalClipIds",
	"m_animationController/m_vecExternalClipIds[]",
	"m_animationController/m_vecSecondarySkeletonSlotIDs",
	"m_animationController/m_vecSecondarySkeletonSlotIDs[]",
];

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ExtractedAnimTaskTypes {
	pub(crate) flags: i32,
	pub(crate) fixed_size: bool,
	pub(crate) size_bits: i32,
	pub(crate) varint_bitcounts: bool,
	pub(crate) data_compressed: bool,
	pub(crate) entries: Vec<(String, Vec<u8>)>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ExtractedAnimAssetData {
	pub(crate) flags: i32,
	pub(crate) fixed_size: bool,
	pub(crate) size_bits: i32,
	pub(crate) varint_bitcounts: bool,
	pub(crate) data_compressed: bool,
	pub(crate) worldmodel_graph_version: u32,
	pub(crate) worldmodel_graph_resources: Vec<String>,
	pub(crate) character_skeleton_data: Vec<u8>,
}

#[derive(Default)]
pub(crate) struct FoldedStringTable {
	pub(crate) format: Option<TableFormat>,
	pub(crate) data_compressed: bool,
	entries: BTreeMap<i32, stringtable::Entry>,
}

impl FoldedStringTable {
	pub(crate) fn record_create(
		&mut self,
		format: TableFormat,
		data_compressed: bool,
		entries: Vec<stringtable::Entry>,
	) {
		self.format = Some(format);
		self.data_compressed = data_compressed;
		self.fold_entries(entries);
	}

	pub(crate) fn fold_entries(&mut self, incoming: Vec<stringtable::Entry>) {
		for entry in incoming {
			let old = self.entries.remove(&entry.index);
			let key = entry.key.or_else(|| old.as_ref().and_then(|o| o.key.clone()));
			let value = entry.value.or_else(|| old.and_then(|o| o.value));
			self.entries
				.insert(entry.index, stringtable::Entry { key, value, ..entry });
		}
	}

	pub(crate) fn decoded_items(&self, table_name: &str) -> Result<Vec<(String, Vec<u8>)>> {
		let mut items = Vec::with_capacity(self.entries.len());
		for (&index, entry) in &self.entries {
			let key_bytes = &entry
				.key
				.as_ref()
				.with_context(|| format!("{table_name} entry {index} has no key"))?
				.full;
			let key = String::from_utf8(key_bytes.clone())
				.with_context(|| format!("{table_name} entry {index} key is not valid UTF-8"))?;
			let value = entry
				.value
				.as_ref()
				.map(|v| v.data().map(|d| d.into_owned()))
				.transpose()?
				.unwrap_or_default();
			items.push((key, value));
		}
		Ok(items)
	}
}

pub(crate) fn parse_worldmodel_graph(raw: &[u8]) -> Result<(u32, Vec<String>)> {
	ensure!(
		raw.len() >= 8,
		"{WORLDMODEL_GRAPH_KEY} payload too short ({} bytes)",
		raw.len()
	);
	let version = u32::from_le_bytes(raw[0..4].try_into().unwrap());
	let count = u32::from_le_bytes(raw[4..8].try_into().unwrap()) as usize;
	// Bound pre-allocation by remaining byte length so corrupt counts cannot over-allocate.
	let mut resources = Vec::with_capacity(count.min(raw.len() - 8));
	let mut cursor = 8;
	for idx in 0..count {
		let nul_offset = raw[cursor..]
			.iter()
			.position(|&b| b == 0)
			.with_context(|| format!("{WORLDMODEL_GRAPH_KEY}: unterminated string {idx}"))?;
		let text = std::str::from_utf8(&raw[cursor..cursor + nul_offset])
			.with_context(|| format!("{WORLDMODEL_GRAPH_KEY}: string {idx} is not valid UTF-8"))?;
		resources.push(text.to_string());
		cursor += nul_offset + 1;
	}
	ensure!(
		cursor == raw.len(),
		"{WORLDMODEL_GRAPH_KEY}: consumed {cursor} of {} bytes",
		raw.len()
	);

	let mut reencoded = Vec::with_capacity(raw.len());
	reencoded.extend_from_slice(&version.to_le_bytes());
	reencoded.extend_from_slice(&(resources.len() as u32).to_le_bytes());
	for resource in &resources {
		reencoded.extend_from_slice(resource.as_bytes());
		reencoded.push(0);
	}
	ensure!(
		reencoded == raw,
		"{WORLDMODEL_GRAPH_KEY}: re-encoded bytes do not match original payload"
	);
	Ok((version, resources))
}

pub(crate) fn is_pawn_static_ag2_field(described_path: &str) -> bool {
	PAWN_STATIC_AG2_SUFFIXES
		.iter()
		.any(|suffix| described_path.ends_with(suffix))
}
