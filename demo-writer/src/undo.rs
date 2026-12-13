//! Byte-exact reverse splices. Each creative edit appends one independent
//! field to the final FileInfo. Old patches are copied, never recompressed.
use crate::frame::{self, CMD_FILE_INFO, HEADER_LEN};
use crate::history;
use crate::upgrader::wire::{self, first_file_header_payload, sha256_upper};
use anyhow::{ensure, Context, Result};
use ring::digest::{Context as Digest, SHA256};
use std::borrow::Cow;
use std::io::{Seek, SeekFrom, Write};

const TAG: u32 = 51006;
const MAGIC: &[u8] = b"S2RU\x01";
const MAX_INFO: usize = 64 << 20;
const MAX_DELTA: usize = 128 << 20;
const HASH: usize = 32;
pub(crate) const MAX_STEPS: usize = 256;

fn take<'a>(data: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (part, rest) = data.split_at_checked(n).context("truncated undo data")?;
    *data = rest;
    Ok(part)
}

fn number(data: &mut &[u8]) -> Result<usize> {
    let mut pos = 0;
    let n = frame::read_varint(data, &mut pos)?;
    *data = &data[pos..];
    Ok(n as usize)
}

fn next<'a>(data: &mut &'a [u8]) -> Result<(u32, u32, &'a [u8])> {
    let cmd = number(data)? as u32;
    let tick = number(data)? as u32;
    let n = number(data)?;
    Ok((cmd, tick, take(data, n)?))
}

fn info_offset(data: &[u8]) -> Result<usize> {
    ensure!(
        data.len() >= HEADER_LEN && &data[..8] == frame::MAGIC,
        "invalid demo"
    );
    let at = u32::from_le_bytes(data[8..12].try_into()?) as usize;
    ensure!(at >= HEADER_LEN, "undo requires a final DEM_FileInfo");
    Ok(at)
}

// Input to the reverse program is the edited file up to FileInfo, then its
// decoded payload without the newest patch. Commands consume it monotonically.
// Format per splice: unchanged length, edited length to skip, original length,
// original bytes. A common suffix (including any older patches) stays implicit.
#[derive(Default)]
struct Delta {
    bytes: Vec<u8>,
    same: usize,
}

impl Delta {
    fn pair(&mut self, old: &[u8], new: &[u8]) -> Result<()> {
        if old == new {
            self.same += old.len();
            return Ok(());
        }
        let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let old = &old[start..];
        let new = &new[start..];
        let end = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        for value in [self.same + start, new.len() - end, old.len() - end] {
            frame::write_varint(&mut self.bytes, value.try_into()?);
        }
        ensure!(
            self.bytes.len() + old.len() - end <= MAX_DELTA,
            "undo delta exceeds 128 MiB"
        );
        self.bytes.extend_from_slice(&old[..old.len() - end]);
        self.same = end;
        Ok(())
    }
}

