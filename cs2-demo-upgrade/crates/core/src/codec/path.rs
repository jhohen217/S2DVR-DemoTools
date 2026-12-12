// Field-path Huffman table and decode ops follow LaihoE/demoparser (MIT, derived from dotabuff/manta):
// https://github.com/LaihoE/demoparser/blob/8035c3d9c61e00fb6634f76541e535f64f0f4d3f/src/parser/src/second_pass/path_ops.rs

use crate::codec::decoder::{encode_zigzag32, read_zigzag32};
use crate::demo::bits::{BitReader, BitWriter};
use anyhow::{Context, Result, bail, ensure};
use std::sync::OnceLock;

pub const MAX_PATH_DEPTH: usize = 7;
const MAX_PATHS: usize = 100_000;
const MAX_CODE_BITS: u32 = 17;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Op {
	PlusOne = 0,
	PlusTwo = 1,
	PlusThree = 2,
	PlusFour = 3,
	PlusN = 4,
	PushOneLeftDeltaZeroRightZero = 5,
	PushOneLeftDeltaZeroRightNonZero = 6,
	PushOneLeftDeltaOneRightZero = 7,
	PushOneLeftDeltaOneRightNonZero = 8,
	PushOneLeftDeltaNRightZero = 9,
	PushOneLeftDeltaNRightNonZero = 10,
	PushOneLeftDeltaNRightNonZeroPack6Bits = 11,
	PushOneLeftDeltaNRightNonZeroPack8Bits = 12,
	PushTwoLeftDeltaZero = 13,
	PushTwoPack5LeftDeltaZero = 14,
	PushThreeLeftDeltaZero = 15,
	PushThreePack5LeftDeltaZero = 16,
	PushTwoLeftDeltaOne = 17,
	PushTwoPack5LeftDeltaOne = 18,
	PushThreeLeftDeltaOne = 19,
	PushThreePack5LeftDeltaOne = 20,
	PushTwoLeftDeltaN = 21,
	PushTwoPack5LeftDeltaN = 22,
	PushThreeLeftDeltaN = 23,
	PushThreePack5LeftDeltaN = 24,
	PushN = 25,
	PushNAndNonTopographical = 26,
	PopOnePlusOne = 27,
	PopOnePlusN = 28,
	PopAllButOnePlusOne = 29,
	PopAllButOnePlusN = 30,
	PopAllButOnePlusNPack3Bits = 31,
	PopAllButOnePlusNPack6Bits = 32,
	PopNPlusOne = 33,
	PopNPlusN = 34,
	PopNAndNonTopographical = 35,
	NonTopoComplex = 36,
	NonTopoPenultimatePlusOne = 37,
	NonTopoComplexPack4Bits = 38,
	Finish = 39,
}

impl Op {
	const ALL: [Self; 40] = [
		Self::PlusOne,
		Self::PlusTwo,
		Self::PlusThree,
		Self::PlusFour,
		Self::PlusN,
		Self::PushOneLeftDeltaZeroRightZero,
		Self::PushOneLeftDeltaZeroRightNonZero,
		Self::PushOneLeftDeltaOneRightZero,
		Self::PushOneLeftDeltaOneRightNonZero,
		Self::PushOneLeftDeltaNRightZero,
		Self::PushOneLeftDeltaNRightNonZero,
		Self::PushOneLeftDeltaNRightNonZeroPack6Bits,
		Self::PushOneLeftDeltaNRightNonZeroPack8Bits,
		Self::PushTwoLeftDeltaZero,
		Self::PushTwoPack5LeftDeltaZero,
		Self::PushThreeLeftDeltaZero,
		Self::PushThreePack5LeftDeltaZero,
		Self::PushTwoLeftDeltaOne,
		Self::PushTwoPack5LeftDeltaOne,
		Self::PushThreeLeftDeltaOne,
		Self::PushThreePack5LeftDeltaOne,
		Self::PushTwoLeftDeltaN,
		Self::PushTwoPack5LeftDeltaN,
		Self::PushThreeLeftDeltaN,
		Self::PushThreePack5LeftDeltaN,
		Self::PushN,
		Self::PushNAndNonTopographical,
		Self::PopOnePlusOne,
		Self::PopOnePlusN,
		Self::PopAllButOnePlusOne,
		Self::PopAllButOnePlusN,
		Self::PopAllButOnePlusNPack3Bits,
		Self::PopAllButOnePlusNPack6Bits,
		Self::PopNPlusOne,
		Self::PopNPlusN,
		Self::PopNAndNonTopographical,
		Self::NonTopoComplex,
		Self::NonTopoPenultimatePlusOne,
		Self::NonTopoComplexPack4Bits,
		Self::Finish,
	];

