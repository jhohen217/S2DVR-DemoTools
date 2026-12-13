use crate::demo::bits::{BitReader, BitWriter};
use anyhow::{Context, Result, bail, ensure};
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Manifest {
	files: Vec<String>,
	pad: u32,
	pad_bits: u32,
}

fn unwrap(stored: &[u8]) -> Result<(bool, Vec<u8>)> {
	let mut reader = BitReader::new(stored);
	let compressed = reader.read_bit()?;
	let len = reader.read_bits(24)? as usize;
	let data = reader
		.read_bytes(len)
		.context("manifest shorter than declared length")?;
	Ok((compressed, if compressed { lzss_decompress(&data)? } else { data }))
}

fn wrap(data: &[u8]) -> Vec<u8> {
	let mut writer = BitWriter::with_capacity(data.len() + 4);
	writer.write_bit(false);
	writer.write_bits(data.len() as u32, 24);
	writer.write_bytes(data);
	writer.finish()
}

fn lzss_decompress(data: &[u8]) -> Result<Vec<u8>> {
	ensure!(data.len() >= 8 && &data[..4] == b"LZSS", "not LZSS data");
	let size = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
	// Cap pre-allocation to max possible LZSS expansion so a corrupt size header cannot OOM.
	let mut out = Vec::with_capacity(size.min(data.len().saturating_mul(8)));
	let mut pos = 8;
	loop {
		let cmd = *data.get(pos).context("LZSS stream ends without terminator")?;
		pos += 1;
		for bit in 0..8 {
			if cmd & (1 << bit) == 0 {
				ensure!(out.len() < size, "LZSS output exceeds declared size {size}");
				out.push(*data.get(pos).context("LZSS literal past end")?);
				pos += 1;
				continue;
			}
			let pair = data.get(pos..pos + 2).context("LZSS reference past end")?;
			pos += 2;
			let distance = (usize::from(pair[0]) << 4) | usize::from(pair[1] >> 4);
			let count = usize::from(pair[1] & 0x0f) + 1;
			if count == 1 {
				ensure!(
					out.len() == size,
					"LZSS produced {} bytes, header declares {size}",
					out.len()
				);
				return Ok(out);
			}
			ensure!(distance < out.len(), "LZSS reference before start");
			ensure!(
				out.len().saturating_add(count) <= size,
				"LZSS output exceeds declared size {size}"
			);
			let from = out.len() - distance - 1;
			for i in 0..count {
				out.push(out[from + i]);
			}
		}
	}
}

fn index_width(count: usize) -> u32 {
	(usize::BITS - count.saturating_sub(1).leading_zeros()).max(1)
}

fn read_cstr(data: &[u8], pos: &mut usize) -> Result<String> {
	let end = data[*pos..]
		.iter()
		.position(|&b| b == 0)
		.context("unterminated manifest string")?
		+ *pos;
	let s = String::from_utf8(data[*pos..end].to_vec())?;
	*pos = end + 1;
	Ok(s)
}

impl Manifest {
	fn parse(data: &[u8]) -> Result<Self> {
		ensure!(data.len() >= 6, "manifest too short");
		let read_u16 = |offset: usize| usize::from(u16::from_le_bytes([data[offset], data[offset + 1]]));
		let (ext_count, dir_count, file_count) = (read_u16(0), read_u16(2), read_u16(4));
		let mut pos = 6;
		let exts = (0..ext_count)
			.map(|_| read_cstr(data, &mut pos))
			.collect::<Result<Vec<_>>>()?;
		let dirs = (0..dir_count)
			.map(|_| read_cstr(data, &mut pos))
			.collect::<Result<Vec<_>>>()?;

		let mut reader = BitReader::new(&data[pos..]);
		let mut files = Vec::with_capacity(file_count);
		for _ in 0..file_count {
			let dir = dirs
				.get(reader.read_bits(index_width(dir_count))? as usize)
				.context("manifest directory index out of range")?;
			let mut name = Vec::new();
			loop {
				match reader.read_bits(8)? as u8 {
					0 => break,
					byte => name.push(byte),
				}
			}
			let ext = exts
				.get(reader.read_bits(index_width(ext_count))? as usize)
				.context("manifest extension index out of range")?;
			files.push(format!("{dir}{}.{ext}", String::from_utf8(name)?));
		}
		let pad_bits = reader.bits_left() as u32;
		ensure!(pad_bits < 8, "{pad_bits} bits left after manifest");
		let pad = reader.read_bits(pad_bits)?;
		Ok(Self { files, pad, pad_bits })
	}

	fn encode(&self) -> Result<Vec<u8>> {
		fn intern<'a>(list: &mut Vec<&'a str>, value: &'a str) -> usize {
			list.iter().position(|x| *x == value).unwrap_or_else(|| {
				list.push(value);
				list.len() - 1
			})
		}

		let (mut exts, mut dirs) = (Vec::new(), Vec::new());
		let mut entries = Vec::with_capacity(self.files.len());
		for file in &self.files {
			let (dir, rest) = file
				.rsplit_once('/')
				.with_context(|| format!("manifest path {file:?} has no directory"))?;
			let (name, ext) = rest
				.rsplit_once('.')
				.with_context(|| format!("manifest path {file:?} has no extension"))?;
			let ext_idx = intern(&mut exts, ext);
			let dir_idx = intern(&mut dirs, dir);
			entries.push((dir_idx, name, ext_idx));
		}

