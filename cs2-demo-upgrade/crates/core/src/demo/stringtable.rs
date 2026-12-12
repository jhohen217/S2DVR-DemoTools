use crate::demo::bits::{BitReader, BitWriter};
use anyhow::{Context, Result, ensure};
use std::borrow::Cow;
use std::collections::VecDeque;

const KEY_HISTORY: usize = 32;
const MAX_KEY: usize = 4096;

// Engine (`CNetworkStringTableClient::ParseUpdate`) adds delta + 2 on non-sequential indices.
const JUMP_BASE: i32 = 2;

#[derive(Clone, Debug)]
pub struct TableFormat {
	pub name: String,
	pub flags: i32,
	pub fixed_size: bool,
	pub size_bits: i32,
	pub varint_bitcounts: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexStep {
	Next,
	Jump(u32),
}

impl IndexStep {
	pub fn between(previous: i32, index: i32) -> Result<Self> {
		ensure!(
			index > previous,
			"string table entry {index} does not follow entry {previous}"
		);
		Ok(if index == previous + 1 {
			Self::Next
		} else {
			Self::Jump((index - previous - JUMP_BASE) as u32)
		})
	}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
	pub history: Option<(u32, u32)>,
	pub suffix: Vec<u8>,
	pub full: Vec<u8>,
}

impl Key {
	pub fn plain(key: &[u8]) -> Self {
		Self {
			history: None,
			suffix: key.to_vec(),
			full: key.to_vec(),
		}
	}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
	Fixed(Vec<u8>),
	Sized { compressed: bool, bytes: Vec<u8> },
}

impl Value {
	pub fn data(&self) -> Result<Cow<'_, [u8]>> {
		Ok(match self {
			Self::Fixed(bytes)
			| Self::Sized {
				compressed: false,
				bytes,
			} => Cow::Borrowed(bytes),
			Self::Sized {
				compressed: true,
				bytes,
			} => snap::raw::Decoder::new()
				.decompress_vec(bytes)
				.context("snappy string table value")?
				.into(),
		})
	}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
	pub index: i32,
	pub step: IndexStep,
	pub key: Option<Key>,
	pub value: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
	pub entries: Vec<Entry>,
	pub pad_bits: u32,
	pub pad_len: u32,
}

#[derive(Default)]
struct History(VecDeque<Vec<u8>>);

impl History {
	fn prefix(&self, pos: u32, len: u32) -> Option<&[u8]> {
		let base = self.0.get(pos as usize)?;
		Some(&base[..(len as usize).min(base.len())])
	}

	fn push(&mut self, key: Vec<u8>) {
		if self.0.len() == KEY_HISTORY {
			self.0.pop_front();
		}
		self.0.push_back(key);
	}
}

fn read_cstring(reader: &mut BitReader<'_>) -> Result<Vec<u8>> {
	let mut out = Vec::new();
	loop {
		match reader.read_bits(8)? as u8 {
			0 => return Ok(out),
			byte => out.push(byte),
		}
		ensure!(out.len() <= MAX_KEY, "unterminated string table key");
	}
}

