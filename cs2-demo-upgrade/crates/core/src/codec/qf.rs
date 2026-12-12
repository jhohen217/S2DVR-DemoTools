// QuantizedFloat math follows LaihoE/demoparser (MIT, derived from dotabuff/manta):
// https://github.com/LaihoE/demoparser/blob/8035c3d9c61e00fb6634f76541e535f64f0f4d3f/src/parser/src/second_pass/decoder.rs

use crate::codec::bits::Bits;
use crate::demo::bits::{BitReader, BitWriter};
use anyhow::{Result, ensure};

const FLAG_ROUND_DOWN: u32 = 1 << 0;
const FLAG_ROUND_UP: u32 = 1 << 1;
const FLAG_ENCODE_ZERO: u32 = 1 << 2;
const FLAG_ENCODE_INTEGERS: u32 = 1 << 3;

const MAX_TABULATED_BITS: u32 = 20;

// Source 2 `CQuantizedFloatDecoder` (matches engine and dotabuff/manta f32 arithmetic).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuantizedFloat {
	low: f32,
	high: f32,
	decode_scale: f32,
	bit_count: u32,
	flags: u32,
}

impl QuantizedFloat {
	pub fn new(bit_count: u32, flags: i32, low: f32, high: f32) -> Self {
		if bit_count == 0 || bit_count >= 32 {
			return Self {
				low: 0.0,
				high: 0.0,
				decode_scale: 0.0,
				bit_count: 32,
				flags: 0,
			};
		}

		let mut spec = Self {
			low,
			high,
			decode_scale: 0.0,
			bit_count,
			flags: flags as u32,
		};
		spec.normalize_flags();

		let mut steps = 1u32 << spec.bit_count;
		if spec.has_flag(FLAG_ROUND_DOWN) {
			spec.high -= (spec.high - spec.low) / steps as f32;
		} else if spec.has_flag(FLAG_ROUND_UP) {
			spec.low += (spec.high - spec.low) / steps as f32;
		}

		if spec.has_flag(FLAG_ENCODE_INTEGERS) {
			let delta = (spec.high - spec.low).max(1.0);
			let log2_ceil = delta.log2().ceil();
			let range_exp = (log2_ceil.clamp(0.0, 30.0)) as u32;
			let range = 1u32 << range_exp;
			let mut needed_bits = spec.bit_count;
			while needed_bits < 31 && (1u32 << needed_bits) <= range {
				needed_bits += 1;
			}
			if needed_bits > spec.bit_count {
				spec.bit_count = needed_bits;
				steps = 1u32 << spec.bit_count;
			}
			let step_offset = range as f32 / steps as f32;
			spec.high = spec.low + (range as f32 - step_offset);
		}

		let encode_scale = spec.compute_scales(steps);

		// Drop endpoint/zero shortcut bits when normal quantization already hits the exact value.
		if spec.has_flag(FLAG_ROUND_DOWN) && spec.quantize(spec.low, encode_scale) == spec.low {
			spec.flags &= !FLAG_ROUND_DOWN;
		}
		if spec.has_flag(FLAG_ROUND_UP) && spec.quantize(spec.high, encode_scale) == spec.high {
			spec.flags &= !FLAG_ROUND_UP;
		}
		if spec.has_flag(FLAG_ENCODE_ZERO) && spec.quantize(0.0, encode_scale) == 0.0 {
			spec.flags &= !FLAG_ENCODE_ZERO;
		}
		spec
	}

	// Send-table encoding defaults an unset `high` bound to 1.0, whereas wire decoding defaults unset bounds to 0.0.
	pub fn for_encode(bit_count: u32, flags: Option<i32>, low: Option<f32>, high: Option<f32>) -> Self {
		Self::new(bit_count, flags.unwrap_or(0), low.unwrap_or(0.0), high.unwrap_or(1.0))
	}

	fn has_flag(&self, flag: u32) -> bool {
		self.flags & flag != 0
	}

	fn normalize_flags(&mut self) {
		if self.flags == 0 {
			return;
		}
		if (self.low == 0.0 && self.has_flag(FLAG_ROUND_DOWN)) || (self.high == 0.0 && self.has_flag(FLAG_ROUND_UP)) {
			self.flags &= !FLAG_ENCODE_ZERO;
		}
		if self.low == 0.0 && self.has_flag(FLAG_ENCODE_ZERO) {
			self.flags |= FLAG_ROUND_DOWN;
			self.flags &= !FLAG_ENCODE_ZERO;
		}
		if self.high == 0.0 && self.has_flag(FLAG_ENCODE_ZERO) {
			self.flags |= FLAG_ROUND_UP;
			self.flags &= !FLAG_ENCODE_ZERO;
		}
		if self.low > 0.0 || self.high < 0.0 {
			self.flags &= !FLAG_ENCODE_ZERO;
		}
		if self.has_flag(FLAG_ENCODE_INTEGERS) {
			self.flags &= !(FLAG_ROUND_UP | FLAG_ROUND_DOWN | FLAG_ENCODE_ZERO);
		}
	}