	#[inline]
	fn from_index(idx: u8) -> Self {
		Self::ALL[usize::from(idx)]
	}
}

// Source 2 field-path Huffman codes (first char of each bitstring is bit 0 in the LSB stream).
const HUFFMAN_CODES: [(Op, &str); 40] = [
	(Op::PlusOne, "0"),
	(Op::Finish, "10"),
	(Op::PushOneLeftDeltaOneRightNonZero, "11000"),
	(Op::PlusThree, "110010"),
	(Op::PopAllButOnePlusOne, "110011"),
	(Op::PlusN, "11010"),
	(Op::PopAllButOnePlusN, "110110000"),
	(Op::NonTopoComplexPack4Bits, "1101100010"),
	(Op::PopNAndNonTopographical, "1101100011000000"),
	(Op::PopNPlusN, "1101100011000001"),
	(Op::PopOnePlusOne, "110110001100001"),
	(Op::PushN, "1101100011000100"),
	(Op::PushThreePack5LeftDeltaN, "1101100011000101"),
	(Op::PopNPlusOne, "1101100011000110"),
	(Op::PopOnePlusN, "1101100011000111"),
	(Op::PushTwoLeftDeltaZero, "1101100011001000"),
	(Op::PushThreeLeftDeltaZero, "11011000110010010"),
	(Op::PushTwoPack5LeftDeltaZero, "11011000110010011"),
	(Op::PushOneLeftDeltaZeroRightNonZero, "110110001100101"),
	(Op::PushTwoLeftDeltaN, "11011000110011000"),
	(Op::PushThreePack5LeftDeltaOne, "11011000110011001"),
	(Op::PushThreeLeftDeltaN, "11011000110011010"),
	(Op::PushTwoPack5LeftDeltaN, "11011000110011011"),
	(Op::PushTwoLeftDeltaOne, "11011000110011100"),
	(Op::PushThreePack5LeftDeltaZero, "11011000110011101"),
	(Op::PushThreeLeftDeltaOne, "11011000110011110"),
	(Op::PushTwoPack5LeftDeltaOne, "11011000110011111"),
	(Op::PushOneLeftDeltaZeroRightZero, "110110001101"),
	(Op::NonTopoComplex, "11011000111"),
	(Op::PushOneLeftDeltaNRightNonZero, "11011001"),
	(Op::PushOneLeftDeltaOneRightZero, "11011010"),
	(Op::PushOneLeftDeltaNRightNonZeroPack8Bits, "110110110"),
	(Op::NonTopoPenultimatePlusOne, "110110111"),
	(Op::PushOneLeftDeltaNRightZero, "11011100"),
	(Op::PopAllButOnePlusNPack3Bits, "110111010"),
	(Op::PushNAndNonTopographical, "110111011"),
	(Op::PopAllButOnePlusNPack6Bits, "11011110"),
	(Op::PlusFour, "11011111"),
	(Op::PlusTwo, "1110"),
	(Op::PushOneLeftDeltaNRightNonZeroPack6Bits, "1111"),
];

const CODES_BY_OP: [(u32, u32); 40] = {
	let mut table = [(0u32, 0u32); 40];
	let mut i = 0;
	while i < HUFFMAN_CODES.len() {
		let (op, bits) = HUFFMAN_CODES[i];
		let bytes = bits.as_bytes();
		let mut pattern = 0u32;
		let mut bit = 0;
		while bit < bytes.len() {
			pattern |= ((bytes[bit] == b'1') as u32) << bit;
			bit += 1;
		}
		table[op as usize] = (pattern, bytes.len() as u32);
		i += 1;
	}
	table
};