pub fn decode(data: &[u8], count: i32, fmt: &TableFormat) -> Result<Update> {
	ensure!(count >= 0, "{}: negative entry count {count}", fmt.name);
	let mut reader = BitReader::new(data);
	let mut index = -1i32;
	let mut history = History::default();
	// Cap pre-allocation by bit count so a corrupt `count` cannot OOM before overrun fails.
	let mut entries = Vec::with_capacity((count as usize).min(data.len() * 8));

	for n in 0..count {
		let ctx = || format!("{} entry {n}", fmt.name);
		let step = if reader.read_bit().with_context(ctx)? {
			IndexStep::Next
		} else {
			IndexStep::Jump(reader.read_varint32().with_context(ctx)?)
		};
		index += match step {
			IndexStep::Next => 1,
			IndexStep::Jump(delta) => delta as i32 + JUMP_BASE,
		};

		let key = if reader.read_bit().with_context(ctx)? {
			let reference = if reader.read_bit().with_context(ctx)? {
				Some((reader.read_bits(5)?, reader.read_bits(5)?))
			} else {
				None
			};
			let suffix = read_cstring(&mut reader).with_context(ctx)?;
			let mut full = match reference {
				Some((pos, len)) => history
					.prefix(pos, len)
					.with_context(|| format!("{}: key history {pos} missing", ctx()))?
					.to_vec(),
				None => Vec::new(),
			};
			full.extend_from_slice(&suffix);
			history.push(full.clone());
			Some(Key {
				history: reference,
				suffix,
				full,
			})
		} else {
			None
		};

		let value = if !reader.read_bit().with_context(ctx)? {
			None
		} else if fmt.fixed_size {
			let bits = usize::try_from(fmt.size_bits).with_context(ctx)?;
			let start = reader.position();
			reader.skip(bits).with_context(ctx)?;
			let mut writer = BitWriter::with_capacity(bits.div_ceil(8));
			writer.copy_bits(data, start, bits);
			Some(Value::Fixed(writer.finish()))
		} else {
			let compressed = fmt.flags & 1 != 0 && reader.read_bit().with_context(ctx)?;
			let size = if fmt.varint_bitcounts {
				reader.read_ubitvar().with_context(ctx)?
			} else {
				reader.read_bits(17).with_context(ctx)?
			};
			let bytes = reader.read_bytes(size as usize).with_context(ctx)?;
			Some(Value::Sized { compressed, bytes })
		};

		entries.push(Entry {
			index,
			step,
			key,
			value,
		});
	}

	let pad_len = reader.bits_left() as u32;
	ensure!(pad_len < 8, "{}: {pad_len} bits left after {count} entries", fmt.name);
	let pad_bits = reader.read_bits(pad_len)?;
	Ok(Update {
		entries,
		pad_bits,
		pad_len,
	})
}

pub fn encode(update: &Update, fmt: &TableFormat) -> Result<Vec<u8>> {
	let mut writer = BitWriter::new();
	let mut index = -1i32;
	let mut history = History::default();

	for entry in &update.entries {
		match entry.step {
			IndexStep::Next => {
				ensure!(entry.index == index + 1, "entry {} is not the next index", entry.index);
				writer.write_bit(true);
			}
			IndexStep::Jump(delta) => {
				ensure!(
					entry.index == index + delta as i32 + JUMP_BASE,
					"entry {} does not match its jump",
					entry.index
				);
				writer.write_bit(false);
				writer.write_varint32(delta);
			}
		}
		index = entry.index;

		match &entry.key {
			Some(key) => {
				writer.write_bit(true);
				match key.history {
					Some((pos, len)) => {
						ensure!(
							pos < KEY_HISTORY as u32 && len < 32,
							"key history ({pos}, {len}) exceeds 5-bit encoding"
						);
						let base = history.prefix(pos, len).context("key history reference out of range")?;
						ensure!(
							key.full.len() == base.len() + key.suffix.len()
								&& key.full.starts_with(base)
								&& key.full.ends_with(&key.suffix),
							"key history reference no longer yields the key"
						);
						writer.write_bit(true);
						writer.write_bits(pos, 5);
						writer.write_bits(len, 5);
					}
					None => {
						ensure!(key.suffix == key.full, "key without history must be stored whole");
						writer.write_bit(false);
					}
				}
				writer.write_bytes(&key.suffix);
				writer.write_bits(0, 8);
				history.push(key.full.clone());
			}
			None => writer.write_bit(false),
		}

		match &entry.value {
			Some(Value::Fixed(bytes)) => {
				ensure!(fmt.fixed_size, "fixed-size value in a sized table");
				let bits = usize::try_from(fmt.size_bits).context("negative fixed size_bits")?;
				ensure!(
					bytes.len() * 8 >= bits,
					"fixed-size value has {} bits, expected at least {bits}",
					bytes.len() * 8
				);
				writer.write_bit(true);
				writer.copy_bits(bytes, 0, bits);
			}
			Some(Value::Sized { compressed, bytes }) => {
				ensure!(!fmt.fixed_size, "sized value in a fixed-size table");
				writer.write_bit(true);
				if fmt.flags & 1 != 0 {
					writer.write_bit(*compressed);
				} else {
					ensure!(!compressed, "compressed value in a table without compression");
				}
				if fmt.varint_bitcounts {
					writer.write_ubitvar(bytes.len() as u32);
				} else {
					ensure!(bytes.len() < 1 << 17, "string table value too large");
					writer.write_bits(bytes.len() as u32, 17);
				}
				writer.write_bytes(bytes);
			}
			None => writer.write_bit(false),
		}
	}

	if (writer.bits_written() + update.pad_len as usize).is_multiple_of(8) {
		writer.write_bits(update.pad_bits, update.pad_len);
	}
	Ok(writer.finish())
}