// All three output paths (contiguous, chunked and streamed) use this builder.
// A chunk always contains whole frames, and only the trailer needs replacing.
fn trailer<'a>(
    source: &[u8],
    header: &[u8],
    chunks: impl IntoIterator<Item = &'a [u8]>,
) -> Result<(usize, Vec<u8>)> {
    let target = info_offset(header)?;
    let mut old = source.get(HEADER_LEN..).context("truncated original")?;
    let mut delta = Delta::default();
    delta.pair(&source[..HEADER_LEN], header)?;
    let mut hash = Digest::new(&SHA256);
    hash.update(header);
    let mut pos = HEADER_LEN;
    let mut info = None;
    for mut chunk in chunks {
        let start = chunk;
        let mut body_len = chunk.len();
        while !chunk.is_empty() {
            ensure!(info.is_none(), "FileInfo must be the final frame");
            let full = chunk;
            let (cmd, tick, payload) = next(&mut chunk)?;
            let size = full.len() - chunk.len();
            if cmd & !64 == CMD_FILE_INFO {
                ensure!(
                    pos == target && chunk.is_empty(),
                    "invalid FileInfo pointer"
                );
                body_len -= size;
                let data = if cmd & 64 == 0 {
                    Cow::Borrowed(payload)
                } else {
                    ensure!(
                        snap::raw::decompress_len(payload)? <= MAX_INFO,
                        "oversized FileInfo"
                    );
                    Cow::Owned(snap::raw::Decoder::new().decompress_vec(payload)?)
                };
                info = Some((tick, data));
                continue;
            }
            pos += size;
            // Re-align at the next tick if the edit inserted or dropped frames.
            loop {
                let mut rest = old;
                let (prev_cmd, prev_tick, _) = next(&mut rest)?;
                let prev = &old[..old.len() - rest.len()];
                if prev_cmd & !64 == CMD_FILE_INFO || (prev_tick as i32) > tick as i32 {
                    delta.pair(&[], &full[..size])?;
                    break;
                }
                old = rest;
                if (prev_tick as i32) < tick as i32 {
                    delta.pair(prev, &[])?;
                    continue;
                }
                delta.pair(prev, &full[..size])?;
                break;
            }
        }
        hash.update(&start[..body_len]);
    }
    let (tick, mut data) = info.context("missing final DEM_FileInfo")?;
    ensure!(data.len() <= MAX_INFO, "oversized FileInfo");
    delta.pair(old, &data)?;
    let mut patch = MAGIC.to_vec();
    patch.extend(zstd::bulk::compress(&delta.bytes, 3)?);
    patch.extend([0; HASH]);
    data.to_mut().extend(wire::pb_pack_bytes(TAG, &patch));
    ensure!(
        data.len() <= MAX_INFO && target + data.len() + 15 <= u32::MAX as usize,
        "undo stack exceeds demo limits"
    );
    let mut tail = frame::frame_header(CMD_FILE_INFO, false, tick, data.len() as u32);
    tail.extend_from_slice(&data);
    let end = tail.len() - HASH;
    hash.update(&tail[..end]);
    tail[end..].copy_from_slice(hash.finish().as_ref());
    Ok((target, tail))
}

pub(crate) fn attach(source: &[u8], demo: &mut Vec<u8>) -> Result<()> {
    let (offset, tail) = trailer(source, &demo[..HEADER_LEN], [&demo[HEADER_LEN..]])?;
    demo.truncate(offset);
    demo.extend(tail);
    Ok(())
}

pub(crate) fn attach_chunks(source: &[u8], demo: &mut crate::Stage6ChunkedOutput) -> Result<()> {
    let (offset, tail) = trailer(source, &demo.header, demo.chunks.iter().map(Vec::as_slice))?;
    let last = demo
        .chunks
        .iter_mut()
        .rfind(|c| !c.is_empty())
        .context("missing trailer")?;
    last.truncate(
        last.len()
            .checked_sub(demo.total_len - offset)
            .context("split trailer")?,
    );
    demo.total_len = offset + tail.len();
    last.extend(tail);
    Ok(())
}

pub(crate) fn attach_file(source: &[u8], file: &mut std::fs::File) -> Result<u64> {
    // Private, unpublished temporary output. Drop its read mapping before writing.
    let (offset, tail) = {
        let bytes = unsafe { memmap2::Mmap::map(&*file)? };
        let (header, frames) = bytes
            .split_at_checked(HEADER_LEN)
            .context("truncated edited file")?;
        trailer(source, header, [frames])?
    };
    file.seek(SeekFrom::Start(offset as u64))?;
    file.write_all(&tail)?;
    let len = (offset + tail.len()) as u64;
    file.set_len(len)?;
    Ok(len)
}

/// Remove only our recovery fields. Preserve unknown FileInfo fields and the
/// visible operation log so a shared synthetic edit remains labelled as such.
pub fn finalize(data: &[u8]) -> Result<(Vec<u8>, serde_json::Value)> {
    let at = info_offset(data)?;
    let mut tail = data.get(at..).context("bad FileInfo offset")?;
    let (cmd, tick, payload) = next(&mut tail)?;
    ensure!(
        cmd == CMD_FILE_INFO && tail.is_empty() && payload.len() <= MAX_INFO,
        "missing undo trailer"
    );
    let mut clean = Vec::new();
    let mut removed = 0;
    wire::for_each_pb_field(payload, |field| {
        if crate::stack::is_recipe(field) {
            return Ok(());
        }
        if field.number == TAG
            && matches!(field.value, wire::PbValue::Bytes(v) if v.starts_with(MAGIC))
        {
            removed += 1;
        } else {
            clean.extend_from_slice(field.raw);
        }
        Ok(())
    })?;
    ensure!(removed > 0, "no embedded undo data to remove");
    let mut out = data[..at].to_vec();
    out.extend(frame::frame_header(
        CMD_FILE_INFO,
        false,
        tick,
        clean.len() as u32,
    ));
    out.extend(clean);
    let report = serde_json::json!({"removed_patches":removed});
    Ok((
        history::record(data, out, "finalize", report.clone())?,
        report,
    ))
}