// 17-bit direct lookup table: low byte = `Op as u8`, high byte = code length in bits.
fn decode_table() -> &'static [u16] {
	static TABLE: OnceLock<Box<[u16]>> = OnceLock::new();
	TABLE.get_or_init(|| {
		let mut table = vec![0u16; 1 << MAX_CODE_BITS].into_boxed_slice();
		for (op_idx, &(pattern, len)) in CODES_BY_OP.iter().enumerate() {
			let entry = op_idx as u16 | ((len as u16) << 8);
			for suffix in 0..(1u32 << (MAX_CODE_BITS - len)) {
				table[(pattern | (suffix << len)) as usize] = entry;
			}
		}
		table
	})
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Path {
	indices: [i32; MAX_PATH_DEPTH],
	len: u8,
}

impl Path {
	pub fn from_slice(indices: &[i32]) -> Self {
		assert!(
			indices.len() <= MAX_PATH_DEPTH,
			"field path depth {} exceeds {MAX_PATH_DEPTH}",
			indices.len()
		);
		let mut buf = [0; MAX_PATH_DEPTH];
		buf[..indices.len()].copy_from_slice(indices);
		Self {
			indices: buf,
			len: indices.len() as u8,
		}
	}

	pub fn as_slice(&self) -> &[i32] {
		&self.indices[..usize::from(self.len)]
	}

	fn start() -> Self {
		Self::from_slice(&[-1])
	}
}

impl std::fmt::Debug for Path {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "{:?}", self.as_slice())
	}
}

// Invariant: slots past `last` stay 0 so `Path` snapshots copy without clearing.
struct Cursor {
	indices: [i32; MAX_PATH_DEPTH],
	last: usize,
}

impl Cursor {
	fn new() -> Self {
		Self {
			indices: [-1, 0, 0, 0, 0, 0, 0],
			last: 0,
		}
	}

	fn at(&mut self, idx: usize) -> Result<&mut i32> {
		self.indices
			.get_mut(idx)
			.context("field path deeper than maximum depth 7")
	}

	fn leaf(&mut self) -> Result<&mut i32> {
		self.at(self.last)
	}

	fn push(&mut self, value: i32) -> Result<()> {
		self.last += 1;
		*self.leaf()? = value;
		Ok(())
	}

	fn pop(&mut self, count: usize) -> Result<()> {
		for _ in 0..count {
			*self.leaf()? = 0;
			self.last = self.last.checked_sub(1).context("field path popped below root")?;
		}
		Ok(())
	}

	fn pop_to_root(&mut self) {
		self.indices[1..=self.last].fill(0);
		self.last = 0;
	}

	fn snapshot(&self) -> Path {
		debug_assert!(self.indices[self.last + 1..].iter().all(|&v| v == 0));
		Path {
			indices: self.indices,
			len: (self.last + 1) as u8,
		}
	}
}

fn read_fp_uint(reader: &mut BitReader<'_>) -> Result<u32> {
	for width in [2u32, 4, 10, 17] {
		if reader.read_bit()? {
			return reader.read_bits(width);
		}
	}
	reader.read_bits(31)
}

#[inline]
fn write_fp_uint(writer: &mut BitWriter, value: u32) {
	if value < 4 {
		writer.write_bits(1 | (value << 1), 3);
	} else if value < 16 {
		writer.write_bits(0b10 | (value << 2), 6);
	} else {
		writer.write_bits(0, 2);
		for width in [10u32, 17] {
			if value < (1 << width) {
				writer.write_bit(true);
				writer.write_bits(value, width);
				return;
			}
			writer.write_bit(false);
		}
		writer.write_bits(value, 31);
	}
}

#[inline]
fn write_op(writer: &mut BitWriter, op: Op) {
	let (pattern, len) = CODES_BY_OP[op as usize];
	writer.write_bits(pattern, len);
}

fn write_zigzag32(writer: &mut BitWriter, value: i32) {
	writer.write_varint32(encode_zigzag32(value));
}

fn checked_delta(target: i32, current: i32, offset: i32) -> Result<i32> {
	i32::try_from(i64::from(target) - i64::from(current) - i64::from(offset)).context("field path delta overflow")
}

fn write_flagged_zigzags(writer: &mut BitWriter, current: &[i32], target: &[i32], offset: i32) -> Result<()> {
	for (&cur, &tgt) in current.iter().zip(target) {
		if cur == tgt {
			writer.write_bit(false);
		} else {
			writer.write_bit(true);
			write_zigzag32(writer, checked_delta(tgt, cur, offset)?);
		}
	}
	Ok(())
}

