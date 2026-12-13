//! Update retired assets in an already converted recording without re-porting its schema.
use super::port::{current_model_paths, manifest_field_for, rewrite_spawn_groups};
use crate::codec::{self, Bits, EntityClasses, FieldValue, Schema, entity};
use crate::convert::schema_map::NamedSchema;
use crate::convert::string_tables::{BaselineDecision, BaselineRewriter, parse_baseline_key};
use crate::convert::{field_ops, manifest, resource};
use crate::demo::bits::{BitReader, BitWriter};
use crate::demo::packet::{self, field, msg};
use crate::demo::{Demo, DemoWriter, cmd, netmsg, pb, provenance};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;
use std::io::{Seek, Write};

#[derive(Debug, Default)]
pub struct ModelRepair {
	pub registrations: usize,
	pub baseline_handles: usize,
	pub entity_handles: usize,
}

struct Models {
	patterns: aho_corasick::AhoCorasick,
	schema: Schema,
	named: NamedSchema,
	paths: BTreeMap<String, String>,
	ids: BTreeMap<u64, u64>,
	stats: ModelRepair,
}

impl Models {
	fn manifest(&mut self, payload: &[u8], tag: u32) -> Result<Option<Vec<u8>>> {
		let Some(stored) = pb::get_bytes(payload, tag)? else {
			return Ok(None);
		};
		if stored.is_empty() {
			return Ok(None);
		}
		let edited = manifest::repair_paths(stored, &self.paths)?;
		let Some((bytes, count)) = edited else { return Ok(None) };
		self.stats.registrations += count;
		Ok(Some(pb::set_bytes(payload, tag, &bytes)?.0))
	}

	fn handles(&self, class: u32, fields: &mut [FieldValue]) -> usize {
		let mut count = 0;
		for f in fields {
			if f.value.len() == 64 && matches!(self.schema.decoder(class, &f.path), Ok(codec::Decoder::Fixed64)) {
				let raw = u64::from_le_bytes(f.value.bytes().try_into().unwrap());
				if let Some(&id) = self.ids.get(&raw)
					&& self.named.is_resource(class, &f.path)
				{
					f.value = Bits::from_bytes(&id.to_le_bytes(), 64);
					count += 1;
				}
			} else if let Some(&id) = self.ids.get(&field_ops::read_resource_id(&f.value))
				&& self.named.is_resource(class, &f.path)
			{
				f.value = Bits::varint(id);
				count += 1;
			}
		}
		count
	}

	fn baseline(&mut self, key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
		if !self.patterns.is_match(data) {
			return Ok(data.to_vec());
		}
		let (class, _) = parse_baseline_key(key)?;
		let (mut fields, _) =
			codec::decode_fields(&self.schema, class, data).with_context(|| format!("model baseline {class}"))?;
		let count = self.handles(class, &mut fields);
		let data = if count == 0 {
			data.to_vec()
		} else {
			self.stats.baseline_handles += count;
			let encoded = codec::encode_fields(&fields, None)?;
			ensure!(
				codec::decode_fields(&self.schema, class, &encoded)?.0 == fields,
				"baseline readback mismatch"
			);
			encoded
		};
		ensure!(
			!self.patterns.is_match(&data),
			"unresolved baseline model in class {class}"
		);
		Ok(data)
	}

