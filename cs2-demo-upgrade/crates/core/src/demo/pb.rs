use anyhow::{Context, Result, bail, ensure};

pub const VARINT: u8 = 0;
pub const FIXED64: u8 = 1;
pub const LEN: u8 = 2;
pub const FIXED32: u8 = 5;

pub fn read_varint(bytes: &[u8], pos: &mut usize) -> Option<u64> {
	let mut value = 0u64;
	for shift in (0..64).step_by(7) {
		let byte = *bytes.get(*pos)?;
		*pos += 1;
		value |= u64::from(byte & 0x7f) << shift;
		if byte & 0x80 == 0 {
			return Some(value);
		}
	}
	None
}

pub fn write_varint(out: &mut Vec<u8>, mut value: u64) {
	while value >= 0x80 {
		out.push(value as u8 | 0x80);
		value >>= 7;
	}
	out.push(value as u8);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value<'a> {
	Varint(u64),
	Fixed64(u64),
	Len(&'a [u8]),
	Fixed32(u32),
}

impl Value<'_> {
	pub fn wire(&self) -> u8 {
		match self {
			Self::Varint(_) => VARINT,
			Self::Fixed64(_) => FIXED64,
			Self::Len(_) => LEN,
			Self::Fixed32(_) => FIXED32,
		}
	}

	fn write(&self, out: &mut Vec<u8>) {
		match *self {
			Self::Varint(v) => write_varint(out, v),
			Self::Fixed64(v) => out.extend_from_slice(&v.to_le_bytes()),
			Self::Len(b) => {
				write_varint(out, b.len() as u64);
				out.extend_from_slice(b);
			}
			Self::Fixed32(v) => out.extend_from_slice(&v.to_le_bytes()),
		}
	}
}

#[derive(Clone, Copy, Debug)]
pub struct Field<'a> {
	pub number: u32,
	pub value: Value<'a>,
	pub raw: &'a [u8],
}

impl<'a> Field<'a> {
	pub fn varint(&self) -> Option<u64> {
		match self.value {
			Value::Varint(v) => Some(v),
			_ => None,
		}
	}

	pub fn bytes(&self) -> Option<&'a [u8]> {
		match self.value {
			Value::Len(b) => Some(b),
			_ => None,
		}
	}

	pub fn fixed32(&self) -> Option<u32> {
		match self.value {
			Value::Fixed32(v) => Some(v),
			_ => None,
		}
	}
}

pub fn fields(bytes: &[u8]) -> Fields<'_> {
	Fields { bytes, pos: 0 }
}

pub struct Fields<'a> {
	bytes: &'a [u8],
	pos: usize,
}

impl<'a> Fields<'a> {
	fn next_field(&mut self) -> Result<Field<'a>> {
		let start = self.pos;
		let key = read_varint(self.bytes, &mut self.pos).context("truncated protobuf tag")?;
		let number = u32::try_from(key >> 3).context("protobuf field number out of range")?;
		ensure!(number != 0, "protobuf field number 0 is invalid");

		let take_slice = |pos: &mut usize, n: usize| -> Result<&'a [u8]> {
			ensure!(self.bytes.len() - *pos >= n, "truncated field {number}");
			let end = *pos + n;
			let slice = &self.bytes[*pos..end];
			*pos = end;
			Ok(slice)
		};

		let value = match (key & 7) as u8 {
			VARINT => Value::Varint(read_varint(self.bytes, &mut self.pos).context("truncated varint")?),
			FIXED64 => Value::Fixed64(u64::from_le_bytes(take_slice(&mut self.pos, 8)?.try_into().unwrap())),
			LEN => {
				let len = read_varint(self.bytes, &mut self.pos).context("truncated length")?;
				let len = usize::try_from(len).context("length-delimited field exceeds address space")?;
				Value::Len(take_slice(&mut self.pos, len)?)
			}
			FIXED32 => Value::Fixed32(u32::from_le_bytes(take_slice(&mut self.pos, 4)?.try_into().unwrap())),
			wire => bail!("unsupported wire type {wire} for field {number}"),
		};

		Ok(Field {
			number,
			value,
			raw: &self.bytes[start..self.pos],
		})
	}
}

impl<'a> Iterator for Fields<'a> {
	type Item = Result<Field<'a>>;

	fn next(&mut self) -> Option<Self::Item> {
		if self.pos >= self.bytes.len() {
			return None;
		}
		let item = self.next_field();
		if item.is_err() {
			self.pos = self.bytes.len();
		}
		Some(item)
	}
}

