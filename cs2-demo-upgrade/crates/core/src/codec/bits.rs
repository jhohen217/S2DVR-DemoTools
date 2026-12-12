use crate::demo::bits::{BitReader, BitWriter};

// 16 bytes (128 bits) keeps every scalar, 64-bit integer, and 96-bit vector/angle inline.
const INLINE_BYTES: usize = 16;

#[derive(Clone, PartialEq, Eq, Hash)]
enum Storage {
	Inline([u8; INLINE_BYTES]),
	Heap(Box<[u8]>),
}

// Raw LSB-first field bitstream slice; trailing bits beyond `bit_len` in the last byte are zero.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Bits {
	bit_len: u32,
	storage: Storage,
}

impl Bits {
	pub fn bit(value: bool) -> Self {
		let mut buf = [0u8; INLINE_BYTES];
		buf[0] = u8::from(value);
		Self {
			bit_len: 1,
			storage: Storage::Inline(buf),
		}
	}

	pub fn byte(value: u8) -> Self {
		let mut buf = [0u8; INLINE_BYTES];
		buf[0] = value;
		Self {
			bit_len: 8,
			storage: Storage::Inline(buf),
		}
	}

	pub fn zigzag(value: i32) -> Self {
		Self::varint(u64::from(crate::codec::decoder::encode_zigzag32(value)))
	}

	pub fn varint(mut value: u64) -> Self {
		let mut buf = [0u8; INLINE_BYTES];
		let mut len = 0;
		while value >= 0x80 {
			buf[len] = (value as u8 & 0x7f) | 0x80;
			value >>= 7;
			len += 1;
		}
		buf[len] = value as u8;
		Self {
			bit_len: ((len + 1) * 8) as u32,
			storage: Storage::Inline(buf),
		}
	}

	pub fn f32(value: f32) -> Self {
		let mut buf = [0u8; INLINE_BYTES];
		buf[..4].copy_from_slice(&value.to_le_bytes());
		Self {
			bit_len: 32,
			storage: Storage::Inline(buf),
		}
	}

	pub fn from_bytes(bytes: &[u8], bit_len: usize) -> Self {
		Self::slice(bytes, 0, bit_len)
	}

	pub fn from_writer(writer: BitWriter) -> Self {
		let bit_len = writer.bits_written();
		let byte_len = bit_len.div_ceil(8);
		let bytes = writer.finish();
		debug_assert_eq!(bytes.len(), byte_len);
		let storage = if byte_len <= INLINE_BYTES {
			let mut buf = [0u8; INLINE_BYTES];
			buf[..byte_len].copy_from_slice(&bytes);
			Storage::Inline(buf)
		} else {
			Storage::Heap(bytes.into_boxed_slice())
		};
		Self {
			bit_len: u32::try_from(bit_len).expect("bit length exceeds u32"),
			storage,
		}
	}

	pub fn binary_block(bytes: &[u8]) -> Self {
		let len = u32::try_from(bytes.len()).expect("binary block exceeds u32");
		let mut writer = BitWriter::with_capacity(5 + bytes.len());
		writer.write_varint32(len);
		writer.write_bytes(bytes);
		Self::from_writer(writer)
	}

	#[inline]
	pub fn slice(data: &[u8], start: usize, end: usize) -> Self {
		assert!(
			start <= end && end <= data.len() * 8,
			"bit slice {start}..{end} out of bounds"
		);
		let bit_len = end - start;
		let byte_len = bit_len.div_ceil(8);
		let storage = if bit_len == 0 {
			Storage::Inline([0u8; INLINE_BYTES])
		} else if bit_len <= 56 {
			let byte = start >> 3;
			let shift = start & 7;
			let word = match data.get(byte..byte + 8) {
				Some(s) => u64::from_le_bytes(s.try_into().unwrap()),
				None => {
					let mut tmp = [0u8; 8];
					let rest = &data[byte..];
					tmp[..rest.len()].copy_from_slice(rest);
					u64::from_le_bytes(tmp)
				}
			};
			let val = (word >> shift) & ((1u64 << bit_len) - 1);
			let mut buf = [0u8; INLINE_BYTES];
			buf[..8].copy_from_slice(&val.to_le_bytes());
			Storage::Inline(buf)
		} else if byte_len <= INLINE_BYTES {
			let mut buf = [0u8; INLINE_BYTES];
			let mut reader = BitReader::new(data);
			reader.seek(start);
			let low_bits = bit_len.min(64) as u32;
			let low = reader.read_u64(low_bits).expect("bounds checked above");
			buf[..8].copy_from_slice(&low.to_le_bytes());
			if bit_len > 64 {
				let high = reader.read_u64((bit_len - 64) as u32).expect("bounds checked above");
				buf[8..16].copy_from_slice(&high.to_le_bytes());
			}
			Storage::Inline(buf)
		} else {
			let mut writer = BitWriter::with_capacity(byte_len);
			writer.copy_bits(data, start, bit_len);
			Storage::Heap(writer.finish().into_boxed_slice())
		};
		Self {
			bit_len: bit_len as u32,
			storage,
		}
	}

	pub fn len(&self) -> usize {
		self.bit_len as usize
	}

	pub fn is_empty(&self) -> bool {
		self.bit_len == 0
	}

	pub fn bytes(&self) -> &[u8] {
		let byte_len = self.len().div_ceil(8);
		match &self.storage {
			Storage::Inline(buf) => &buf[..byte_len],
			Storage::Heap(bytes) => &bytes[..byte_len],
		}
	}

	pub fn reader(&self) -> BitReader<'_> {
		BitReader::new(self.bytes())
	}

	#[inline]
	pub fn write_to(&self, writer: &mut BitWriter) {
		match &self.storage {
			Storage::Inline(buf) => {
				let low = u64::from_le_bytes(buf[..8].try_into().unwrap());
				writer.write_u64(low, self.bit_len.min(64));
				if self.bit_len > 64 {
					let high = u64::from_le_bytes(buf[8..16].try_into().unwrap());
					writer.write_u64(high, self.bit_len - 64);
				}
			}
			Storage::Heap(bytes) => writer.copy_bits(bytes, 0, self.len()),
		}
	}
}

impl std::fmt::Debug for Bits {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "Bits({}: {:02x?})", self.bit_len, self.bytes())
	}
}