fn apply_flagged_deltas(
	reader: &mut BitReader<'_>,
	cursor: &mut Cursor,
	mut read_delta: impl FnMut(&mut BitReader<'_>) -> Result<i32>,
) -> Result<()> {
	for idx in 0..=cursor.last {
		if reader.read_bit()? {
			*cursor.at(idx)? += read_delta(reader)?;
		}
	}
	Ok(())
}

fn push_elements(reader: &mut BitReader<'_>, cursor: &mut Cursor, count: usize, packed_5bit: bool) -> Result<()> {
	for _ in 0..count {
		let value = if packed_5bit {
			reader.read_bits(5)?
		} else {
			read_fp_uint(reader)?
		};
		cursor.push(value as i32)?;
	}
	Ok(())
}

fn apply_op(op: Op, reader: &mut BitReader<'_>, cursor: &mut Cursor) -> Result<()> {
	match op {
		Op::PlusN => *cursor.leaf()? += read_fp_uint(reader)? as i32 + 5,

		Op::PushOneLeftDeltaZeroRightZero => cursor.push(0)?,
		Op::PushOneLeftDeltaZeroRightNonZero => cursor.push(read_fp_uint(reader)? as i32)?,
		Op::PushOneLeftDeltaOneRightZero => {
			*cursor.leaf()? += 1;
			cursor.push(0)?;
		}
		Op::PushOneLeftDeltaOneRightNonZero => {
			*cursor.leaf()? += 1;
			cursor.push(read_fp_uint(reader)? as i32)?;
		}
		Op::PushOneLeftDeltaNRightZero => {
			*cursor.leaf()? += read_fp_uint(reader)? as i32;
			cursor.push(0)?;
		}
		Op::PushOneLeftDeltaNRightNonZero => {
			*cursor.leaf()? += read_fp_uint(reader)? as i32 + 2;
			cursor.push(read_fp_uint(reader)? as i32 + 1)?;
		}
		Op::PushOneLeftDeltaNRightNonZeroPack6Bits => {
			*cursor.leaf()? += reader.read_bits(3)? as i32 + 2;
			cursor.push(reader.read_bits(3)? as i32 + 1)?;
		}
		Op::PushOneLeftDeltaNRightNonZeroPack8Bits => {
			*cursor.leaf()? += reader.read_bits(4)? as i32 + 2;
			cursor.push(reader.read_bits(4)? as i32 + 1)?;
		}

		Op::PushTwoLeftDeltaZero => push_elements(reader, cursor, 2, false)?,
		Op::PushTwoPack5LeftDeltaZero => push_elements(reader, cursor, 2, true)?,
		Op::PushThreeLeftDeltaZero => push_elements(reader, cursor, 3, false)?,
		Op::PushThreePack5LeftDeltaZero => push_elements(reader, cursor, 3, true)?,
		Op::PushTwoLeftDeltaOne => {
			*cursor.leaf()? += 1;
			push_elements(reader, cursor, 2, false)?;
		}
		Op::PushTwoPack5LeftDeltaOne => {
			*cursor.leaf()? += 1;
			push_elements(reader, cursor, 2, true)?;
		}
		Op::PushThreeLeftDeltaOne => {
			*cursor.leaf()? += 1;
			push_elements(reader, cursor, 3, false)?;
		}
		Op::PushThreePack5LeftDeltaOne => {
			*cursor.leaf()? += 1;
			push_elements(reader, cursor, 3, true)?;
		}
		Op::PushTwoLeftDeltaN => {
			*cursor.leaf()? += reader.read_ubitvar()? as i32 + 2;
			push_elements(reader, cursor, 2, false)?;
		}
		Op::PushTwoPack5LeftDeltaN => {
			*cursor.leaf()? += reader.read_ubitvar()? as i32 + 2;
			push_elements(reader, cursor, 2, true)?;
		}
		Op::PushThreeLeftDeltaN => {
			*cursor.leaf()? += reader.read_ubitvar()? as i32 + 2;
			push_elements(reader, cursor, 3, false)?;
		}
		Op::PushThreePack5LeftDeltaN => {
			*cursor.leaf()? += reader.read_ubitvar()? as i32 + 2;
			push_elements(reader, cursor, 3, true)?;
		}

		Op::PushN => {
			let count = reader.read_ubitvar()? as usize;
			*cursor.leaf()? += reader.read_ubitvar()? as i32;
			push_elements(reader, cursor, count, false)?;
		}
		Op::PushNAndNonTopographical => {
			apply_flagged_deltas(reader, cursor, |r| Ok(read_zigzag32(r)? + 1))?;
			let count = reader.read_ubitvar()? as usize;
			push_elements(reader, cursor, count, false)?;
		}

		Op::PopOnePlusOne => {
			cursor.pop(1)?;
			*cursor.leaf()? += 1;
		}
		Op::PopOnePlusN => {
			cursor.pop(1)?;
			*cursor.leaf()? += read_fp_uint(reader)? as i32 + 1;
		}
		Op::PopAllButOnePlusOne => {
			cursor.pop_to_root();
			cursor.indices[0] += 1;
		}
		Op::PopAllButOnePlusN => {
			cursor.pop_to_root();
			cursor.indices[0] += read_fp_uint(reader)? as i32 + 1;
		}
		Op::PopAllButOnePlusNPack3Bits => {
			cursor.pop_to_root();
			cursor.indices[0] += reader.read_bits(3)? as i32 + 1;
		}
		Op::PopAllButOnePlusNPack6Bits => {
			cursor.pop_to_root();
			cursor.indices[0] += reader.read_bits(6)? as i32 + 1;
		}
		Op::PopNPlusOne => {
			let count = read_fp_uint(reader)? as usize;
			cursor.pop(count)?;
			*cursor.leaf()? += 1;
		}
		Op::PopNPlusN => {
			let count = read_fp_uint(reader)? as usize;
			cursor.pop(count)?;
			*cursor.leaf()? += read_zigzag32(reader)?;
		}
		Op::PopNAndNonTopographical => {
			let count = read_fp_uint(reader)? as usize;
			cursor.pop(count)?;
			apply_flagged_deltas(reader, cursor, read_zigzag32)?;
		}

		Op::NonTopoComplex => apply_flagged_deltas(reader, cursor, read_zigzag32)?,
		Op::NonTopoPenultimatePlusOne => {
			let penultimate = cursor.last.checked_sub(1).context("penultimate op on depth-1 path")?;
			*cursor.at(penultimate)? += 1;
		}
		Op::NonTopoComplexPack4Bits => {
			apply_flagged_deltas(reader, cursor, |r| Ok(r.read_bits(4)? as i32 - 7))?;
		}

		Op::PlusOne | Op::PlusTwo | Op::PlusThree | Op::PlusFour | Op::Finish => {
			unreachable!("handled in decode_into")
		}
	}
	Ok(())
}

pub fn decode_into(reader: &mut BitReader<'_>, out: &mut Vec<Path>) -> Result<()> {
	let table = decode_table();
	let mut cursor = Cursor::new();
	out.clear();
	loop {
		let entry = table[reader.peek_bits(MAX_CODE_BITS) as usize];
		let op = Op::from_index((entry & 0xff) as u8);
		let bit_len = usize::from(entry >> 8);
		reader.skip(bit_len).context("field path op")?;
		if op == Op::Finish {
			return Ok(());
		}
		if matches!(op, Op::PlusOne | Op::PlusTwo | Op::PlusThree | Op::PlusFour) {
			cursor.indices[cursor.last] += i32::from(op as u8) + 1;
		} else {
			apply_op(op, reader, &mut cursor).with_context(|| format!("field path {op:?}"))?;
		}
		out.push(cursor.snapshot());
		ensure!(out.len() < MAX_PATHS, "runaway field path list");
	}
}

pub fn decode(reader: &mut BitReader<'_>) -> Result<Vec<Path>> {
	let mut out = Vec::new();
	decode_into(reader, &mut out)?;
	Ok(out)
}

// Encodes one transition `current -> target` using CS2's own op-selection priority so
// unmodified path lists re-encode byte-identically.
fn encode_transition(writer: &mut BitWriter, current: &[i32], target: &[i32]) -> Result<()> {
	let cur_len = current.len();
	let tgt_len = target.len();

	if tgt_len == cur_len {
		return encode_same_depth(writer, current, target);
	}
	if tgt_len > cur_len {
		return encode_push(writer, current, target);
	}
	encode_pop(writer, current, target)
}

fn encode_same_depth(writer: &mut BitWriter, current: &[i32], target: &[i32]) -> Result<()> {
	let last = current.len() - 1;
	if current[..last] == target[..last] {
		let delta = i64::from(target[last]) - i64::from(current[last]);
		match delta {
			1 => {
				write_op(writer, Op::PlusOne);
				return Ok(());
			}
			2 => {
				write_op(writer, Op::PlusTwo);
				return Ok(());
			}
			3 => {
				write_op(writer, Op::PlusThree);
				return Ok(());
			}
			4 => {
				write_op(writer, Op::PlusFour);
				return Ok(());
			}
			5.. if delta - 5 < (1i64 << 31) => {
				write_op(writer, Op::PlusN);
				write_fp_uint(writer, (delta - 5) as u32);
				return Ok(());
			}
			_ => {}
		}
	}

	if current.len() >= 2
		&& current[..last - 1] == target[..last - 1]
		&& target[last - 1] == current[last - 1].wrapping_add(1)
		&& target[last] == current[last]
	{
		write_op(writer, Op::NonTopoPenultimatePlusOne);
		return Ok(());
	}

	let fits_pack4 = current
		.iter()
		.zip(target)
		.all(|(&cur, &tgt)| (-7..=8).contains(&(i64::from(tgt) - i64::from(cur))));
	if fits_pack4 {
		write_op(writer, Op::NonTopoComplexPack4Bits);
		for (&cur, &tgt) in current.iter().zip(target) {
			if cur == tgt {
				writer.write_bit(false);
			} else {
				writer.write_bit(true);
				writer.write_bits((tgt - cur + 7) as u32, 4);
			}
		}
		return Ok(());
	}

	write_op(writer, Op::NonTopoComplex);
	write_flagged_zigzags(writer, current, target, 0)
}

fn encode_push(writer: &mut BitWriter, current: &[i32], target: &[i32]) -> Result<()> {
	let cur_len = current.len();
	let pushed = &target[cur_len..];
	ensure!(
		pushed.iter().all(|&value| value >= 0),
		"cannot push negative field path index in {target:?}"
	);

	let prefix_matches = current[..cur_len - 1] == target[..cur_len - 1];
	let leaf_delta = i64::from(target[cur_len - 1]) - i64::from(current[cur_len - 1]);
	if prefix_matches && (0..(1i64 << 31)).contains(&leaf_delta) {
		let delta = leaf_delta as u32;
		match pushed {
			[right] => {
				let right = *right as u32;
				match (delta, right) {
					(0, 0) => write_op(writer, Op::PushOneLeftDeltaZeroRightZero),
					(0, _) => {
						write_op(writer, Op::PushOneLeftDeltaZeroRightNonZero);
						write_fp_uint(writer, right);
					}
					(1, 0) => write_op(writer, Op::PushOneLeftDeltaOneRightZero),
					(1, _) => {
						write_op(writer, Op::PushOneLeftDeltaOneRightNonZero);
						write_fp_uint(writer, right);
					}
					(_, 0) => {
						write_op(writer, Op::PushOneLeftDeltaNRightZero);
						write_fp_uint(writer, delta);
					}
					// Engine checks `delta <= 8 && right <= 7` for 6-bit pack and `<= 16 && <= 15` for 8-bit pack.
					(2..=8, 1..=7) => {
						write_op(writer, Op::PushOneLeftDeltaNRightNonZeroPack6Bits);
						writer.write_bits(delta - 2, 3);
						writer.write_bits(right - 1, 3);
					}
					(2..=16, 1..=15) => {
						write_op(writer, Op::PushOneLeftDeltaNRightNonZeroPack8Bits);
						writer.write_bits(delta - 2, 4);
						writer.write_bits(right - 1, 4);
					}
					_ => {
						write_op(writer, Op::PushOneLeftDeltaNRightNonZero);
						write_fp_uint(writer, delta - 2);
						write_fp_uint(writer, right - 1);
					}
				}
				return Ok(());
			}
			[_, _] | [_, _, _] => {
				let pack5 = pushed.iter().all(|&value| value < 32) && delta <= 32;
				let op = match (delta, pushed.len(), pack5) {
					(0, 2, false) => Op::PushTwoLeftDeltaZero,
					(0, 2, true) => Op::PushTwoPack5LeftDeltaZero,
					(0, 3, false) => Op::PushThreeLeftDeltaZero,
					(0, 3, true) => Op::PushThreePack5LeftDeltaZero,
					(1, 2, false) => Op::PushTwoLeftDeltaOne,
					(1, 2, true) => Op::PushTwoPack5LeftDeltaOne,
					(1, 3, false) => Op::PushThreeLeftDeltaOne,
					(1, 3, true) => Op::PushThreePack5LeftDeltaOne,
					(_, 2, false) => Op::PushTwoLeftDeltaN,
					(_, 2, true) => Op::PushTwoPack5LeftDeltaN,
					(_, 3, false) => Op::PushThreeLeftDeltaN,
					(_, 3, true) => Op::PushThreePack5LeftDeltaN,
					_ => unreachable!(),
				};
				write_op(writer, op);
				if delta >= 2 {
					writer.write_ubitvar(delta - 2);
				}
				for &value in pushed {
					if pack5 {
						writer.write_bits(value as u32, 5);
					} else {
						write_fp_uint(writer, value as u32);
					}
				}
				return Ok(());
			}
			_ => {
				write_op(writer, Op::PushN);
				writer.write_ubitvar(pushed.len() as u32);
				writer.write_ubitvar(delta);
				for &value in pushed {
					write_fp_uint(writer, value as u32);
				}
				return Ok(());
			}
		}
	}

	write_op(writer, Op::PushNAndNonTopographical);
	write_flagged_zigzags(writer, current, &target[..cur_len], 1)?;
	writer.write_ubitvar(pushed.len() as u32);
	for &value in pushed {
		write_fp_uint(writer, value as u32);
	}
	Ok(())
}

fn encode_pop(writer: &mut BitWriter, current: &[i32], target: &[i32]) -> Result<()> {
	let cur_len = current.len();
	let tgt_len = target.len();
	let pop_count = (cur_len - tgt_len) as u32;

	if tgt_len == 1 {
		let delta = i64::from(target[0]) - i64::from(current[0]);
		match delta {
			1 => {
				write_op(writer, Op::PopAllButOnePlusOne);
				return Ok(());
			}
			2..=8 => {
				write_op(writer, Op::PopAllButOnePlusNPack3Bits);
				writer.write_bits((delta - 1) as u32, 3);
				return Ok(());
			}
			9..=64 => {
				write_op(writer, Op::PopAllButOnePlusNPack6Bits);
				writer.write_bits((delta - 1) as u32, 6);
				return Ok(());
			}
			65.. if delta - 1 < (1i64 << 31) => {
				write_op(writer, Op::PopAllButOnePlusN);
				write_fp_uint(writer, (delta - 1) as u32);
				return Ok(());
			}
			_ => {}
		}
	}

	if current[..tgt_len - 1] == target[..tgt_len - 1] {
		let delta = i64::from(target[tgt_len - 1]) - i64::from(current[tgt_len - 1]);
		if pop_count == 1 {
			if delta == 1 {
				write_op(writer, Op::PopOnePlusOne);
				return Ok(());
			}
			if delta >= 2 && delta - 1 < (1i64 << 31) {
				write_op(writer, Op::PopOnePlusN);
				write_fp_uint(writer, (delta - 1) as u32);
				return Ok(());
			}
		}
		if delta == 1 {
			write_op(writer, Op::PopNPlusOne);
			write_fp_uint(writer, pop_count);
			return Ok(());
		}
		write_op(writer, Op::PopNPlusN);
		write_fp_uint(writer, pop_count);
		write_zigzag32(writer, checked_delta(target[tgt_len - 1], current[tgt_len - 1], 0)?);
		return Ok(());
	}

	write_op(writer, Op::PopNAndNonTopographical);
	write_fp_uint(writer, pop_count);
	write_flagged_zigzags(writer, &current[..tgt_len], target, 0)
}

pub fn encode(writer: &mut BitWriter, paths: impl IntoIterator<Item = Path>) -> Result<()> {
	let mut current = Path::start();
	for target in paths {
		if target.as_slice().is_empty() {
			bail!("cannot encode an empty field path");
		}
		encode_transition(writer, current.as_slice(), target.as_slice())?;
		current = target;
	}
	write_op(writer, Op::Finish);
	Ok(())
}
