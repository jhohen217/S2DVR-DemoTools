//! Selective undo. Recover only the suffix being changed. Rebuild that suffix
//! in chronological order so each reverse patch still covers its actual input.
use crate::upgrader::wire::{self, first_file_header_payload, sha256_upper};
use crate::{
    boundary, frame,
    history::{self, Edit},
    index::DemoIndex,
    retarget, undo, weapon_inspect,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::BTreeMap;

const TAG: u32 = 51007;
const MAGIC: &[u8] = b"S2RE\x01";
const MAX: usize = 64 << 20;

#[derive(Serialize, Deserialize)]
enum Recipe {
    Parameters,
    Light(Value),
    Frames(Vec<Change>),
}

// Low-level edits may not have a high-level constructor. Never paste a
// modified packet over another edit: require the exact original frame hash.
#[derive(Serialize, Deserialize)]
struct Change {
    key: (u32, u32, usize),
    before: String,
    bytes: Vec<u8>,
}

fn keys(index: &DemoIndex) -> impl Iterator<Item = ((u32, u32, usize), &frame::FrameRef)> {
    let mut counts = BTreeMap::new();
    index.frames.iter().map(move |f| {
        let i = counts.entry((f.cmd, f.tick_raw)).or_insert(0usize);
        let key = (f.cmd, f.tick_raw, *i);
        *i += 1;
        (key, f)
    })
}

fn capture_changes(before: &[u8], after: &[u8]) -> Result<Recipe> {
    let old = DemoIndex::build(before)?;
    let new = DemoIndex::build(after)?;
    ensure!(
        old.frames.len() == new.frames.len(),
        "cannot replay an unknown frame insertion"
    );
    let mut changes = Vec::new();
    let mut bytes = 0;
    for ((key, a), b) in keys(&old).zip(&new.frames) {
        ensure!(
            a.cmd == b.cmd && a.tick_raw == b.tick_raw,
            "frame order changed"
        );
        if matches!(a.cmd, frame::CMD_FILE_HEADER | frame::CMD_FILE_INFO)
            || a.bytes(before) == b.bytes(after)
        {
            continue;
        }
        bytes += b.bytes(after).len();
        ensure!(bytes <= MAX / 4, "edit is too large to toggle");
        changes.push(Change {
            key,
            before: sha256_upper(a.bytes(before)),
            bytes: b.bytes(after).to_vec(),
        });
    }
    Ok(Recipe::Frames(changes))
}

fn replay_frames(data: &[u8], changes: &[Change]) -> Result<Vec<u8>> {
    let index = DemoIndex::build(data)?;
    let mut pending: BTreeMap<_, _> = changes.iter().map(|c| (c.key, c)).collect();
    ensure!(pending.len() == changes.len(), "duplicate recovery frame");
    let mut out = data[..16].to_vec();
    for (key, f) in keys(&index) {
        for (at, old) in [
            (8, index.header_file_info_offset),
            (12, index.header_spawn_groups_offset),
        ] {
            if f.frame_offset == u64::from(old) {
                let offset = u32::try_from(out.len())?;
                out[at..at + 4].copy_from_slice(&offset.to_le_bytes());
            }
        }
        if let Some(c) = pending.remove(&key) {
            ensure!(
                !matches!(
                    f.cmd,
                    frame::CMD_FILE_HEADER | frame::CMD_FILE_INFO | frame::CMD_STOP
                ) && sha256_upper(f.bytes(data)) == c.before,
                "overlapping edits at tick {}. Disable the dependent edit first",
                f.tick()
            );
            let mut pos = 0;
            let cmd = frame::read_varint(&c.bytes, &mut pos)?;
            let tick = frame::read_varint(&c.bytes, &mut pos)?;
            let len = frame::read_varint(&c.bytes, &mut pos)?;
            ensure!(
                cmd & !64 == f.cmd && tick == f.tick_raw && c.bytes.len() - pos == len as usize,
                "invalid replacement frame"
            );
            out.extend_from_slice(&c.bytes);
        } else {
            out.extend_from_slice(f.bytes(data));
        }
    }
    ensure!(pending.is_empty(), "an edited frame is missing");
    Ok(out)
}

pub(crate) fn is_recipe(field: wire::PbField<'_>) -> bool {
    field.number == TAG && matches!(field.value,wire::PbValue::Bytes(v) if v.starts_with(MAGIC))
}

fn info(data: &[u8]) -> Result<(usize, u32, Cow<'_, [u8]>)> {
    let index = DemoIndex::build(data)?;
    let f = index
        .frames
        .last()
        .filter(|f| f.cmd == frame::CMD_FILE_INFO)
        .context("missing FileInfo")?;
    let bytes = f.payload(data);
    let payload = if f.compressed {
        ensure!(
            snap::raw::decompress_len(bytes)? <= MAX,
            "oversized FileInfo"
        );
        Cow::Owned(snap::raw::Decoder::new().decompress_vec(bytes)?)
    } else {
        Cow::Borrowed(bytes)
    };
    Ok((f.frame_offset as usize, f.tick_raw, payload))
}

fn stash(data: &[u8], id: usize, recipe: &Recipe) -> Result<Vec<u8>> {
    if matches!(recipe, Recipe::Parameters) {
        return Ok(data.to_vec());
    }
    let (at, tick, payload) = info(data)?;
    let mut blob = MAGIC.to_vec();
    blob.extend_from_slice(&u32::try_from(id)?.to_le_bytes());
    let bytes = serde_json::to_vec(recipe)?;
    ensure!(bytes.len() <= MAX, "edit recipe exceeds 64 MiB");
    blob.extend(zstd::bulk::compress(&bytes, 3)?);
    let field = wire::pb_pack_bytes(TAG, &blob);
    let mut out = data[..at].to_vec();
    out.extend(frame::frame_header(
        frame::CMD_FILE_INFO,
        false,
        tick,
        u32::try_from(payload.len() + field.len())?,
    ));
    out.extend_from_slice(&payload);
    out.extend(field);
    Ok(out)
}

fn load(data: &[u8], id: usize) -> Result<Recipe> {
    let (_, _, payload) = info(data)?;
    let mut found = None;
    wire::for_each_pb_field(&payload, |field| {
        if is_recipe(field) {
            if let wire::PbValue::Bytes(value) = field.value {
                let raw = &value[MAGIC.len()..];
                ensure!(raw.len() > 4, "truncated edit recipe");
                if u32::from_le_bytes(raw[..4].try_into()?) as usize == id {
                    ensure!(found.is_none(), "ambiguous edit recipe");
                    let compressed = &raw[4..];
                    let size = zstd::zstd_safe::get_frame_content_size(compressed)
                        .ok()
                        .flatten()
                        .context("invalid recipe size")?;
                    ensure!(size <= MAX as u64, "oversized edit recipe");
                    found = Some(serde_json::from_slice(&zstd::bulk::decompress(
                        compressed,
                        size as usize,
                    )?)?);
                }
            }
        }
        Ok(())
    })?;
    found.context("missing disabled edit recipe")
}

fn int(v: &Value) -> Result<i32> {
    Ok(i32::try_from(
        v.as_i64().context("missing integer in edit history")?,
    )?)
}

fn recipe(before: &[u8], after: &[u8], e: &Edit) -> Result<Recipe> {
    match e.operation.as_str() {
        "weapon_switch" | "weapon_inspect" | "map_swap" => Ok(Recipe::Parameters),
        _ if e.disabled_at.is_some() => load(after, e.id.context("missing ID")?),
        "light_inject" => {
            let idx = DemoIndex::build(after)?;
            let first = *idx
                .full_packets
                .first()
                .context("missing light checkpoint")?;
            let snap = boundary::light_snapshot(
                after,
                &idx,
                int(&e.details["new_entity"])?,
                idx.frames[first].tick(),
            )?;
            ensure!(
                snap["class_id"] == e.details["class_id"],
                "light class changed"
            );
            Ok(Recipe::Light(snap))
        }
        _ => capture_changes(before, after),
    }
}

fn replay(data: &[u8], e: &Edit, recipe: &Recipe) -> Result<Vec<u8>> {
    let d = &e.details;
    let id = e.id.context("missing ID")?;
    if e.disabled_at.is_some() {
        return history::record_state(
            data,
            stash(data, id, recipe)?,
            &e.operation,
            d.clone(),
            e.disabled_at,
        );
    }
    match (e.operation.as_str(), recipe) {
        ("map_swap", Recipe::Parameters) => {
            let options = retarget::RetargetOptions {
                map: d["to"].as_str().context("missing map")?,
                addon: d["to_addon"].as_str(),
                sky: d["sky"].as_str(),
                keep_manifests: d["keep_manifests"]
                    .as_bool()
                    .context("missing map options")?,
            };
            let tmp = tempfile::tempdir()?;
            let path = tmp.path().join("map.dem");
            retarget::retarget(data, &DemoIndex::build(data)?, &options, &path, false)?;
            Ok(std::fs::read(path)?)
        }
        ("weapon_switch", Recipe::Parameters) => {
            let s = &d["switch"];
            let (out, actual) = weapon_inspect::switch::insert(
                data,
                int(&d["pawn"])?,
                int(&s["tick"])?,
                int(&s["weapon"])?,
                int(&s["return_tick"])?,
            )?;
            ensure!(
                serde_json::to_value(actual)? == *s,
                "switch depends on an earlier edit"
            );
            Ok(out)
        }
        ("weapon_inspect", Recipe::Parameters) => {
            let windows = d["windows"].as_array().context("missing inspect windows")?;
            let ticks: Vec<_> = windows
                .iter()
                .map(|w| {
                    int(if d["frames"].is_string() {
                        &w["capture"]["start"]
                    } else {
                        &w["start"]
                    })
                })
                .collect::<Result<_>>()?;
            ensure!(!ticks.is_empty(), "empty inspect windows");
            let pawn = int(&d["pawn"])?;
            let (out, actual) = if let Some(frames) = d["frames"].as_str() {
                weapon_inspect::insert_frames(
                    data,
                    pawn,
                    &ticks,
                    frames,
                    serde_json::from_value(d["fps"].clone())?,
                    serde_json::from_value(d["lead_in_ticks"].clone())?,
                )?
            } else {
                weapon_inspect::insert(data, pawn, &ticks, int(&d["duration_ticks"])?)?
            };
            ensure!(
                actual.len() == windows.len()
                    && actual.iter().zip(windows).all(|(a, w)| {
                        w["weapon_entity"] == a.weapon_entity
                            && w["weapon_class"] == a.weapon_class
                            && w["start"] == a.start
                            && w["end"] == a.end
                            && w["interrupted"] == a.interrupted
                    }),
                "inspection depends on the original switch or timing. Disable the inspection first"
            );
            Ok(out)
        }
        ("light_inject", Recipe::Light(snap)) => {
            let (out, report) = boundary::replay_light(
                data,
                &DemoIndex::build(data)?,
                snap,
                int(&d["new_entity"])?,
            )?;
            let mut details = d.clone();
            details["injected"] = report["injected"].clone();
            history::record(data, out, &e.operation, details)
        }
        (_, Recipe::Frames(changes)) => {
            history::record(data, replay_frames(data, changes)?, &e.operation, d.clone())
        }
        _ => anyhow::bail!("recipe does not match operation"),
    }
}

pub fn toggle(data: &[u8], requested: Option<usize>, enabled: bool) -> Result<(Vec<u8>, Value)> {
    let log = history::read(&first_file_header_payload(data)?)?.context("no edit history")?;
    let id = requested
        .or_else(|| log.redo_id())
        .context("no disabled edits to redo")?;
    let stack = log.stack();
    ensure!(stack.len() <= undo::MAX_STEPS, "too many edits");
    let start = stack
        .iter()
        .position(|e| e.id == Some(id))
        .with_context(|| format!("edit #{id} is missing or behind a permanent processing step"))?;
    ensure!(
        stack[start].disabled_at.is_some() == enabled,
        "edit #{id} is already in the requested state"
    );
    let order = stack
        .iter()
        .filter_map(|e| e.disabled_at)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .context("invalid disable order")?;
    let mut suffix = Vec::new();
    let mut current = Cow::Borrowed(data);
    let mut budget = 0;
    for e in stack[start..].iter().rev() {
        let prev = undo::restore(&current, &e.input_sha256)?;
        let action = recipe(&prev, &current, e)
            .with_context(|| format!("recovering edit #{} ({})", e.id.unwrap(), e.operation))?;
        if let Recipe::Frames(ref changes) = action {
            budget += changes.iter().map(|c| c.bytes.len()).sum::<usize>();
            ensure!(budget <= MAX, "replay exceeds 64 MiB of changed frames");
        }
        suffix.push((e.clone(), action));
        current = Cow::Owned(prev);
    }
    for (mut e, action) in suffix.into_iter().rev() {
        if e.id == Some(id) {
            e.disabled_at = (!enabled).then_some(order)
        }
        current = Cow::Owned(replay(&current, &e, &action).with_context(|| {
            format!(
                "cannot change #{id}: conflict at edit #{} ({})",
                e.id.unwrap(),
                e.operation
            )
        })?);
    }
    let updated =
        history::read(&first_file_header_payload(&current)?)?.context("lost edit history")?;
    ensure!(
        updated.stack_len() == stack.len(),
        "unexpected replay depth"
    );
    let index = DemoIndex::build(&current)?;
    for check in index.structural_report() {
        ensure!(check.passed, "{}: {}", check.name, check.detail);
    }
    Ok((
        current.into_owned(),
        json!({"edit":id,"enabled":enabled,"replayed":stack.len()-start-1,"history":updated.summary()}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_replay_refuses_to_overwrite_another_edit() -> Result<()> {
        let mut before = frame::MAGIC.to_vec();
        before.extend([0; 8]);
        before.extend(wire::encode_frame(7, 12, b"packet")?);
        let mut after = before.clone();
        *after.last_mut().unwrap() = b'x';
        let Recipe::Frames(changes) = capture_changes(&before, &after)? else {
            unreachable!()
        };
        assert_eq!(replay_frames(&before, &changes)?, after);
        assert!(replay_frames(&after, &changes).is_err());
        Ok(())
    }

    #[test]
    fn processing_steps_are_not_numbered_and_disabled_edits_do_not_affect_totals() -> Result<()> {
        let json = json!({"source_sha256":"A".repeat(64),"original_map":{},"edits":
            (["trim","map_swap","repair_models","light_inject","entity_edit"].iter()
            .map(|kind|json!({"type":kind,"input_sha256":"B".repeat(64),"version":"1.8.0","details":{},"reversible":true})).collect::<Vec<_>>())});
        let header = wire::pb_pack_bytes(
            51005,
            &[b"S2EH\x01".to_vec(), serde_json::to_vec(&json)?].concat(),
        );
        let mut log = history::read(&header)?.unwrap();
        assert_eq!(log.stack_len(), 2);
        assert_eq!(log.stack()[0].id, Some(2));
        assert!(log.synthetic());
        log.edits[4].disabled_at = Some(1);
        assert!(log.edited() && !log.synthetic());
        log.edits[3].disabled_at = Some(2);
        assert_eq!(log.undo_steps(), 0);
        assert_eq!(log.redo_id(), Some(2));
        Ok(())
    }
}