// Reconstruct using two borrowed ranges instead of copying a whole match
// just to remove the outer FileInfo envelope.
pub(crate) fn restore(data: &[u8], expected: &str) -> Result<Vec<u8>> {
    let at = info_offset(data)?;
    let mut tail = data.get(at..).context("bad FileInfo offset")?;
    let (cmd, _, payload) = next(&mut tail)?;
    ensure!(
        cmd == CMD_FILE_INFO && tail.is_empty() && payload.len() <= MAX_INFO,
        "missing undo trailer"
    );
    let mut last = None;
    wire::for_each_pb_field(payload, |field| {
        last = Some(field);
        Ok(())
    })?;
    let field = last
        .filter(|f| f.number == TAG)
        .context("missing reverse patch")?;
    let wire::PbValue::Bytes(value) = field.value else {
        anyhow::bail!("invalid undo field")
    };
    let raw = value.strip_prefix(MAGIC).context("unknown undo format")?;
    ensure!(raw.len() > HASH, "truncated reverse patch");
    let (compressed, digest) = raw.split_at(raw.len() - HASH);
    ensure!(
        ring::digest::digest(&SHA256, &data[..data.len() - HASH]).as_ref() == digest,
        "edited demo or reverse patch has changed"
    );
    let size = zstd::zstd_safe::get_frame_content_size(compressed)
        .ok()
        .flatten()
        .context("missing undo size")?;
    ensure!(size <= MAX_DELTA as u64, "oversized reverse patch");
    let instructions = zstd::bulk::decompress(compressed, size as usize)?;
    let mut patch = &instructions[..];
    let mut body = &data[..at];
    let mut info = &payload[..payload.len() - field.raw.len()];
    let mut result = Vec::with_capacity(at);
    while !patch.is_empty() {
        let keep = number(&mut patch)?;
        let skip = number(&mut patch)?;
        let literal = number(&mut patch)?;
        ensure!(skip != 0 || literal != 0, "empty undo instruction");
        for (len, copy) in [(keep, true), (skip, false)] {
            let n = body.len().min(len);
            let left = take(&mut body, n)?;
            let right = take(&mut info, len - n)?;
            if copy {
                result.extend_from_slice(left);
                result.extend_from_slice(right);
            }
        }
        result.extend_from_slice(take(&mut patch, literal)?);
    }
    result.extend_from_slice(body);
    result.extend_from_slice(info);
    ensure!(
        sha256_upper(&result) == expected,
        "restored SHA-256 does not match input history"
    );
    first_file_header_payload(&result)?;
    Ok(result)
}

pub fn undo(data: &[u8], all: bool) -> Result<(Vec<u8>, serde_json::Value)> {
    let log = history::read(&first_file_header_payload(data)?)?.context("no recorded edits")?;
    let count = if all {
        log.stack_len()
    } else {
        log.stack()
            .iter()
            .rev()
            .position(|e| e.disabled_at.is_none())
            .map_or(0, |i| i + 1)
    };
    ensure!(
        count > 0,
        "no reversible edits after the last processing step or legacy edit"
    );
    ensure!(count <= MAX_STEPS, "too many undo steps");
    let mut current = Cow::Borrowed(data);
    let mut undone = Vec::with_capacity(count);
    for step in log.edits.iter().rev().take(count) {
        current = Cow::Owned(restore(&current, &step.input_sha256)?);
        if step.disabled_at.is_none() {
            undone.push(&step.operation);
        }
    }
    let sha = &log.edits[log.edits.len() - count].input_sha256;
    Ok((
        current.into_owned(),
        serde_json::json!({"undone":undone,"sha256":sha,"remaining":log.undo_steps()-undone.len()}),
    ))
}
