// Field bitstream decoders follow LaihoE/demoparser (MIT):
// https://github.com/LaihoE/demoparser/blob/8035c3d9c61e00fb6634f76541e535f64f0f4d3f/src/parser/src/second_pass/decoder.rs

use crate::codec::qf::QuantizedFloat;
use crate::demo::bits::BitReader;
use anyhow::{Context, Result, bail};

const COORD_INT_BITS: u32 = 14;
const COORD_FRAC_BITS: u32 = 5;
const COORD_FRAC_SCALE: f64 = 1.0 / 32.0;

const NORMAL_FRAC_BITS: u32 = 11;
const NORMAL_DENOMINATOR: f64 = ((1u32 << NORMAL_FRAC_BITS) - 1) as f64;

const PRECISE_ANGLE_BITS: u32 = 20;
const PRECISE_ANGLE_DIVISOR: f32 = (1u32 << PRECISE_ANGLE_BITS) as f32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Decoder {
	Boolean,
	Component,
	Signed,
	Unsigned,
	Unsigned64,
	Fixed64,
	Ammo,
	Noscale,
	FloatCoord,
	FloatSimulationTime,
	QuantizedFloat(u16),
	VectorNormal,
	VectorNoscale,
	VectorFloatCoord,
	QAnglePitchYaw,
	QAngle3(u8),
	QAngleVar,
	QAnglePrecise,
	GameModeRules,
	String,
	BinaryBlock,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
	Bool(bool),
	U32(u32),
	I32(i32),
	U64(u64),
	F32(f32),
	Vec3([f32; 3]),
	String(String),
}

impl Value {
	pub fn as_u64(&self) -> Option<u64> {
		match *self {
			Self::Bool(b) => Some(u64::from(b)),
			Self::U32(v) => Some(u64::from(v)),
			Self::I32(v) => Some(v as u64),
			Self::U64(v) => Some(v),
			_ => None,
		}
	}
}

// Source 2 entity varint32 caps at 5 bytes and ignores the continuation bit on byte 5.
pub(crate) fn read_varint32(reader: &mut BitReader<'_>) -> Result<u32> {
	let mut out = 0u32;
	for byte_index in 0..5 {
		let byte = reader.read_bits(8)?;
		out |= (byte & 0x7f) << (7 * byte_index);
		if byte & 0x80 == 0 {
			break;
		}
	}
	Ok(out)
}

pub(crate) fn encode_zigzag32(value: i32) -> u32 {
	((value << 1) ^ (value >> 31)) as u32
}

pub(crate) fn decode_zigzag32(raw: u32) -> i32 {
	((raw >> 1) as i32) ^ -((raw & 1) as i32)
}

pub(crate) fn read_zigzag32(reader: &mut BitReader<'_>) -> Result<i32> {
	Ok(decode_zigzag32(read_varint32(reader)?))
}

fn read_varint64(reader: &mut BitReader<'_>) -> Result<u64> {
	let mut out = 0u64;
	for byte_index in 0..10u32 {
		let byte = reader.read_bits(8)?;
		if byte < 0x80 {
			if byte_index == 9 && byte > 1 {
				bail!("varint64 longer than 10 bytes");
			}
			return Ok(out | (u64::from(byte) << (7 * byte_index)));
		}
		out |= u64::from(byte & 0x7f) << (7 * byte_index);
	}
	bail!("varint64 longer than 10 bytes")
}

fn read_f32(reader: &mut BitReader<'_>) -> Result<f32> {
	Ok(f32::from_bits(reader.read_bits(32)?))
}

fn read_bit_coord(reader: &mut BitReader<'_>) -> Result<f32> {
	let has_int = reader.read_bit()?;
	let has_frac = reader.read_bit()?;
	if !has_int && !has_frac {
		return Ok(0.0);
	}
	let is_negative = reader.read_bit()?;
	let int_part = if has_int {
		reader.read_bits(COORD_INT_BITS)? + 1
	} else {
		0
	};
	let frac_part = if has_frac {
		reader.read_bits(COORD_FRAC_BITS)?
	} else {
		0
	};
	let magnitude = (f64::from(int_part) + f64::from(frac_part) * COORD_FRAC_SCALE) as f32;
	Ok(if is_negative { -magnitude } else { magnitude })
}

fn skip_bit_coord(reader: &mut BitReader<'_>) -> Result<()> {
	let has_int = reader.read_bit()?;
	let has_frac = reader.read_bit()?;
	if has_int || has_frac {
		let bits =
			1 + if has_int { COORD_INT_BITS as usize } else { 0 } + if has_frac { COORD_FRAC_BITS as usize } else { 0 };
		reader.skip(bits)?;
	}
	Ok(())
}

fn read_normal_component(reader: &mut BitReader<'_>) -> Result<f32> {
	let is_negative = reader.read_bit()?;
	let raw = reader.read_bits(NORMAL_FRAC_BITS)?;
	let magnitude = (f64::from(raw) / NORMAL_DENOMINATOR) as f32;
	Ok(if is_negative { -magnitude } else { magnitude })
}

fn read_cstring(reader: &mut BitReader<'_>) -> Result<String> {
	let mut bytes = Vec::new();
	loop {
		match reader.read_bits(8)? as u8 {
			0 => return Ok(String::from_utf8_lossy(&bytes).into_owned()),
			byte => bytes.push(byte),
		}
	}
}

fn skip_cstring(reader: &mut BitReader<'_>) -> Result<()> {
	loop {
		if reader.read_bits(8)? == 0 {
			return Ok(());
		}
	}
}