// Protobuf last-one-wins rule for non-repeated fields.
fn last_field(bytes: &[u8], number: u32) -> Result<Option<Field<'_>>> {
	let mut found = None;
	for field in fields(bytes) {
		let field = field?;
		if field.number == number {
			found = Some(field);
		}
	}
	Ok(found)
}

pub fn get_varint(bytes: &[u8], number: u32) -> Result<Option<u64>> {
	Ok(last_field(bytes, number)?.and_then(|f| f.varint()))
}

pub fn get_fixed32(bytes: &[u8], number: u32) -> Result<Option<u32>> {
	Ok(last_field(bytes, number)?.and_then(|f| f.fixed32()))
}

pub fn get_bytes(bytes: &[u8], number: u32) -> Result<Option<&[u8]>> {
	Ok(last_field(bytes, number)?.and_then(|f| f.bytes()))
}

pub fn get_str(bytes: &[u8], number: u32) -> Result<Option<&str>> {
	get_bytes(bytes, number)?
		.map(|s| std::str::from_utf8(s).with_context(|| format!("field {number} is not UTF-8")))
		.transpose()
}

pub fn get_repeated(bytes: &[u8], number: u32) -> Result<Vec<&[u8]>> {
	let mut out = Vec::new();
	for field in fields(bytes) {
		let field = field?;
		if field.number == number {
			out.extend(field.bytes());
		}
	}
	Ok(out)
}

pub fn write_tag(out: &mut Vec<u8>, number: u32, wire: u8) {
	write_varint(out, (u64::from(number) << 3) | u64::from(wire));
}

pub fn write_field(out: &mut Vec<u8>, number: u32, value: Value<'_>) {
	write_tag(out, number, value.wire());
	value.write(out);
}

pub fn write_varint_field(out: &mut Vec<u8>, number: u32, value: u64) {
	write_field(out, number, Value::Varint(value));
}

// Protobuf stores negative int32 values sign-extended to 64-bit two's complement.
pub fn write_int32_field(out: &mut Vec<u8>, number: u32, value: i32) {
	write_varint_field(out, number, i64::from(value) as u64);
}

pub fn write_fixed64_field(out: &mut Vec<u8>, number: u32, value: u64) {
	write_field(out, number, Value::Fixed64(value));
}

pub fn write_bytes_field(out: &mut Vec<u8>, number: u32, value: &[u8]) {
	write_field(out, number, Value::Len(value));
}

#[derive(Clone, Copy, Debug)]
pub struct Edit<'a> {
	pub number: u32,
	pub value: Value<'a>,
	pub replaced: usize,
}

impl<'a> Edit<'a> {
	pub fn varint(number: u32, value: u64) -> Self {
		Self {
			number,
			value: Value::Varint(value),
			replaced: 0,
		}
	}

	pub fn bytes(number: u32, value: &'a [u8]) -> Self {
		Self {
			number,
			value: Value::Len(value),
			replaced: 0,
		}
	}
}

// Replaces matching fields in place while copying every other field raw so unknown fields survive.
pub fn set_fields(bytes: &[u8], edits: &mut [Edit<'_>]) -> Result<Vec<u8>> {
	for (i, edit) in edits.iter().enumerate() {
		ensure!(
			edits[..i].iter().all(|other| other.number != edit.number),
			"field {} is edited twice",
			edit.number
		);
	}

	let extra = edits
		.iter()
		.map(|e| match e.value {
			Value::Len(v) => v.len() + 16,
			_ => 16,
		})
		.sum::<usize>();
	let mut out = Vec::with_capacity(bytes.len() + extra);

	for edit in edits.iter_mut() {
		edit.replaced = 0;
	}

	for field in fields(bytes) {
		let field = field?;
		if let Some(edit) = edits.iter_mut().find(|e| e.number == field.number) {
			let expected_wire = edit.value.wire();
			ensure!(
				field.value.wire() == expected_wire,
				"field {} has wire type {}, expected {expected_wire}",
				field.number,
				field.value.wire()
			);
			write_field(&mut out, field.number, edit.value);
			edit.replaced += 1;
		} else {
			out.extend_from_slice(field.raw);
		}
	}

	Ok(out)
}

pub fn set_varint(bytes: &[u8], number: u32, value: u64) -> Result<(Vec<u8>, usize)> {
	let mut edit = [Edit::varint(number, value)];
	let out = set_fields(bytes, &mut edit)?;
	Ok((out, edit[0].replaced))
}

pub fn set_bytes(bytes: &[u8], number: u32, value: &[u8]) -> Result<(Vec<u8>, usize)> {
	let mut edit = [Edit::bytes(number, value)];
	let out = set_fields(bytes, &mut edit)?;
	Ok((out, edit[0].replaced))
}

pub fn int32(value: u64) -> i32 {
	value as i64 as i32
}
