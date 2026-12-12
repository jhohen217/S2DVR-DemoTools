use crate::demo::bits::{BitReader, BitWriter};
use anyhow::{Context, Result};
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

// Shared backing buffer per packet stream so splitting avoids one allocation per net message.
#[derive(Clone)]
pub struct Payload {
	buf: Arc<Vec<u8>>,
	start: u32,
	end: u32,
}

impl From<Vec<u8>> for Payload {
	fn from(bytes: Vec<u8>) -> Self {
		let end = u32::try_from(bytes.len()).expect("net message exceeds 4 GiB");
		Self {
			buf: Arc::new(bytes),
			start: 0,
			end,
		}
	}
}

impl Deref for Payload {
	type Target = [u8];

	fn deref(&self) -> &[u8] {
		&self.buf[self.start as usize..self.end as usize]
	}
}

impl PartialEq for Payload {
	fn eq(&self, other: &Self) -> bool {
		**self == **other
	}
}

impl Eq for Payload {}

impl fmt::Debug for Payload {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		(**self).fmt(f)
	}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetMessage {
	pub msg_type: u32,
	pub payload: Payload,
}

impl NetMessage {
	pub fn new(msg_type: u32, payload: Vec<u8>) -> Self {
		Self {
			msg_type,
			payload: payload.into(),
		}
	}
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stream {
	pub messages: Vec<NetMessage>,
	// Trailing bits (< 8) after the last message; Source 2 does not zero-clear them.
	pub pad_bits: u32,
	pub pad_len: u32,
}

pub fn split(data: &[u8]) -> Result<Stream> {
	let mut reader = BitReader::new(data);
	let mut buf = Vec::with_capacity(data.len());
	let mut spans = Vec::new();

	while reader.bits_left() >= 8 {
		let at = reader.position();
		let msg_type = reader
			.read_ubitvar()
			.with_context(|| format!("message type at bit {at}"))?;
		let size = reader
			.read_varint32()
			.with_context(|| format!("message {msg_type} size at bit {at}"))?;
		let start = buf.len();
		reader
			.read_bytes_into(size as usize, &mut buf)
			.with_context(|| format!("message {msg_type} ({size} bytes) at bit {at}"))?;
		spans.push((msg_type, start as u32, buf.len() as u32));
	}

	let pad_len = reader.bits_left() as u32;
	let pad_bits = reader.read_bits(pad_len)?;
	let buf = Arc::new(buf);
	let messages = spans
		.into_iter()
		.map(|(msg_type, start, end)| NetMessage {
			msg_type,
			payload: Payload {
				buf: Arc::clone(&buf),
				start,
				end,
			},
		})
		.collect();

	Ok(Stream {
		messages,
		pad_bits,
		pad_len,
	})
}

pub fn join(stream: &Stream) -> Vec<u8> {
	let capacity = stream.messages.iter().map(|m| m.payload.len() + 6).sum();
	let mut writer = BitWriter::with_capacity(capacity);
	for msg in &stream.messages {
		writer.write_ubitvar(msg.msg_type);
		writer.write_varint32(msg.payload.len() as u32);
		writer.write_bytes(&msg.payload);
	}

	// Preserve recorded padding bits only when they still terminate on a byte boundary.
	if (writer.bits_written() + stream.pad_len as usize).is_multiple_of(8) {
		writer.write_bits(stream.pad_bits, stream.pad_len);
	}
	writer.finish()
}
