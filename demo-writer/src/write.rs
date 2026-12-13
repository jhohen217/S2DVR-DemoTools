//! Raw-splice writer: copies selected source frames byte-for-byte and synthesises only the
//! records that must describe the new container.

use crate::boundary::PreparedBoundary;
use crate::frame::*;
use crate::index::DemoIndex;
use crate::plan::{
    AnimationPolicy, BootstrapPolicy, MetadataPolicy, Policies, SpawnGroupsPolicy, TrimPlan,
};
use anyhow::{bail, Context, Result};
use csgoproto::{CDemoFileInfo, CDemoFullPacket};
use prost::Message;
use std::fs::{self, File};
use std::io::{BufWriter, Cursor, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

#[allow(dead_code)]
pub struct WriteOutcome {
    pub output_bytes: u64,
    pub file_info_offset: u32,
    pub spawn_groups_offset: u32,
    pub playback_ticks: i32,
    pub playback_frames: i32,
    pub playback_time: f32,
    pub temp_path: PathBuf,
}

pub(crate) struct WriteSummary {
    pub output_bytes: u64,
    pub playback_ticks: i32,
    pub playback_frames: i32,
    pub playback_time: f32,
    pub string_tables_info: Option<(usize, i32)>,
}

/// The checkpoint's string tables, re-encoded as a standalone `CDemoStringTables` payload.
///
/// CS2 does not take `instancebaseline` from inside a `DEM_FullPacket` the way this
/// repository's parser does. Given only the match's opening string tables it fails with
/// `GetClassBaseline: FindStringIndex(191-CWeaponMAC10) failed` as soon as it reaches the
/// checkpoint, because entries created during the skipped middle of the match are absent.
/// Emitting the checkpoint's own tables as a `DEM_StringTables` frame — the channel the
/// engine reads at load — gives it the state it expects.
///
/// Not every full packet carries them: measured across the fixtures, `string_table` is
/// populated on some checkpoints and absent on others, with no visible pattern. So walk
/// backwards from the checkpoint to the most recent one that actually has tables, and
/// report which tick it came from — an older snapshot still names every entity class seen
/// up to that point, which is what `GetClassBaseline` is looking for.
pub fn string_tables_at_or_before(
    demo: &[u8],
    index: &DemoIndex,
    checkpoint_frame: usize,
) -> Result<Option<(Vec<u8>, i32)>> {
    let candidates = index
        .full_packets
        .iter()
        .copied()
        .filter(|i| *i <= checkpoint_frame)
        .collect::<Vec<_>>();
    for frame_index in candidates.into_iter().rev() {
        if let Some(bytes) = full_packet_string_tables(demo, index, frame_index)? {
            if !bytes.is_empty() {
                return Ok(Some((bytes, index.frames[frame_index].tick())));
            }
        }
    }
    Ok(None)
}

pub fn full_packet_string_tables(
    demo: &[u8],
    index: &DemoIndex,
    checkpoint_frame: usize,
) -> Result<Option<Vec<u8>>> {
    let frame = &index.frames[checkpoint_frame];
    let raw = frame.payload(demo);
    let decoded = if frame.compressed {
        snap::raw::Decoder::new()
            .decompress_vec(raw)
            .context("could not decompress the checkpoint full packet")?
    } else {
        raw.to_vec()
    };
    let full_packet =
        CDemoFullPacket::decode(&decoded[..]).context("could not decode the checkpoint")?;
    match full_packet.string_table {
        Some(tables) => {
            let mut buf = Vec::with_capacity(tables.encoded_len());
            tables.encode(&mut buf)?;
            Ok(Some(buf))
        }
        None => Ok(None),
    }
}

fn build_file_info_for_bounds(
    demo: &[u8],
    index: &DemoIndex,
    checkpoint_tick: i32,
    body_last_tick: i32,
    packet_frames: usize,
    policies: Policies,
) -> Result<(CDemoFileInfo, i32, i32, f32)> {
    let mut info = match index.file_info {
        Some(i) => {
            let frame = &index.frames[i];
            if frame.compressed {
                // Not observed in any fixture; refuse rather than guess.
                bail!("source DEM_FileInfo is compressed, which this version cannot rewrite");
            }
            CDemoFileInfo::decode(frame.payload(demo))
                .context("could not decode the source CDemoFileInfo")?
        }
        None => CDemoFileInfo::default(),
    };

    let shift = policies.tick_shift(checkpoint_tick);
    let playback_ticks = match policies.metadata {
        MetadataPolicy::Absolute => body_last_tick - shift,
        MetadataPolicy::Window => body_last_tick - checkpoint_tick,
    };
    let playback_frames = packet_frames as i32;
    // Exactly ticks / tickrate, which reproduces all four fixtures bit-for-bit.
    let playback_time = playback_ticks as f32 / policies.tickrate;

    info.playback_ticks = Some(playback_ticks);
    info.playback_frames = Some(playback_frames);
    info.playback_time = Some(playback_time);
    if let Some(game_info) = info.game_info.as_mut() {
        if let Some(cs) = game_info.cs.as_mut() {
            cs.round_start_ticks
                .retain(|tick| *tick >= checkpoint_tick && *tick <= body_last_tick);
        }
    }

    Ok((info, playback_ticks, playback_frames, playback_time))
}

/// Build the `CDemoFileInfo` for the output. Source unknown fields are not preserved —
/// prost drops them — which is acceptable only because every fixture's FileInfo decodes
/// completely into the four known fields.
fn build_file_info(
    demo: &[u8],
    index: &DemoIndex,
    plan: &TrimPlan,
    policies: Policies,
) -> Result<(CDemoFileInfo, i32, i32, f32)> {
    build_file_info_for_bounds(
        demo,
        index,
        plan.checkpoint_tick,
        plan.body_last_tick,
        plan.packet_frames,
        policies,
    )
}

pub fn estimate_size(
    demo: &[u8],
    index: &DemoIndex,
    plan: &TrimPlan,
    policies: Policies,
) -> Result<u64> {
    let (info, _, _, _) = build_file_info(demo, index, plan, policies)?;
    let info_len = info.encoded_len() as u32;
    let shift = policies.tick_shift(plan.checkpoint_tick);
    let tick = (plan.body_last_tick - shift).max(0) as u32;

    let mut total = HEADER_LEN as u64 + plan.retained_bytes();
    if policies.sync_string_tables {
        if let Some((tables, _)) = string_tables_at_or_before(demo, index, plan.checkpoint_frame)? {
            let len = tables.len() as u32;
            let ck = (plan.checkpoint_tick - shift).max(0) as u32;
            total += frame_header_len(CMD_STRING_TABLES, false, ck, len) as u64 + len as u64;
        }
    }
    total += frame_header_len(CMD_STOP, false, tick, 0) as u64;
    match policies.spawn_groups {
        SpawnGroupsPolicy::Omit => {}
        SpawnGroupsPolicy::Empty => {
            total += frame_header_len(CMD_SPAWN_GROUPS, false, tick, 0) as u64;
        }
        SpawnGroupsPolicy::Preserve => {
            let (len, compressed) = match index.spawn_groups_trailer {
                Some(i) => (index.frames[i].payload_len, index.frames[i].compressed),
                None => (0, false),
            };
            total += frame_header_len(CMD_SPAWN_GROUPS, compressed, tick, len) as u64 + len as u64;
        }
    }
    total += frame_header_len(CMD_FILE_INFO, false, tick, info_len) as u64 + info_len as u64;

    // Rewriting ticks changes varint widths, so account for every frame whose header moves.
    for (position, frame_index) in plan.selected.iter().enumerate() {
        let frame = &index.frames[*frame_index];
        if frame.tick() < 0 {
            continue;
        }
        let in_startup = position >= plan.bootstrap_count && position < plan.prefix_count();
        let new_tick = if policies.align_startup && in_startup {
            ((plan.checkpoint_tick - 1).max(0) - shift).max(0) as u32
        } else if shift != 0 {
            (frame.tick() - shift).max(0) as u32
        } else {
            continue;
        };
        let before = frame_header_len(
            frame.cmd,
            frame.compressed,
            frame.tick_raw,
            frame.payload_len,
        );
        let after = frame_header_len(frame.cmd, frame.compressed, new_tick, frame.payload_len);
        total = total + after as u64 - before as u64;
    }
    Ok(total)
}

/// Build a parser-only window without touching the filesystem.
pub fn write_trimmed_bytes(
    demo: &[u8],
    index: &DemoIndex,
    plan: &TrimPlan,
    policies: Policies,
) -> Result<Vec<u8>> {
    let capacity = estimate_size(demo, index, plan, policies)?.min(usize::MAX as u64) as usize;
    let mut output = Cursor::new(Vec::with_capacity(capacity));
    write_trimmed_into(demo, index, plan, policies, &mut output)?;
    Ok(output.into_inner())
}

fn trailer_bytes_len(index: &DemoIndex, info_len: u32, tick: u32, policies: Policies) -> u64 {
    let mut total = frame_header_len(CMD_STOP, false, tick, 0) as u64;
    match policies.spawn_groups {
        SpawnGroupsPolicy::Omit => {}
        SpawnGroupsPolicy::Empty => {
            total += frame_header_len(CMD_SPAWN_GROUPS, false, tick, 0) as u64;
        }
        SpawnGroupsPolicy::Preserve => {
            let (len, compressed) = match index.spawn_groups_trailer {
                Some(i) => (index.frames[i].payload_len, index.frames[i].compressed),
                None => (0, false),
            };
            total += frame_header_len(CMD_SPAWN_GROUPS, compressed, tick, len) as u64 + len as u64;
        }
    }
    total + frame_header_len(CMD_FILE_INFO, false, tick, info_len) as u64 + info_len as u64
}

fn push_rewritten_frame(
    out: &mut Vec<u8>,
    demo: &[u8],
    frame: &FrameRef,
    new_tick: Option<u32>,
    payload_override: Option<&[u8]>,
) {
    if new_tick.is_none() && payload_override.is_none() {
        out.extend_from_slice(frame.bytes(demo));
        return;
    }
    let tick = new_tick.unwrap_or(frame.tick_raw);
    let payload = payload_override.unwrap_or_else(|| frame.payload(demo));
    let head = frame_header_buf(frame.cmd, frame.compressed, tick, payload.len() as u32);
    out.extend_from_slice(head.as_slice());
    out.extend_from_slice(payload);
}

fn write_trailers_vec(
    out: &mut Vec<u8>,
    demo: &[u8],
    index: &DemoIndex,
    info: &CDemoFileInfo,
    tick: u32,
    policies: Policies,
) -> Result<()> {
    let head = frame_header_buf(CMD_STOP, false, tick, 0);
    out.extend_from_slice(head.as_slice());

    let spawn_groups_offset = out.len() as u64;
    match policies.spawn_groups {
        SpawnGroupsPolicy::Omit => {}
        SpawnGroupsPolicy::Empty => {
            let head = frame_header_buf(CMD_SPAWN_GROUPS, false, tick, 0);
            out.extend_from_slice(head.as_slice());
        }
        SpawnGroupsPolicy::Preserve => match index.spawn_groups_trailer {
            Some(i) => {
                let frame = &index.frames[i];
                let head = frame_header_buf(
                    CMD_SPAWN_GROUPS,
                    frame.compressed,
                    tick,
                    frame.payload_len,
                );
                out.extend_from_slice(head.as_slice());
                out.extend_from_slice(frame.payload(demo));
            }
            None => {
                let head = frame_header_buf(CMD_SPAWN_GROUPS, false, tick, 0);
                out.extend_from_slice(head.as_slice());
            }
        },
    }

    let file_info_offset = out.len() as u64;
    let info_len = info.encoded_len();
    let head = frame_header_buf(CMD_FILE_INFO, false, tick, info_len as u32);
    out.extend_from_slice(head.as_slice());
    info.encode(out)?;

    if out.len() as u64 > u32::MAX as u64 {
        bail!(
            "output would be {} bytes, past the u32 range the short-header pointers use",
            out.len()
        );
    }

    let sg_pointer = match policies.spawn_groups {
        SpawnGroupsPolicy::Omit => 0,
        _ => spawn_groups_offset as u32,
    };
    let fi_pointer = file_info_offset as u32;
    out[8..12].copy_from_slice(&fi_pointer.to_le_bytes());
    out[12..16].copy_from_slice(&sg_pointer.to_le_bytes());
    Ok(())
}

fn maybe_rewrite_file_header(
    index: &DemoIndex,
    plan: &TrimPlan,
    demo: &[u8],
    frame: &FrameRef,
    shift: i32,
) -> Result<Option<Vec<u8>>> {
    if frame.cmd != CMD_FILE_HEADER {
        return Ok(None);
    }
    let mut buf = Vec::new();
    let raw = frame.payload(demo);
    if frame.compressed && snap::raw::decompress_len(raw)? > 1024 * 1024 {
        bail!("oversized compressed demo header");
    }
    let payload = payload_into(demo, frame, &mut snap::raw::Decoder::new(), &mut buf)?;
    let shifted = if shift != 0 { shift_header_tick(payload, shift)? } else { None };
    let header = stamp_trim(shifted.as_deref().unwrap_or(payload))?;
    let sha = index
        .source_sha
        .get_or_init(|| crate::upgrader::wire::sha256_upper(demo));
    let header = crate::history::append_hashed(
        demo,
        &header,
        "trim",
        serde_json::json!({
            "start_tick":plan.requested_start_tick,"end_tick":plan.requested_end_tick,
            "tick_shift":shift,"checkpoint_tick":plan.checkpoint_tick
        }),
        sha,
    )?;
    Ok(Some(if frame.compressed {
        snap::raw::Encoder::new().compress_vec(&header)?
    } else {
        header
    }))
}

fn stamp_trim(header: &[u8]) -> Result<Vec<u8>> {
    use crate::upgrader::wire::{pb_edit_bytes, pb_opt_bytes, pb_pack_bytes};
    let stamp = format!("S2DT\x01{}", include_str!("../../VERSION").trim());
    match pb_opt_bytes(header, 51002)? {
        None => Ok([header, &pb_pack_bytes(51002, stamp.as_bytes())].concat()),
        Some(old) if old.starts_with(b"S2DT\x01") => pb_edit_bytes(header, 51002, |_| Ok(stamp.as_bytes().to_vec())),
        Some(_) => bail!("unrecognized trim metadata in field 51002"),
    }
}

fn shift_header_tick(payload: &[u8], shift: i32) -> Result<Option<Vec<u8>>> {
    use crate::upgrader::wire::{pb_edit_varint, pb_opt_varint};
    // Re-encoding a typed FileHeader drops unknown fields, including the recording map.
    // Replace only server_start_tick, preserving every other field byte-for-byte.
    if pb_opt_varint(payload, 15)?.is_none() {
        return Ok(None);
    }
    pb_edit_varint(payload, 15, |old| {
        let tick = (old as i32).checked_add(shift).context("server_start_tick overflow")?;
        Ok(tick as u64)
    }).map(Some)
}

#[test]
fn trim_stamp_is_stable_and_preserves_unrelated_metadata() {
    use crate::upgrader::wire::{pb_opt_bytes, pb_pack_bytes};
    let upgrade = pb_pack_bytes(51003, b"S2DT\x011.5.99");
    let old = [upgrade.clone(), pb_pack_bytes(51002, b"S2DT\x011.5.98")].concat();
    let stamped = stamp_trim(&old).unwrap();
    assert_eq!(stamp_trim(&stamped).unwrap(), stamped);
    assert!(stamped.starts_with(&upgrade));
    assert_eq!(pb_opt_bytes(&stamped, 51002).unwrap().unwrap(),
        format!("S2DT\x01{}", include_str!("../../VERSION").trim()).as_bytes());
    assert!(stamp_trim(&pb_pack_bytes(51002, b"foreign")).is_err());
}

#[test]
fn shifting_a_clip_preserves_the_recording_map_and_unknown_fields() {
    use crate::upgrader::wire::{pb_pack_bytes, pb_pack_varint};
    let extra = pb_pack_bytes(51001, b"S2MV-original");
    let original = [pb_pack_varint(15, 110), extra.clone()].concat();
    let shifted = shift_header_tick(&original, 42).unwrap().unwrap();
    assert_eq!(shifted, [pb_pack_varint(15, 152), extra.clone()].concat());
    assert!(shift_header_tick(&extra, 42).unwrap().is_none());
}

pub(crate) fn estimate_prepared_size(
    demo: &[u8],
    index: &DemoIndex,
    prepared: &PreparedBoundary,
    policies: Policies,
) -> Result<u64> {
    match prepared {
        PreparedBoundary::PassThrough { plan } => estimate_size(demo, index, plan, policies),
        PreparedBoundary::Synthesized {
            plan,
            effective_checkpoint_tick,
            string_tables_bytes,
            patched_startup_packets,
            pre_start_anim_frames,
            full_packet_bytes,
            command_init_bytes,
            patched_first_live_packet,
            body_last_tick,
            playback_frames,
        } => {
            let (info, _, _, _) = build_file_info_for_bounds(
                demo,
                index,
                *effective_checkpoint_tick,
                *body_last_tick,
                *playback_frames,
                policies,
            )?;
            let info_len = info.encoded_len() as u32;
            let shift = policies.tick_shift(*effective_checkpoint_tick);
            let trailer_tick = (*body_last_tick - shift).max(0) as u32;
            let aligned_startup_tick =
                (((*effective_checkpoint_tick - 1).max(0) - shift).max(0)) as u32;
            let ck_tick = (*effective_checkpoint_tick - shift).max(0) as u32;
            let start = plan.requested_start_tick;

            let mut total = HEADER_LEN as u64;
            for (position, frame_index) in plan.selected[..plan.prefix_count()].iter().enumerate()
            {
                let frame = &index.frames[*frame_index];
                let in_startup = position >= plan.bootstrap_count;
                let payload_override_len = if frame.cmd == CMD_PACKET {
                    patched_startup_packets
                        .iter()
                        .find(|(idx, _)| *idx == frame.index)
                        .map(|(_, bytes)| bytes.len() as u32)
                } else {
                    None
                };
                let (compressed, payload_len) = match payload_override_len {
                    Some(len) => (false, len),
                    None => (frame.compressed, frame.payload_len),
                };
                let tick_raw = if frame.tick() < 0 {
                    frame.tick_raw
                } else if policies.align_startup && in_startup {
                    aligned_startup_tick
                } else if shift != 0 {
                    (frame.tick() - shift).max(0) as u32
                } else {
                    frame.tick_raw
                };
                total += frame_header_len(frame.cmd, compressed, tick_raw, payload_len) as u64
                    + payload_len as u64;
            }
            if policies.sync_string_tables && !string_tables_bytes.is_empty() {
                let len = string_tables_bytes.len() as u32;
                total += frame_header_len(CMD_STRING_TABLES, false, ck_tick, len) as u64
                    + len as u64;
            }
            for &anim_idx in pre_start_anim_frames {
                let frame = &index.frames[anim_idx];
                total += frame_header_len(
                    frame.cmd,
                    frame.compressed,
                    aligned_startup_tick,
                    frame.payload_len,
                ) as u64
                    + frame.payload_len as u64;
            }
            total += frame_header_len(
                CMD_FULL_PACKET,
                false,
                ck_tick,
                full_packet_bytes.len() as u32,
            ) as u64
                + full_packet_bytes.len() as u64;
            total += frame_header_len(
                CMD_PACKET,
                false,
                ck_tick,
                command_init_bytes.len() as u32,
            ) as u64
                + command_init_bytes.len() as u64;

            for &frame_index in &plan.selected[plan.prefix_count()..] {
                let frame = &index.frames[frame_index];
                if frame.tick() < start {
                    continue;
                }
                let patched = patched_first_live_packet
                    .as_ref()
                    .filter(|(idx, _, _, _)| *idx == frame.index);
                let (cmd, compressed, orig_tick_raw, orig_tick, payload_len) = match patched {
                    Some((_, comp, tick_raw, bytes)) => {
                        (CMD_PACKET, *comp, *tick_raw, *tick_raw as i32, bytes.len() as u32)
                    }
                    None => (
                        frame.cmd,
                        frame.compressed,
                        frame.tick_raw,
                        frame.tick(),
                        frame.payload_len,
                    ),
                };
                let tick_raw = if shift != 0 && orig_tick >= 0 {
                    (orig_tick - shift).max(0) as u32
                } else {
                    orig_tick_raw
                };
                total +=
                    frame_header_len(cmd, compressed, tick_raw, payload_len) as u64 + payload_len as u64;
            }

            total += trailer_bytes_len(index, info_len, trailer_tick, policies);
            Ok(total)
        }
    }
}

fn fast_prepared_capacity(prepared: &PreparedBoundary) -> usize {
    match prepared {
        PreparedBoundary::PassThrough { plan } => (plan.bootstrap_bytes + plan.body_bytes)
            .saturating_add(65_536)
            .min(usize::MAX as u64) as usize,
        PreparedBoundary::Synthesized {
            plan,
            string_tables_bytes,
            full_packet_bytes,
            command_init_bytes,
            patched_startup_packets,
            ..
        } => {
            let patched_bytes: u64 = patched_startup_packets
                .iter()
                .map(|(_, bytes)| bytes.len() as u64)
                .sum();
            (plan.bootstrap_bytes
                + plan.body_bytes
                + string_tables_bytes.len() as u64
                + full_packet_bytes.len() as u64
                + command_init_bytes.len() as u64
                + patched_bytes)
                .saturating_add(65_536)
                .min(usize::MAX as u64) as usize
        }
    }
}

pub(crate) struct PrePackedAnimFrames {
    bytes: Vec<u8>,
    entries: Vec<(usize, i32, usize)>,
    ticks_monotonic: bool,
}

impl PrePackedAnimFrames {
    pub(crate) fn build(demo: &[u8], index: &DemoIndex, policies: Policies) -> Option<Self> {
        if !policies.rebase_ticks
            || !policies.align_startup
            || policies.animation == AnimationPolicy::Drop
        {
            return None;
        }
        let first_gameplay = index.first_gameplay?;
        let first_full_packet = index
            .full_packets
            .first()
            .copied()
            .unwrap_or(first_gameplay);
        let mut prefix = std::collections::HashSet::new();
        for frame in &index.frames[..first_gameplay] {
            let keep = match policies.bootstrap {
                BootstrapPolicy::Full => true,
                BootstrapPolicy::Required => matches!(
                    frame.cmd,
                    CMD_FILE_HEADER
                        | CMD_SEND_TABLES
                        | CMD_CLASS_INFO
                        | CMD_STRING_TABLES
                        | CMD_SPAWN_GROUPS
                        | CMD_CUSTOM_DATA
                        | CMD_CUSTOM_DATA_CALLBACKS
                ),
            };
            if keep {
                prefix.insert(frame.index);
            }
        }
        if policies.include_startup {
            for frame in &index.frames[first_gameplay..first_full_packet] {
                if !is_trailer_cmd(frame.cmd) {
                    prefix.insert(frame.index);
                }
            }
        }

        let total_bytes: usize = index
            .animation_frames
            .iter()
            .filter(|idx| !prefix.contains(idx))
            .map(|&idx| 16usize + index.frames[idx].payload_len as usize)
            .sum();
        let mut bytes = Vec::with_capacity(total_bytes);
        let mut entries = Vec::with_capacity(index.animation_frames.len());
        let mut prev_tick = 0i32;
        let mut ticks_monotonic = true;
        for &frame_idx in &index.animation_frames {
            if prefix.contains(&frame_idx) {
                continue;
            }
            let frame = &index.frames[frame_idx];
            let tick = frame.tick();
            if tick < 0 || tick < prev_tick {
                ticks_monotonic = false;
                break;
            }
            prev_tick = tick;
            let head = frame_header_buf(frame.cmd, frame.compressed, 0, frame.payload_len);
            bytes.extend_from_slice(head.as_slice());
            bytes.extend_from_slice(frame.payload(demo));
            entries.push((frame_idx, tick, bytes.len()));
        }
        if !ticks_monotonic {
            return None;
        }
        Some(Self {
            bytes,
            entries,
            ticks_monotonic,
        })
    }

    pub(crate) fn prefix_slice(
        &self,
        body_last_frame: usize,
        start_tick: i32,
        expected: &[usize],
    ) -> Option<&[u8]> {
        if !self.ticks_monotonic {
            return None;
        }
        if expected.is_empty() {
            return Some(&[]);
        }
        let count = self
            .entries
            .partition_point(|&(idx, tick, _)| idx <= body_last_frame && tick < start_tick);
        if count != expected.len()
            || self.entries[0].0 != expected[0]
            || self.entries[count - 1].0 != *expected.last()?
        {
            return None;
        }
        Some(&self.bytes[..self.entries[count - 1].2])
    }
}

pub(crate) fn write_prepared_bytes(
    demo: &[u8],
    index: &DemoIndex,
    prepared: &PreparedBoundary,
    policies: Policies,
) -> Result<(Vec<u8>, WriteSummary)> {
    write_prepared_bytes_with_anim(demo, index, prepared, policies, None)
}

pub(crate) fn write_prepared_bytes_with_anim(
    demo: &[u8],
    index: &DemoIndex,
    prepared: &PreparedBoundary,
    policies: Policies,
    packed_anim: Option<&PrePackedAnimFrames>,
) -> Result<(Vec<u8>, WriteSummary)> {
    match prepared {
        PreparedBoundary::PassThrough { plan } => {
            let (info, playback_ticks, playback_frames, playback_time) =
                build_file_info(demo, index, plan, policies)?;
            let shift = policies.tick_shift(plan.checkpoint_tick);
            let trailer_tick = (plan.body_last_tick - shift).max(0) as u32;
            let capacity = fast_prepared_capacity(prepared);
            let mut out = Vec::with_capacity(capacity);
            out.extend_from_slice(MAGIC);
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());

            let synthetic_tables = if policies.sync_string_tables {
                string_tables_at_or_before(demo, index, plan.checkpoint_frame)?
            } else {
                None
            };
            let string_tables_info = synthetic_tables
                .as_ref()
                .map(|(bytes, tick)| (bytes.len(), *tick));
            let synthetic_tables = synthetic_tables.map(|(bytes, _)| bytes);

            for (position, index_of_frame) in plan.selected.iter().enumerate() {
                if position == plan.bootstrap_count {
                    if let Some(tables) = &synthetic_tables {
                        let ck = (plan.checkpoint_tick - shift).max(0) as u32;
                        let head =
                            frame_header_buf(CMD_STRING_TABLES, false, ck, tables.len() as u32);
                        out.extend_from_slice(head.as_slice());
                        out.extend_from_slice(tables);
                    }
                }
                let frame = &index.frames[*index_of_frame];
                let in_startup = position >= plan.bootstrap_count && position < plan.prefix_count();
                let new_tick = if frame.tick() < 0 {
                    None
                } else if policies.align_startup && in_startup {
                    Some(((plan.checkpoint_tick - 1).max(0) - shift).max(0) as u32)
                } else if shift != 0 {
                    Some((frame.tick() - shift).max(0) as u32)
                } else {
                    None
                };
                let rewritten_header = maybe_rewrite_file_header(index, &plan, demo, frame, shift)?;
                push_rewritten_frame(&mut out, demo, frame, new_tick, rewritten_header.as_deref());
            }

            write_trailers_vec(&mut out, demo, index, &info, trailer_tick, policies)?;
            let output_bytes = out.len() as u64;
            Ok((
                out,
                WriteSummary {
                    output_bytes,
                    playback_ticks,
                    playback_frames,
                    playback_time,
                    string_tables_info,
                },
            ))
        }
        PreparedBoundary::Synthesized {
            plan,
            effective_checkpoint_tick,
            string_tables_bytes,
            patched_startup_packets,
            pre_start_anim_frames,
            full_packet_bytes,
            command_init_bytes,
            patched_first_live_packet,
            body_last_tick,
            playback_frames,
        } => {
            let (info, playback_ticks, playback_frames_i32, playback_time) =
                build_file_info_for_bounds(
                    demo,
                    index,
                    *effective_checkpoint_tick,
                    *body_last_tick,
                    *playback_frames,
                    policies,
                )?;
            let shift = policies.tick_shift(*effective_checkpoint_tick);
            let trailer_tick = (*body_last_tick - shift).max(0) as u32;
            let aligned_startup_tick =
                (((*effective_checkpoint_tick - 1).max(0) - shift).max(0)) as u32;
            let ck_tick = (*effective_checkpoint_tick - shift).max(0) as u32;
            let start = plan.requested_start_tick;
            let capacity = fast_prepared_capacity(prepared);
            let mut out = Vec::with_capacity(capacity);
            out.extend_from_slice(MAGIC);
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());

            let string_tables_info = (policies.sync_string_tables
                && !string_tables_bytes.is_empty())
            .then_some((string_tables_bytes.len(), *effective_checkpoint_tick));

            for (position, frame_index) in plan.selected[..plan.prefix_count()].iter().enumerate()
            {
                if position == plan.bootstrap_count {
                    if policies.sync_string_tables && !string_tables_bytes.is_empty() {
                        let head = frame_header_buf(
                            CMD_STRING_TABLES,
                            false,
                            ck_tick,
                            string_tables_bytes.len() as u32,
                        );
                        out.extend_from_slice(head.as_slice());
                        out.extend_from_slice(string_tables_bytes);
                    }
                }
                let frame = &index.frames[*frame_index];
                let in_startup = position >= plan.bootstrap_count;
                let new_tick = if frame.tick() < 0 {
                    None
                } else if policies.align_startup && in_startup {
                    Some(aligned_startup_tick)
                } else if shift != 0 {
                    Some((frame.tick() - shift).max(0) as u32)
                } else {
                    None
                };
                if frame.cmd == CMD_PACKET {
                    if let Some((_, raw)) = patched_startup_packets
                        .iter()
                        .find(|(idx, _)| *idx == frame.index)
                    {
                        let tick = new_tick.unwrap_or(frame.tick_raw);
                        let head =
                            frame_header_buf(CMD_PACKET, false, tick, raw.len() as u32);
                        out.extend_from_slice(head.as_slice());
                        out.extend_from_slice(raw);
                        continue;
                    }
                }
                let rewritten_header = maybe_rewrite_file_header(index, &plan, demo, frame, shift)?;
                push_rewritten_frame(&mut out, demo, frame, new_tick, rewritten_header.as_deref());
            }

            if plan.bootstrap_count == plan.prefix_count()
                && policies.sync_string_tables
                && !string_tables_bytes.is_empty()
            {
                let head = frame_header_buf(
                    CMD_STRING_TABLES,
                    false,
                    ck_tick,
                    string_tables_bytes.len() as u32,
                );
                out.extend_from_slice(head.as_slice());
                out.extend_from_slice(string_tables_bytes);
            }

            if let Some(slice) = packed_anim
                .filter(|_| aligned_startup_tick == 0)
                .and_then(|packed| packed.prefix_slice(plan.body_last_frame, start, pre_start_anim_frames))
            {
                out.extend_from_slice(slice);
            } else {
                for &anim_idx in pre_start_anim_frames {
                    let frame = &index.frames[anim_idx];
                    let head = frame_header_buf(
                        frame.cmd,
                        frame.compressed,
                        aligned_startup_tick,
                        frame.payload_len,
                    );
                    out.extend_from_slice(head.as_slice());
                    out.extend_from_slice(frame.payload(demo));
                }
            }

            let head = frame_header_buf(
                CMD_FULL_PACKET,
                false,
                ck_tick,
                full_packet_bytes.len() as u32,
            );
            out.extend_from_slice(head.as_slice());
            out.extend_from_slice(full_packet_bytes);

            let head = frame_header_buf(
                CMD_PACKET,
                false,
                ck_tick,
                command_init_bytes.len() as u32,
            );
            out.extend_from_slice(head.as_slice());
            out.extend_from_slice(command_init_bytes);

            for &frame_index in &plan.selected[plan.prefix_count()..] {
                let frame = &index.frames[frame_index];
                if frame.tick() < start {
                    continue;
                }
                if let Some((patched_idx, compressed, tick_raw, ref raw)) =
                    *patched_first_live_packet
                {
                    if frame.index == patched_idx {
                        let tick = if shift != 0 && (tick_raw as i32) >= 0 {
                            (tick_raw as i32 - shift).max(0) as u32
                        } else {
                            tick_raw
                        };
                        let head = frame_header_buf(
                            CMD_PACKET,
                            compressed,
                            tick,
                            raw.len() as u32,
                        );
                        out.extend_from_slice(head.as_slice());
                        out.extend_from_slice(raw);
                        continue;
                    }
                }
                let new_tick = if shift != 0 && frame.tick() >= 0 {
                    Some((frame.tick() - shift).max(0) as u32)
                } else {
                    None
                };
                push_rewritten_frame(&mut out, demo, frame, new_tick, None);
            }

            write_trailers_vec(&mut out, demo, index, &info, trailer_tick, policies)?;
            let output_bytes = out.len() as u64;
            Ok((
                out,
                WriteSummary {
                    output_bytes,
                    playback_ticks,
                    playback_frames: playback_frames_i32,
                    playback_time,
                    string_tables_info,
                },
            ))
        }
    }
}