	// Some older conversions have unrelated, undecodable updates. Use the
	// recorded per-entry lengths to copy those fields without interpreting them.
	fn entities(&mut self, payload: &[u8], state: &mut EntityClasses) -> Result<Option<Vec<u8>>> {
		let count = pb::get_varint(payload, field::PACKET_ENTITIES_UPDATED_ENTRIES)?.unwrap_or_default();
		if count == 0 {
			return Ok(None);
		}
		ensure!(
			pb::get_varint(payload, field::PACKET_ENTITIES_HAS_PVS_VIS_BITS)?.unwrap_or_default() == 0,
			"legacy visibility bits"
		);
		let data = pb::get_bytes(payload, field::PACKET_ENTITIES_ENTITY_DATA)?.context("missing entity data")?;
		let sizes =
			pb::get_bytes(payload, field::PACKET_ENTITIES_SERIALIZED_ENTITIES)?.context("missing field lengths")?;
		let mut reader = BitReader::new(data);
		let mut writer = BitWriter::new();
		let mut sizes_out = Vec::new();
		let mut changed = Vec::new();
		let (mut pos, mut copied, mut sizes_copied) = (0, 0, 0);
		let mut index = -1i32;
		for _ in 0..count {
			let delta = i32::try_from(reader.read_ubitvar()?)?;
			index = index
				.checked_add(1)
				.and_then(|n| n.checked_add(delta))
				.context("invalid entity index")?;
			match reader.read_bits(2)? {
				entity::CMD_CREATE => {
					state.insert(index, reader.read_bits(self.schema.class_bits)?)?;
					reader.read_bits(entity::SERIAL_BITS)?;
					reader.read_varint32()?;
				}
				entity::CMD_UPDATE => {}
				entity::CMD_LEAVE => {
					state.leave(index);
					continue;
				}
				_ => {
					state.remove(index);
					continue;
				}
			}
			let size_pos = pos;
			let len = usize::try_from(pb::read_varint(sizes, &mut pos).context("missing field length")?)?;
			let start = reader.position();
			reader.skip(len)?;
			let end = reader.position();
			if !self.patterns.is_match(&data[start / 8..end.div_ceil(8)]) {
				continue;
			}
			let class = state.get(index).context("missing model entity class")?;
			let bits = Bits::slice(data, start, end);
			let (mut fields, pad) = codec::decode_fields(&self.schema, class, bits.bytes())?;
			ensure!(pad.len() + len == bits.bytes().len() * 8, "entity length mismatch");
			// Older converters can encode the same paths with a different
			// bit length. Retain their exact path prefix and all unrelated values.
			let values_len: usize = fields.iter().map(|f| f.value.len()).sum();
			let paths_len = len.checked_sub(values_len).context("invalid field section")?;
			let edits = self.handles(class, &mut fields);
			if edits == 0 {
				continue;
			}
			self.stats.entity_handles += edits;
			Bits::slice(data, copied, start).write_to(&mut writer);
			copied = end;
			let before = writer.bits_written();
			Bits::slice(data, start, start + paths_len).write_to(&mut writer);
			for f in &fields {
				f.value.write_to(&mut writer);
			}
			sizes_out.extend_from_slice(&sizes[sizes_copied..size_pos]);
			let after = writer.bits_written();
			ensure!((after - before) % 8 == len % 8, "unexpected field alignment change");
			pb::write_varint(&mut sizes_out, (after - before) as u64);
			changed.push((before, after, class, fields));
			sizes_copied = pos;
		}
		ensure!(pos == sizes.len(), "unused field lengths");
		if copied == 0 {
			return Ok(None);
		}
		Bits::slice(data, copied, data.len() * 8).write_to(&mut writer);
		sizes_out.extend_from_slice(&sizes[sizes_copied..]);
		let bytes = writer.finish();
		for (start, end, class, fields) in changed {
			let bits = Bits::slice(&bytes, start, end);
			let (decoded, padding) = codec::decode_fields(&self.schema, class, bits.bytes())?;
			ensure!(
				decoded == fields && padding.len() + bits.len() == bits.bytes().len() * 8,
				"entity readback mismatch"
			);
		}
		let mut edits = [
			pb::Edit::bytes(field::PACKET_ENTITIES_ENTITY_DATA, &bytes),
			pb::Edit::bytes(field::PACKET_ENTITIES_SERIALIZED_ENTITIES, &sizes_out),
		];
		let patched = pb::set_fields(payload, &mut edits)?;
		ensure!(edits.iter().all(|e| e.replaced == 1), "ambiguous packet entity fields");
		Ok(Some(patched))
	}
}

// A recording with only baseline handles needs no packet-entity decode. This
// matters for older cuts whose first update precedes the entity's creation.
// Check both wire encodings at all bit offsets. A match only triggers decoding,
// never a byte-level edit.
fn handle_patterns(ids: &BTreeMap<u64, u64>) -> Result<aho_corasick::AhoCorasick> {
	let mut patterns = Vec::new();
	for &id in ids.keys() {
		let varint = Bits::varint(id);
		for bytes in [varint.bytes(), &id.to_le_bytes()] {
			ensure!(bytes.len() >= 8, "unexpected short model ID");
			for shift in 0..8 {
				let mut bits = crate::demo::bits::BitWriter::new();
				bits.write_bits(0, shift);
				bits.write_bytes(bytes);
				// Ignore the two boundary bytes that can contain adjacent fields.
				patterns.push(bits.finish()[1..bytes.len()].to_vec());
			}
		}
	}
	Ok(aho_corasick::AhoCorasick::new(patterns)?)
}

fn last_entity_patch(src: &Demo<'_>, patterns: &aho_corasick::AhoCorasick) -> Result<Option<usize>> {
	for frame in src.frames.iter().rev() {
		if !packet::carries_messages(frame.cmd) {
			continue;
		}
		let data = frame.data()?;
		let stream = packet::stream(frame.cmd, &data)?;
		if !patterns.is_match(stream) {
			continue;
		}
		for msg in netmsg::split(stream)?.messages {
			if msg.msg_type == msg::SVC_PACKET_ENTITIES
				&& let Some(bytes) = pb::get_bytes(&msg.payload, field::PACKET_ENTITIES_ENTITY_DATA)?
				&& patterns.is_match(bytes)
			{
				return Ok(Some(frame.index));
			}
		}
	}
	Ok(None)
}

fn model_ids(paths: &BTreeMap<String, String>) -> BTreeMap<u64, u64> {
	paths
		.iter()
		.map(|(a, b)| (resource::resource_id(a), resource::resource_id(b)))
		.collect()
}