impl Decoder {
	pub fn decode(self, reader: &mut BitReader<'_>, qf_table: &[QuantizedFloat]) -> Result<Value> {
		Ok(match self {
			Self::Boolean | Self::Component => Value::Bool(reader.read_bit()?),
			Self::Signed => Value::I32(read_zigzag32(reader)?),
			Self::Unsigned => Value::U32(read_varint32(reader)?),
			Self::Unsigned64 => Value::U64(read_varint64(reader)?),
			Self::Fixed64 => Value::U64(reader.read_u64(64)?),
			Self::Ammo => Value::U32(read_varint32(reader)?.saturating_sub(1)),
			Self::Noscale => Value::F32(read_f32(reader)?),
			Self::FloatCoord => Value::F32(read_bit_coord(reader)?),
			Self::FloatSimulationTime => Value::F32(read_varint32(reader)? as f32 * (1.0 / 30.0)),
			Self::QuantizedFloat(index) => {
				let spec = qf_table
					.get(usize::from(index))
					.with_context(|| format!("missing quantized float {index}"))?;
				Value::F32(spec.decode(reader)?)
			}
			Self::VectorNoscale => Value::Vec3([read_f32(reader)?, read_f32(reader)?, read_f32(reader)?]),
			Self::VectorFloatCoord => Value::Vec3([
				read_bit_coord(reader)?,
				read_bit_coord(reader)?,
				read_bit_coord(reader)?,
			]),
			Self::VectorNormal => {
				let has_x = reader.read_bit()?;
				let has_y = reader.read_bit()?;
				let x = if has_x { read_normal_component(reader)? } else { 0.0 };
				let y = if has_y { read_normal_component(reader)? } else { 0.0 };
				let negative_z = reader.read_bit()?;
				let xy_sq = x * x + y * y;
				let mut z = if xy_sq < 1.0 { (1.0 - xy_sq).sqrt() } else { 0.0 };
				if negative_z {
					z = -z;
				}
				Value::Vec3([x, y, z])
			}
			Self::QAngle3(bits) => {
				let width = u32::from(bits);
				let x = f32::from_bits(reader.read_bits(width)?);
				let y = f32::from_bits(reader.read_bits(width)?);
				let z = f32::from_bits(reader.read_bits(width)?);
				Value::Vec3([x, y, z])
			}
			Self::QAnglePitchYaw => {
				let scale = 4_294_967_296.0f32;
				Value::Vec3([
					read_f32(reader)? / scale,
					read_f32(reader)? / scale,
					read_f32(reader)? / scale,
				])
			}
			Self::QAngleVar => {
				let present = [reader.read_bit()?, reader.read_bit()?, reader.read_bit()?];
				let mut angles = [0.0f32; 3];
				for (slot, has_axis) in angles.iter_mut().zip(present) {
					if has_axis {
						*slot = read_bit_coord(reader)?;
					}
				}
				Value::Vec3(angles)
			}
			Self::QAnglePrecise => {
				let present = [reader.read_bit()?, reader.read_bit()?, reader.read_bit()?];
				let mut angles = [0.0f32; 3];
				for (slot, has_axis) in angles.iter_mut().zip(present) {
					if has_axis {
						*slot = reader.read_bits(PRECISE_ANGLE_BITS)? as f32 * 360.0 / PRECISE_ANGLE_DIVISOR - 180.0;
					}
				}
				Value::Vec3(angles)
			}
			Self::GameModeRules => {
				let present = reader.read_bit()?;
				reader.read_ubitvar()?;
				Value::Bool(present)
			}
			Self::String => Value::String(read_cstring(reader)?),
			Self::BinaryBlock => {
				let len = read_varint32(reader)? as usize;
				let bytes = reader.read_bytes(len)?;
				Value::String(String::from_utf8_lossy(&bytes).into_owned())
			}
		})
	}

	pub fn skip(self, reader: &mut BitReader<'_>, qf_table: &[QuantizedFloat]) -> Result<()> {
		match self {
			Self::Boolean | Self::Component => reader.skip(1),
			Self::Signed | Self::Unsigned | Self::Ammo | Self::FloatSimulationTime => read_varint32(reader).map(drop),
			Self::Unsigned64 => read_varint64(reader).map(drop),
			Self::Fixed64 => reader.skip(64),
			Self::Noscale => reader.skip(32),
			Self::FloatCoord => skip_bit_coord(reader),
			Self::QuantizedFloat(index) => qf_table
				.get(usize::from(index))
				.with_context(|| format!("missing quantized float {index}"))?
				.skip(reader),
			Self::VectorNoscale | Self::QAnglePitchYaw => reader.skip(96),
			Self::VectorFloatCoord => {
				skip_bit_coord(reader)?;
				skip_bit_coord(reader)?;
				skip_bit_coord(reader)
			}
			Self::VectorNormal => {
				let axes = usize::from(reader.read_bit()?) + usize::from(reader.read_bit()?);
				reader.skip(axes * (1 + NORMAL_FRAC_BITS as usize) + 1)
			}
			Self::QAngle3(bits) => reader.skip(3 * usize::from(bits)),
			Self::QAngleVar => {
				let axes =
					usize::from(reader.read_bit()?) + usize::from(reader.read_bit()?) + usize::from(reader.read_bit()?);
				for _ in 0..axes {
					skip_bit_coord(reader)?;
				}
				Ok(())
			}
			Self::QAnglePrecise => {
				let axes =
					usize::from(reader.read_bit()?) + usize::from(reader.read_bit()?) + usize::from(reader.read_bit()?);
				reader.skip(axes * PRECISE_ANGLE_BITS as usize)
			}
			Self::GameModeRules => {
				reader.skip(1)?;
				reader.read_ubitvar().map(drop)
			}
			Self::String => skip_cstring(reader),
			Self::BinaryBlock => {
				let len = read_varint32(reader)? as usize;
				let bits = len.checked_mul(8).context("binary block length overflow")?;
				reader.skip(bits)
			}
		}
	}
}
