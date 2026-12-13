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

mod fields;

const TAG: u32 = 51007;
const MAGIC: &[u8] = b"S2RE\x01";
const MAX: usize = 64 << 20;

#[derive(Serialize, Deserialize)]
enum Recipe {
    Parameters,
    Light(Value),
    Fields(Vec<fields::Cell>),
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
        "entity_edit" => {
            fields::capture(before, after, &e.details).or_else(|_| capture_changes(before, after))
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
            e.disabled_at.map(|n| (n, e.blocked_by)),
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
            let (out, actual) = weapon_inspect::replay(data, &ticks, d)?;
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
        ("entity_edit", Recipe::Fields(cells)) => fields::apply(data, d, cells),
        (_, Recipe::Frames(changes)) => {
            history::record(data, replay_frames(data, changes)?, &e.operation, d.clone())
        }
        _ => anyhow::bail!("recipe does not match operation"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    Strict,
    Cascade,
    Adaptive,
}

// Infer links for older files too. Matching by time alone would accidentally
// disable an inspection on an unrelated player or another carried item.
fn depends_on(child: &Edit, parent: &Edit) -> bool {
    if child.operation != "weapon_inspect"
        || parent.operation != "weapon_switch"
        || child.details["pawn"] != parent.details["pawn"]
    {
        return false;
    }
    let switch = &parent.details["switch"];
    let (Some(start), Some(end)) = (switch["tick"].as_i64(), switch["return_tick"].as_i64()) else {
        return false;
    };
    let windows = child
        .details
        .get("authored_windows")
        .unwrap_or(&child.details["windows"]);
    windows.as_array().is_some_and(|rows| {
        rows.iter().any(|w| {
            w["weapon_entity"] == switch["weapon"]
                && w["start"]
                    .as_i64()
                    .is_some_and(|t| (start..end).contains(&t))
        })
    })
}

fn plan(
    stack: &[Edit],
    target: usize,
    enabled: bool,
    mode: Mode,
    order: usize,
) -> Result<Vec<Edit>> {
    let mut edits = stack.to_vec();
    let requested = &mut edits[target];
    ensure!(
        requested.disabled_at.is_some() == enabled || (!enabled && requested.blocked_by.is_some()),
        "edit is already in the requested state"
    );
    requested.disabled_at = (!enabled).then_some(order);
    requested.blocked_by = None;
    if enabled && mode != Mode::Strict {
        // Resolve an explicitly requested edit's earlier prerequisites.
        let mut required = vec![false; edits.len()];
        required[target] = true;
        for i in (0..=target).rev() {
            if !required[i] {
                continue;
            }
            for j in 0..i {
                if edits[j].disabled_at.is_some() && depends_on(&stack[i], &stack[j]) {
                    required[j] = true;
                    edits[j].disabled_at = None;
                    edits[j].blocked_by = None;
                }
            }
        }
    }
    for i in 0..edits.len() {
        if let Some(parent) = edits[i].blocked_by {
            ensure!(
                edits[..i]
                    .iter()
                    .any(|p| p.id == Some(parent) && depends_on(&edits[i], p)),
                "invalid inspection prerequisite"
            );
            if edits[..i]
                .iter()
                .any(|p| p.id == Some(parent) && p.disabled_at.is_none())
            {
                edits[i].blocked_by = None;
                if mode != Mode::Strict {
                    edits[i].disabled_at = None;
                }
            }
        }
        if let Some(parent) = edits[i].details["adapted_for"].as_u64() {
            if edits[..i]
                .iter()
                .any(|p| p.id == Some(parent as usize) && p.disabled_at.is_none())
            {
                let d = edits[i].details.as_object_mut().context("bad adaptation")?;
                let windows = d
                    .remove("authored_windows")
                    .context("missing original inspection")?;
                d.remove("adapted_for");
                d.insert("windows".into(), windows);
            } else {
                continue;
            }
        }
        if mode == Mode::Strict || edits[i].disabled_at.is_some() {
            continue;
        }
        if let Some(parent) = edits[..i].iter().rev().find(|e| {
            e.disabled_at.is_some()
                && (e.disabled_at == Some(order)
                    || stack[i].blocked_by.is_some()
                    || stack[i].details["adapted_for"].is_number())
                && depends_on(&edits[i], e)
        }) {
            let (when, by) = (parent.disabled_at, parent.id);
            edits[i].disabled_at = when;
            edits[i].blocked_by = by;
        }
    }
    Ok(edits)
}

pub fn toggle(
    data: &[u8],
    requested: Option<usize>,
    enabled: bool,
    mode: Mode,
) -> Result<(Vec<u8>, Value)> {
    let log = history::read(&first_file_header_payload(data)?)?.context("no edit history")?;
    let id = requested
        .or_else(|| log.redo_id())
        .context("no disabled edits to redo")?;
    let stack = log.stack();
    ensure!(stack.len() <= undo::MAX_STEPS, "too many edits");
    let target = stack
        .iter()
        .position(|e| e.id == Some(id))
        .with_context(|| format!("edit #{id} is missing or behind a permanent processing step"))?;
    let order = stack
        .iter()
        .filter_map(|e| e.disabled_at)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .context("invalid disable order")?;
    let planned = plan(stack, target, enabled, mode, order)?;
    let start = stack
        .iter()
        .zip(&planned)
        .position(|(a, b)| {
            a.disabled_at != b.disabled_at || a.blocked_by != b.blocked_by || a.details != b.details
        })
        .context("no edit changed")?;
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
        suffix.push(action);
        current = Cow::Owned(prev);
    }
    let mut affected = Vec::new();
    let mut adapted = Vec::new();
    for ((old, e), action) in stack[start..]
        .iter()
        .zip(&planned[start..])
        .zip(suffix.into_iter().rev())
    {
        if old.disabled_at != e.disabled_at
            || old.blocked_by != e.blocked_by
            || old.details != e.details
        {
            affected.push(e.id.unwrap());
        }
        if mode == Mode::Adaptive && e.operation == "weapon_inspect" && old.disabled_at.is_none() {
            if let Some(parent) = e.blocked_by {
                if let Some(out) = weapon_inspect::adapt(&current, &e.details, parent)? {
                    adapted.push(e.id.unwrap());
                    current = Cow::Owned(out);
                    continue;
                }
            }
        }
        current = Cow::Owned(replay(&current, e, &action).with_context(|| {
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
        json!({"edit":id,"mode":mode,"affected":affected,"adapted":adapted,"enabled":enabled,"replayed":stack.len()-start-1,"history":updated.summary()}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cascade_tracks_multiple_prerequisites_and_manual_disables() -> Result<()> {
        let make = |id, kind: &str, details| -> Result<Edit> {
            Ok(serde_json::from_value(
                json!({"id":id,"type":kind,"version":"1.9.0","input_sha256":"A".repeat(64),"details":details,"reversible":true}),
            )?)
        };
        let switch = |id, pawn, weapon| {
            make(
                id,
                "weapon_switch",
                json!({"pawn":pawn,"switch":{"tick":10,"return_tick":100,"weapon":weapon}}),
            )
        };
        let mut edits = vec![
            switch(1, 1, 72)?,
            switch(2, 1, 73)?,
            switch(3, 2, 72)?,
            make(
                4,
                "weapon_inspect",
                json!({"pawn":1,"windows":[{"start":20,"weapon_entity":72},{"start":40,"weapon_entity":73}]}),
            )?,
        ];
        let mode = Mode::Cascade;
        edits = plan(&edits, 2, false, mode, 1)?;
        assert!(edits[3].disabled_at.is_none());
        edits = plan(&edits, 0, false, mode, 2)?;
        assert_eq!(edits[3].blocked_by, Some(1));
        edits = plan(&edits, 1, false, mode, 3)?;
        edits = plan(&edits, 0, true, mode, 4)?;
        assert_eq!(edits[3].blocked_by, Some(2));
        let restored = plan(&edits, 3, true, mode, 4)?;
        assert!(restored[1].disabled_at.is_none() && restored[3].disabled_at.is_none());
        assert_eq!(restored[2].disabled_at, Some(1));
        edits = plan(&edits, 3, false, mode, 4)?;
        edits = plan(&edits, 1, true, mode, 5)?;
        assert_eq!(edits[3].disabled_at, Some(4));
        assert_eq!(edits[3].blocked_by, None);
        Ok(())
    }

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
