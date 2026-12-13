//! Append-only edit records. Unknown application fields are never re-encoded.
use crate::upgrader::wire::*;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const TAG: u32 = 51005;
const MAGIC: &[u8] = b"S2EH\x01";
const LIMIT: usize = 512 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct History {
    pub source_sha256: String,
    pub original_map: Value,
    pub edits: Vec<Edit>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Edit {
    #[serde(rename = "type")]
    pub operation: String,
    pub version: String,
    pub input_sha256: String,
    pub details: Value,
}

impl History {
    pub fn edited(&self) -> bool {
        self.edits.iter().any(|e| {
            !matches!(
                e.operation.as_str(),
                "trim" | "upgrade" | "repair_models" | "repair_inspects" | "map_version"
            )
        })
    }
    pub fn synthetic(&self) -> bool {
        self.edits.iter().any(|e| {
            !matches!(
                e.operation.as_str(),
                "trim"
                    | "upgrade"
                    | "repair_models"
                    | "repair_inspects"
                    | "map_version"
                    | "map_swap"
                    | "light_inject"
            )
        })
    }
    pub fn summary(&self) -> Value {
        json!({"source_sha256":self.source_sha256, "original_map":self.original_map, "edits":self.edits,
            "edited":self.edited(), "synthetic_gameplay":self.synthetic()})
    }
}

pub fn read(header: &[u8]) -> Result<Option<History>> {
    let Some(raw) = pb_opt_bytes(header, TAG)? else {
        return Ok(None);
    };
    ensure!(raw.len() <= LIMIT, "edit history exceeds 512 KiB");
    let bytes = raw
        .strip_prefix(MAGIC)
        .context("unrecognized edit history")?;
    let history: History = serde_json::from_slice(bytes).context("invalid edit history")?;
    ensure!(
        history.source_sha256.len() == 64
            && history.source_sha256.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid source digest"
    );
    Ok(Some(history))
}

pub fn append(source: &[u8], header: &[u8], operation: &str, details: Value) -> Result<Vec<u8>> {
    append_hashed(source, header, operation, details, &sha256_upper(source))
}

pub(crate) fn append_hashed(
    source: &[u8],
    header: &[u8],
    operation: &str,
    details: Value,
    sha: &str,
) -> Result<Vec<u8>> {
    let prior = read(header)?;
    let replace = prior.is_some();
    let mut history = match prior {
        Some(h) => h,
        None => History {
            source_sha256: sha.to_owned(),
            original_map: crate::maps::identity(source)?,
            edits: Vec::new(),
        },
    };
    history.edits.push(Edit {
        operation: operation.into(),
        version: include_str!("../../VERSION").trim().into(),
        input_sha256: sha.to_owned(),
        details,
    });
    let mut raw = MAGIC.to_vec();
    serde_json::to_writer(&mut raw, &history)?;
    ensure!(
        raw.len() <= LIMIT,
        "edit history exceeds 512 KiB, use a shorter edit chain"
    );
    let result = if replace {
        pb_edit_bytes(header, TAG, |_| Ok(raw.clone()))?
    } else {
        [header, &pb_pack_bytes(TAG, &raw)].concat()
    };
    ensure!(
        result.len() <= 1024 * 1024,
        "edited demo header exceeds 1 MiB"
    );
    Ok(result)
}

// Replace the one header and rebase both trailer offsets. No re-encoding of
// entity data, and no second copy of a full match when capacity permits.
pub fn record(
    source: &[u8],
    mut output: Vec<u8>,
    operation: &str,
    details: Value,
) -> Result<Vec<u8>> {
    let prior = first_file_header_payload(source)?;
    let old = first_file_header_payload(&output)?;
    ensure!(
        pb_opt_bytes(&prior, TAG)? == pb_opt_bytes(&old, TAG)?,
        "writer lost existing edit history"
    );
    let new = append(source, &old, operation, details)?;
    let frames = demo_frames(&output)?;
    let mut headers = frames.iter().filter(|f| f.kind() == 1);
    let header = headers.next().context("missing file header")?;
    ensure!(headers.next().is_none(), "multiple demo headers");
    let encoded = encode_frame(header.cmd_raw, header.tick_raw, &new)?;
    let (start, end) = (header.offset, header.offset + header.raw.len());
    let delta = encoded.len() as i64 - header.raw.len() as i64;
    for at in [8, 12] {
        let off = u32::from_le_bytes(output[at..at + 4].try_into()?);
        if off != 0 {
            ensure!(
                (off as usize) >= end && (off as usize) < output.len(),
                "invalid trailer offset"
            );
            output[at..at + 4]
                .copy_from_slice(&u32::try_from(i64::from(off) + delta)?.to_le_bytes());
        }
    }
    output.splice(start..end, encoded);
    Ok(output)
}

// Stage 6 stores whole frames in independent chunks. Only the first header's
// chunk and the two absolute pointers need updating.
pub(crate) fn record_chunks(
    source: &[u8],
    index: &crate::index::DemoIndex,
    output: &mut crate::Stage6ChunkedOutput,
    details: Value,
) -> Result<()> {
    let frame = index
        .frames
        .first()
        .filter(|f| f.cmd == crate::frame::CMD_FILE_HEADER)
        .context("expected initial file header")?;
    let payload = first_file_header_payload(source)?;
    let updated = append(source, &payload, "entity_edit", details)?;
    let chunk = output
        .chunks
        .iter_mut()
        .find(|c| !c.is_empty())
        .context("empty entity output")?;
    let mut pos = 0;
    let cmd = read_varint(chunk, &mut pos)?;
    let tick = read_varint(chunk, &mut pos)?;
    let len = usize::try_from(read_varint(chunk, &mut pos)?)?;
    let end = pos.checked_add(len).context("invalid header length")?;
    ensure!(
        end <= chunk.len() && cmd & !64 == 1 && tick == u64::from(frame.tick_raw),
        "bad entity output header"
    );
    let new = encode_frame(cmd, tick, &updated)?;
    let delta = new.len() as i64 - end as i64;
    for at in [8, 12] {
        let off = u32::from_le_bytes(output.header[at..at + 4].try_into()?);
        if off != 0 {
            output.header[at..at + 4]
                .copy_from_slice(&u32::try_from(i64::from(off) + delta)?.to_le_bytes());
        }
    }
    chunk.splice(..end, new);
    output.total_len = usize::try_from(output.total_len as i64 + delta)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn demo() -> Vec<u8> {
        let mut data = b"PBDEMS2\0".to_vec();
        data.extend([0; 8]);
        let payload = [
            pb_pack_bytes(5, b"de_train"),
            pb_pack_varint(2, 14082),
            pb_pack_bytes(51009, b"keep"),
        ]
        .concat();
        data.extend(encode_frame(65, 0, &payload).unwrap());
        data.extend(encode_frame(0, 0, &[]).unwrap());
        for (offset, cmd) in [(12, 15), (8, 2)] {
            let addr = (data.len() as u32).to_le_bytes();
            data[offset..offset + 4].copy_from_slice(&addr);
            data.extend(encode_frame(cmd, 0, &[]).unwrap());
        }
        data
    }
    #[test]
    fn edits_preserve_header_chain_and_relocate_both_pointers() -> Result<()> {
        let original = demo();
        let lit = record(
            &original,
            original.clone(),
            "light_inject",
            json!({"new_entity":7}),
        )?;
        let history = read(&first_file_header_payload(&lit)?)?.unwrap();
        assert!(history.edited() && !history.synthetic());
        let edited = record(&lit, lit.clone(), "weapon_switch", json!({"tick":88}))?;
        let header = first_file_header_payload(&edited)?;
        assert_eq!(pb_one_bytes(&header, 51009)?, b"keep");
        let history = read(&header)?.unwrap();
        assert_eq!(history.source_sha256, sha256_upper(&original));
        assert_eq!(history.edits[1].input_sha256, sha256_upper(&lit));
        assert!(history.synthetic());
        for (offset, cmd) in [(12, 15), (8, 2)] {
            assert_eq!(
                edited[u32::from_le_bytes(edited[offset..offset + 4].try_into()?) as usize],
                cmd
            );
        }
        assert!(record(&lit, original, "map_swap", json!({})).is_err());
        Ok(())
    }
    #[test]
    fn invalid_or_oversize_history_is_not_discarded() {
        let raw = pb_pack_bytes(TAG, b"unknown");
        assert!(read(&raw).is_err());
        let original = demo();
        assert!(record(
            &original,
            original.clone(),
            "test",
            json!("x".repeat(LIMIT))
        )
        .is_err());
    }
}