pub fn verify_model_repair(src: &Demo<'_>) -> Result<()> {
	let patterns = handle_patterns(&model_ids(&current_model_paths()?))?;
	ensure!(
		last_entity_patch(src, &patterns)?.is_none(),
		"unresolved model handle in packet entities"
	);
	Ok(())
}

pub fn repair_models<W: Write + Seek>(src: &Demo<'_>, output: W) -> Result<ModelRepair> {
	let paths = current_model_paths()?;
	let ids = model_ids(&paths);
	let patterns = handle_patterns(&ids)?;
	let last = last_entity_patch(src, &patterns)?;
	let schema = Schema::from_demo(src)?;
	let named = NamedSchema::from_schema(&schema)?;
	let mut models = Models {
		patterns,
		schema,
		named,
		paths,
		ids,
		stats: ModelRepair::default(),
	};
	let mut writer = DemoWriter::new(output, src.file_info_offset, src.spawn_groups_offset)?;
	let mut tables = BaselineRewriter::default();
	let mut live = EntityClasses::default();
	for frame in &src.frames {
		let edited = match frame.cmd {
			cmd::FILE_HEADER => Some(provenance::stamp(frame.data()?.into_owned(), provenance::MODEL_REPAIR)?),
			cmd::SPAWN_GROUPS => rewrite_spawn_groups(&frame.data()?, |p, tag| models.manifest(p, tag))?,
			cmd::STRING_TABLES => {
				let data = frame.data()?;
				let before = models.stats.baseline_handles;
				let out = tables.repair_snapshot(&data, |k, v| models.baseline(k, v))?;
				(models.stats.baseline_handles != before).then_some(out)
			}
			cmd::PACKET | cmd::SIGNON_PACKET | cmd::FULL_PACKET => {
				let full = frame.cmd == cmd::FULL_PACKET;
				let mut data = frame.data()?;
				let mut changed = false;
				if full && let Some(snapshot) = pb::get_bytes(&data, field::FULL_PACKET_STRING_TABLE)? {
					let before = models.stats.baseline_handles;
					let out = BaselineRewriter::default().repair_snapshot(snapshot, |k, v| models.baseline(k, v))?;
					if models.stats.baseline_handles != before {
						data = pb::set_bytes(&data, field::FULL_PACKET_STRING_TABLE, &out)?.0.into();
						changed = true;
					}
				}
				let mut stream = netmsg::split(packet::stream(frame.cmd, &data)?)?;
				let mut joined = false;
				let mut seek;
				let state = if full {
					seek = live.clone();
					&mut seek
				} else {
					&mut live
				};
				for m in &mut stream.messages {
					let replacement = match m.msg_type {
						msg::SVC_PACKET_ENTITIES if last.is_some_and(|i| frame.index <= i) => models
							.entities(&m.payload, state)
							.with_context(|| format!("frame {} tick {}", frame.index, frame.tick))?,
						msg::SVC_CREATE_STRING_TABLE
						| msg::SVC_UPDATE_STRING_TABLE
						| msg::SVC_CLEAR_ALL_STRING_TABLES => {
							let before = models.stats.baseline_handles;
							let out = tables.rewrite_message(m, false, &[], |key, value| {
								Ok(BaselineDecision::Replace {
									key: key.to_vec(),
									data: models.baseline(key, value)?,
								})
							})?;
							out.filter(|_| models.stats.baseline_handles != before)
						}
						t => match manifest_field_for(t) {
							Some(tag) => models.manifest(&m.payload, tag)?,
							None => None,
						},
					};
					if let Some(bytes) = replacement {
						m.payload = bytes.into();
						joined = true;
					}
				}
				if joined {
					Some(packet::with_stream(frame.cmd, &data, &netmsg::join(&stream))?)
				} else {
					changed.then(|| data.into_owned())
				}
			}
			_ => None,
		};
		if let Some(bytes) = edited {
			writer.write(Some(frame), frame.cmd, frame.compressed, frame.tick, &bytes)?;
		} else {
			writer.copy(frame)?;
		}
	}
	writer.write_tail(src.tail)?;
	writer.finish()?;
	Ok(models.stats)
}

#[test]
fn handle_candidates_cover_unaligned_streams() -> Result<()> {
	let ids = model_ids(&current_model_paths()?);
	let patterns = handle_patterns(&ids)?;
	for &id in ids.keys() {
		for prefix in 0..8 {
			for encoded in [Bits::varint(id), Bits::from_bytes(&id.to_le_bytes(), 64)] {
				let mut bits = BitWriter::new();
				bits.write_bits(0x7f, prefix);
				encoded.write_to(&mut bits);
				bits.write_bits(0x7f, 7);
				assert!(patterns.is_match(&bits.finish()));
			}
		}
	}
	for &id in ids.values() {
		assert!(!patterns.is_match(Bits::varint(id).bytes()));
		assert!(!patterns.is_match(&id.to_le_bytes()));
	}
	Ok(())
}