		let max = usize::from(u16::MAX);
		if exts.len() > max || dirs.len() > max || entries.len() > max {
			bail!("manifest exceeds u16 table bounds");
		}

		let mut out = Vec::new();
		for count in [exts.len(), dirs.len(), entries.len()] {
			out.extend_from_slice(&(count as u16).to_le_bytes());
		}
		for s in exts.iter().chain(&dirs) {
			out.extend_from_slice(s.as_bytes());
			out.push(0);
		}

		let mut writer = BitWriter::new();
		let dir_bits = index_width(dirs.len());
		let ext_bits = index_width(exts.len());
		for (dir_idx, name, ext_idx) in entries {
			writer.write_bits(dir_idx as u32, dir_bits);
			writer.write_bytes(b"/");
			writer.write_bytes(name.as_bytes());
			writer.write_bits(0, 8);
			writer.write_bits(ext_idx as u32, ext_bits);
		}
		if !writer.bits_written().is_multiple_of(8) {
			let pad = 8 - (writer.bits_written() % 8) as u32;
			writer.write_bits(if pad == self.pad_bits { self.pad } else { 0 }, pad);
		}
		out.extend_from_slice(&writer.finish());
		Ok(out)
	}
}

pub(crate) enum Edit {
	Keep,
	Rename(String),
	Drop,
}

pub(crate) fn rewrite(stored: &[u8], edit: impl Fn(&str) -> Edit) -> Result<Option<(Vec<u8>, usize)>> {
	let (_, raw) = unwrap(stored)?;
	let manifest = Manifest::parse(&raw)?;
	ensure!(
		manifest.encode()? == raw,
		"manifest failed decode/encode round-trip before edit"
	);
	rewrite_files(manifest, edit)
}

// Earlier converters retained unused directories and used a different string
// table order. Compare the decoded path lists instead of their index layout.
pub(crate) fn repair_paths(
	stored: &[u8],
	paths: &std::collections::BTreeMap<String, String>,
) -> Result<Option<(Vec<u8>, usize)>> {
	let (_, raw) = unwrap(stored)?;
	let manifest = Manifest::parse(&raw)?;
	rewrite_files(manifest, |path| {
		paths.get(path).map_or(Edit::Keep, |new| Edit::Rename(new.clone()))
	})
}

fn rewrite_files(mut manifest: Manifest, edit: impl Fn(&str) -> Edit) -> Result<Option<(Vec<u8>, usize)>> {
	let mut changed = 0usize;
	let mut seen = HashSet::with_capacity(manifest.files.len());
	let mut files = Vec::with_capacity(manifest.files.len());
	for path in manifest.files.drain(..) {
		let next = match edit(&path) {
			Edit::Keep => path,
			Edit::Rename(renamed) => {
				changed += 1;
				renamed
			}
			Edit::Drop => {
				changed += 1;
				continue;
			}
		};
		if seen.insert(next.clone()) {
			files.push(next);
		}
	}
	if changed == 0 {
		return Ok(None);
	}
	manifest.files = files;
	let encoded = manifest.encode()?;
	ensure!(
		Manifest::parse(&encoded)?.files == manifest.files,
		"manifest path readback mismatch"
	);
	Ok(Some((wrap(&encoded), changed)))
}

pub(crate) fn list_files(stored: &[u8]) -> Result<Vec<String>> {
	let (_, raw) = unwrap(stored)?;
	Ok(Manifest::parse(&raw)?.files)
}

pub(crate) fn append_missing(stored: &[u8], additions: &[String]) -> Result<(Vec<u8>, u64)> {
	let (_, raw) = unwrap(stored)?;
	let mut manifest = Manifest::parse(&raw)?;
	let present: HashSet<&str> = manifest.files.iter().map(String::as_str).collect();
	let missing: Vec<String> = additions
		.iter()
		.filter(|entry| !present.contains(entry.as_str()))
		.cloned()
		.collect();
	let added = missing.len() as u64;
	manifest.files.extend(missing);
	Ok((wrap(&manifest.encode()?), added))
}

#[test]
fn repair_accepts_unused_directories_and_preserves_other_files() -> Result<()> {
	let mut raw = Manifest {
		files: vec!["old/a.vmdl".into(), "old/b.vmdl".into()],
		pad: 0,
		pad_bits: 0,
	}
	.encode()?;
	// With one or two directories the indices are still one bit wide.
	raw[2] = 2;
	raw.splice(
		6 + b"vmdl\0old\0".len()..6 + b"vmdl\0old\0".len(),
		b"unused\0".iter().copied(),
	);
	let stored = wrap(&raw);
	let paths = [("old/a.vmdl".to_string(), "new/a.vmdl".to_string())].into();
	let (updated, count) = repair_paths(&stored, &paths)?.unwrap();
	assert_eq!(count, 1);
	assert_eq!(list_files(&updated)?, ["new/a.vmdl", "old/b.vmdl"]);
	assert!(repair_paths(&updated, &paths)?.is_none());
	Ok(())
}