#[allow(dead_code)]
struct WriteSummaryLegacy {
    output_bytes: u64,
    file_info_offset: u32,
    spawn_groups_offset: u32,
    playback_ticks: i32,
    playback_frames: i32,
    playback_time: f32,
}

fn write_trimmed_into<W: Write + Seek>(
    demo: &[u8],
    index: &DemoIndex,
    plan: &TrimPlan,
    policies: Policies,
    out: &mut W,
) -> Result<WriteSummaryLegacy> {
    let (info, playback_ticks, playback_frames, playback_time) =
        build_file_info(demo, index, plan, policies)?;
    let shift = policies.tick_shift(plan.checkpoint_tick);
    let tick = (plan.body_last_tick - shift).max(0) as u32;

    let mut offset: u64 = 0;

    // Short header with placeholder pointers; patched once the trailer offsets are known.
    out.write_all(MAGIC)?;
    out.write_all(&0u32.to_le_bytes())?;
    out.write_all(&0u32.to_le_bytes())?;
    offset += HEADER_LEN as u64;

    let synthetic_tables = if policies.sync_string_tables {
        string_tables_at_or_before(demo, index, plan.checkpoint_frame)?
    } else {
        None
    };
    let synthetic_tables = synthetic_tables.map(|(bytes, _)| bytes);

    for (position, index_of_frame) in plan.selected.iter().enumerate() {
        // Hand the engine the checkpoint's string tables at the end of the signon block,
        // before any gameplay frame.
        if position == plan.bootstrap_count {
            if let Some(tables) = &synthetic_tables {
                let ck = (plan.checkpoint_tick - shift).max(0) as u32;
                let head = frame_header_buf(
                    CMD_STRING_TABLES,
                    false,
                    ck,
                    tables.len() as u32,
                );
                out.write_all(head.as_slice())?;
                out.write_all(tables)?;
                offset += head.as_slice().len() as u64 + tables.len() as u64;
            }
        }
        let frame = &index.frames[*index_of_frame];
        // Startup-burst frames get a new outer tick so playback starts at the checkpoint
        // rather than ten minutes of dead air earlier. Payload bytes are untouched.
        let in_startup = position >= plan.bootstrap_count && position < plan.prefix_count();
        let new_tick = if frame.tick() < 0 {
            None // initialization frames keep tick -1
        } else if policies.align_startup && in_startup {
            Some(((plan.checkpoint_tick - 1).max(0) - shift).max(0) as u32)
        } else if shift != 0 {
            Some((frame.tick() - shift).max(0) as u32)
        } else {
            None
        };

        // The FileHeader carries the anchor that maps demo ticks onto server ticks, so it
        // has to move by the same amount the timeline did.
        let rewritten_header = maybe_rewrite_file_header(index, &plan, demo, frame, shift)?;

        match (new_tick, rewritten_header) {
            (None, None) => {
                out.write_all(frame.bytes(demo))?;
                offset += frame.total_len();
            }
            (tick_override, payload_override) => {
                let tick = tick_override.unwrap_or(frame.tick_raw);
                let payload: &[u8] = match &payload_override {
                    Some(bytes) => bytes,
                    None => frame.payload(demo),
                };
                let head =
                    frame_header_buf(frame.cmd, frame.compressed, tick, payload.len() as u32);
                out.write_all(head.as_slice())?;
                out.write_all(payload)?;
                offset += head.as_slice().len() as u64 + payload.len() as u64;
            }
        }
    }

    // Synthetic stop.
    let head = frame_header_buf(CMD_STOP, false, tick, 0);
    out.write_all(head.as_slice())?;
    offset += head.as_slice().len() as u64;

    // Spawn groups trailer.
    let spawn_groups_offset = offset;
    match policies.spawn_groups {
        SpawnGroupsPolicy::Omit => {}
        SpawnGroupsPolicy::Empty => {
            let head = frame_header_buf(CMD_SPAWN_GROUPS, false, tick, 0);
            out.write_all(head.as_slice())?;
            offset += head.as_slice().len() as u64;
        }
        SpawnGroupsPolicy::Preserve => match index.spawn_groups_trailer {
            Some(i) => {
                let frame = &index.frames[i];
                let payload = frame.payload(demo);
                let head = frame_header_buf(
                    CMD_SPAWN_GROUPS,
                    frame.compressed,
                    tick,
                    frame.payload_len,
                );
                out.write_all(head.as_slice())?;
                out.write_all(payload)?;
                offset += head.as_slice().len() as u64 + frame.payload_len as u64;
            }
            None => {
                let head = frame_header_buf(CMD_SPAWN_GROUPS, false, tick, 0);
                out.write_all(head.as_slice())?;
                offset += head.as_slice().len() as u64;
            }
        },
    }

    // FileInfo trailer.
    let file_info_offset = offset;
    let mut info_bytes = Vec::with_capacity(info.encoded_len());
    info.encode(&mut info_bytes)?;
    let head = frame_header_buf(CMD_FILE_INFO, false, tick, info_bytes.len() as u32);
    out.write_all(head.as_slice())?;
    out.write_all(&info_bytes)?;
    offset += head.as_slice().len() as u64 + info_bytes.len() as u64;

    if offset > u32::MAX as u64 {
        bail!(
            "output would be {} bytes, past the u32 range the short-header pointers use",
            offset
        );
    }

    // Patch the two short-header pointers.
    out.seek(SeekFrom::Start(8))?;
    out.write_all(&(file_info_offset as u32).to_le_bytes())?;
    let sg_pointer = match policies.spawn_groups {
        SpawnGroupsPolicy::Omit => 0,
        _ => spawn_groups_offset as u32,
    };
    out.write_all(&sg_pointer.to_le_bytes())?;
    out.flush()?;

    Ok(WriteSummaryLegacy {
        output_bytes: offset,
        file_info_offset: file_info_offset as u32,
        spawn_groups_offset: sg_pointer,
        playback_ticks,
        playback_frames,
        playback_time,
    })
}

#[allow(dead_code)]
pub fn write_trimmed(
    demo: &[u8],
    index: &DemoIndex,
    plan: &TrimPlan,
    policies: Policies,
    destination: &Path,
) -> Result<WriteOutcome> {
    let dir = destination.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir).ok();
    let temp_path = dir.join(format!(
        "{}.partial-{}",
        destination
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "output.dem".to_string()),
        std::process::id()
    ));
    let file = File::create(&temp_path)
        .with_context(|| format!("could not create {}", temp_path.display()))?;
    let mut out = BufWriter::with_capacity(1 << 20, file);
    let summary = match write_trimmed_into(demo, index, plan, policies, &mut out) {
        Ok(summary) => summary,
        Err(error) => {
            drop(out);
            let _ = fs::remove_file(&temp_path);
            return Err(error);
        }
    };
    let file = out.into_inner().context("could not flush the output")?;
    file.sync_all()?;

    Ok(WriteOutcome {
        output_bytes: summary.output_bytes,
        file_info_offset: summary.file_info_offset,
        spawn_groups_offset: summary.spawn_groups_offset,
        playback_ticks: summary.playback_ticks,
        playback_frames: summary.playback_frames,
        playback_time: summary.playback_time,
        temp_path,
    })
}