	fn compute_scales(&mut self, steps: u32) -> f32 {
		let range = self.high - self.low;
		let max_code: u32 = if self.bit_count == 32 {
			0xffff_fffe
		} else {
			(1u32 << self.bit_count) - 1
		};
		let max_code_f32 = max_code as f32;
		let overflows = |scale: f32| {
			let scaled = scale * range;
			scaled > max_code_f32 || f64::from(scaled) > f64::from(max_code_f32)
		};

		let mut encode_scale = if range.abs() <= 0.0 {
			max_code_f32
		} else {
			max_code_f32 / range
		};
		if overflows(encode_scale) {
			for factor in [0.9999f32, 0.99, 0.9, 0.8, 0.7] {
				encode_scale = max_code_f32 / range * factor;
				if !overflows(encode_scale) {
					break;
				}
			}
		}

		self.decode_scale = 1.0 / (steps - 1) as f32;
		encode_scale
	}

	fn quantize(&self, value: f32, encode_scale: f32) -> f32 {
		if value < self.low {
			return self.low;
		}
		if value > self.high {
			return self.high;
		}
		let bucket = ((value - self.low) * encode_scale) as u32;
		self.low + (self.high - self.low) * (bucket as f32 * self.decode_scale)
	}

	pub fn decode(&self, reader: &mut BitReader<'_>) -> Result<f32> {
		if self.bit_count >= 32 {
			return Ok(f32::from_bits(reader.read_bits(32)?));
		}
		if self.has_flag(FLAG_ROUND_DOWN) && reader.read_bit()? {
			return Ok(self.low);
		}
		if self.has_flag(FLAG_ROUND_UP) && reader.read_bit()? {
			return Ok(self.high);
		}
		if self.has_flag(FLAG_ENCODE_ZERO) && reader.read_bit()? {
			return Ok(0.0);
		}
		let code = reader.read_bits(self.bit_count)?;
		Ok(self.low + (self.high - self.low) * code as f32 * self.decode_scale)
	}

	pub fn skip(&self, reader: &mut BitReader<'_>) -> Result<()> {
		if self.bit_count >= 32 {
			return reader.skip(32);
		}
		for flag in [FLAG_ROUND_DOWN, FLAG_ROUND_UP, FLAG_ENCODE_ZERO] {
			if self.has_flag(flag) && reader.read_bit()? {
				return Ok(());
			}
		}
		reader.skip(self.bit_count as usize)
	}
}

// Pre-tabulates every encodable bit pattern via `QuantizedFloat::decode` so encoding picks the
// exact nearest representable value without re-implementing float rounding.
pub struct QfEncoder {
	entries: Vec<(f32, Bits)>,
}

impl QfEncoder {
	pub fn new(spec: &QuantizedFloat) -> Result<Self> {
		ensure!(
			spec.bit_count <= MAX_TABULATED_BITS,
			"{spec:?}: {} step bits exceed tabulation limit ({MAX_TABULATED_BITS})",
			spec.bit_count
		);

		let shortcut_count = [FLAG_ROUND_DOWN, FLAG_ROUND_UP, FLAG_ENCODE_ZERO]
			.into_iter()
			.filter(|&flag| spec.has_flag(flag))
			.count() as u32;

		let mut entries = Vec::with_capacity((1usize << spec.bit_count) + shortcut_count as usize);
		let mut record_candidate = |writer: BitWriter| -> Result<()> {
			let bit_len = writer.bits_written();
			let bytes = writer.finish();
			let mut reader = BitReader::new(&bytes);
			let decoded = spec.decode(&mut reader)?;
			ensure!(
				reader.position() == bit_len,
				"{spec:?}: decoded {} bits of a {bit_len}-bit candidate",
				reader.position()
			);
			entries.push((decoded, Bits::from_bytes(&bytes, bit_len)));
			Ok(())
		};

		for prefix_zeros in 0..shortcut_count {
			let mut writer = BitWriter::new();
			writer.write_bits(0, prefix_zeros);
			writer.write_bit(true);
			record_candidate(writer)?;
		}
		for code in 0..(1u32 << spec.bit_count) {
			let mut writer = BitWriter::new();
			writer.write_bits(0, shortcut_count);
			writer.write_bits(code, spec.bit_count);
			record_candidate(writer)?;
		}

		entries.sort_by(|left, right| left.0.total_cmp(&right.0));
		Ok(Self { entries })
	}

	pub fn encode(&self, target: f32) -> &Bits {
		&self.nearest(target).1
	}

	pub fn decoded(&self, target: f32) -> f32 {
		self.nearest(target).0
	}

	fn nearest(&self, target: f32) -> &(f32, Bits) {
		let idx = self.entries.partition_point(|(value, _)| *value < target);
		match (
			idx.checked_sub(1).map(|prev| &self.entries[prev]),
			self.entries.get(idx),
		) {
			(Some(below), Some(above)) if (target - below.0).abs() <= (above.0 - target).abs() => below,
			(_, Some(above)) => above,
			(Some(below), None) => below,
			(None, None) => unreachable!("tabulated quantized float always contains integer steps"),
		}
	}
}
