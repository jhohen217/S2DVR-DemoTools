//! Add first-person inspect animations to recorded CS2 playback, without editing inputs.
use crate::boundary::{self, CompactVal, FieldWrite};
use crate::index::DemoIndex;
use crate::{ScheduledFieldWrite, ScheduledScalar, SmallPath};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

pub mod switch;

const FIELDS: &[&str] = &[STATE, TIME, ACTIVE, LIFE, RATE];
const RATE: &str = "m_flWeaponActionPlaybackRate";
const STATE: &str = "m_iWeaponGameplayAnimState";
const TIME: &str = "m_flWeaponGameplayAnimStateTimestamp";
const ACTIVE: &str = "m_hActiveWeapon";
const LIFE: &str = "m_lifeState";
const IDLE: u32 = 50;
const INSPECT: u32 = 1000;

#[derive(Debug, Clone)]
struct Window {
    first: i32,
    // Exclusive. Either an existing action or a reserved packet for returning to idle.
    end: i32,
    interrupted: bool,
    entity: i32,
    serial: u32,
    class_id: u32,
    class: String,
    state: SmallPath,
    time: SmallPath,
}

#[derive(Debug, serde::Serialize)]
pub struct Inspection {
    pub start: i32,
    pub end: i32,
    pub weapon_entity: i32,
    pub weapon_class: String,
    pub interrupted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture: Option<Capture>,
}

struct Timeline {
    windows: Vec<Window>,
    clock: BTreeMap<i32, u32>,
    original: Vec<FieldWrite>,
}

fn leaf(w: &FieldWrite) -> &str {
    w.name.rsplit('.').next().unwrap_or("")
}

fn number(w: &FieldWrite) -> Option<u32> {
    CompactVal::from_debug_str(&w.value).as_u32()
}

// Reuse the input schema and lifetime scan for scheduling. Output checks still
// decode the edited file independently, including its own schema and events.
struct Source {
    index: DemoIndex,
    builder: boundary::BoundaryBuilder,
    events: Vec<boundary::EntityEvent>,
    timeline: Timeline,
    fields: &'static [&'static str],
}

fn scan(demo: &[u8], pawn: i32, fields: &'static [&'static str]) -> Result<Source> {
    ensure!(
        (1..0x3fff).contains(&pawn),
        "expected a player pawn entity index"
    );
    let index = DemoIndex::build(demo)?;
    let builder = boundary::BoundaryBuilder::new_schema_only(demo)?;
    let (original, events, scan) = builder.animation_stream(demo, &index, fields)?;
    let mut clock = BTreeMap::new();
    let checkpoints: BTreeSet<_> = index
        .full_packets
        .iter()
        .map(|&i| index.frames[i].tick())
        .collect();
    let mut barriers = checkpoints.clone();
    for frame in &index.frames {
        if frame.cmd == crate::frame::CMD_PACKET {
            let tick = frame.tick();
            if let Some(&net) = scan.net_ticks.get(&tick) {
                if tick >= 0 && clock.insert(tick, net).is_some() {
                    barriers.insert(tick);
                }
            }
        }
    }
    ensure!(!clock.is_empty(), "no recorded server clock");
    barriers.extend(
        scan.shots
            .iter()
            .filter(|s| s.entity_index == pawn)
            .map(|s| s.tick),
    );
    let mut active = BTreeMap::new();
    let mut life = BTreeMap::new();
    let mut changes = BTreeMap::<i32, BTreeSet<i32>>::new();
    for event in &events {
        changes.entry(event.entity).or_default().insert(event.tick);
        if event.entity == pawn {
            barriers.insert(event.tick);
            active.insert(event.tick, None);
            // Native recordings can omit lifeState on create when it inherits the live default.
            let live = event.kind == "create" && event.class_name == "CCSPlayerPawn";
            life.insert(event.tick, live.then_some(0));
        }
    }
    let mut actions = BTreeMap::<(i32, u32), BTreeMap<i32, [Option<&FieldWrite>; 2]>>::new();
    for w in &original {
        let field = leaf(w);
        if w.entity == pawn && w.name.starts_with("CCSPlayerPawn.") {
            match field {
                ACTIVE => {
                    active.insert(w.tick, number(w));
                }
                LIFE => {
                    life.insert(w.tick, number(w));
                }
                _ => continue,
            }
            barriers.insert(w.tick);
        } else if matches!(field, STATE | TIME) {
            let pair = actions
                .entry((w.entity, w.serial))
                .or_default()
                .entry(w.tick)
                .or_default();
            if pair[usize::from(field == TIME)].replace(w).is_some() {
                changes.entry(w.entity).or_default().insert(w.tick);
            }
        }
    }
    ensure!(
        active.values().any(Option::is_some),
        "no active weapon recorded for pawn {pawn}"
    );
    ensure!(
        !actions.is_empty(),
        "missing gameplay animation fields. Upgrade legacy demos first"
    );
    let mut windows = Vec::new();
    for ((entity, serial), history) in actions {
        let handle = (serial << 14) | entity as u32;
        for (&tick, pair) in &history {
            let [Some(state), Some(time)] = *pair else {
                continue;
            };
            if number(state) != Some(IDLE)
                || time.class_id != state.class_id
                || active.range(..=tick).next_back().and_then(|(_, v)| *v) != Some(handle)
                || life.range(..=tick).next_back().and_then(|(_, v)| *v) != Some(0)
            {
                continue;
            }
            let class = state.name.split('.').next().unwrap_or("");
            if !class.starts_with("CWeapon")
                && !matches!(class, "CKnife" | "CKnifeGG" | "CAK47" | "CDEagle")
            {
                continue;
            }
            let Some(after) = tick.checked_add(1) else {
                continue;
            };
            let mut edge = barriers.range(after..).next().copied().unwrap_or(i32::MAX);
            if let Some(t) = changes.get(&entity).and_then(|ts| ts.range(after..).next()) {
                edge = edge.min(*t);
            }
            let mut interrupted = false;
            if let Some((&next, pair)) = history.range(after..).next() {
                // Leave an existing action and its timestamp intact, even on a switch.
                interrupted = next <= edge
                    && pair.iter().all(Option::is_some)
                    && !checkpoints.contains(&next);
                edge = edge.min(next);
            }
            let end = if interrupted {
                edge
            } else {
                // An isolated timestamp, checkpoint, death or entity reuse cannot
                // be relied on to clear a synthetic animation during linear playback.
                let Some((&stop, _)) = clock.range(..edge).next_back() else {
                    continue;
                };
                stop
            };
            if after >= end {
                continue;
            }
            let Some((&first, _)) = clock.range(after..end).next() else {
                continue;
            };
            windows.push(Window {
                first,
                end,
                interrupted,
                entity,
                serial,
                class_id: state.class_id,
                class: class.to_owned(),
                state: SmallPath::from_slice(&state.path),
                time: SmallPath::from_slice(&time.path),
            });
        }
    }
    windows.sort_by_key(|w| w.first);
    Ok(Source {
        timeline: Timeline {
            windows,
            clock,
            original,
        },
        events,
        builder,
        index,
        fields,
    })
}

pub(crate) fn list(demo: &[u8], pawn: i32) -> Result<()> {
    let timeline = scan(demo, pawn, FIELDS)?.timeline;
    println!("first_tick,last_start_tick,weapon_entity,weapon_class");
    for w in &timeline.windows {
        let last = timeline.clock.range(w.first..w.end).next_back().unwrap().0;
        println!("{},{last},{},{}", w.first, w.entity, w.class);
    }
    Ok(())
}

fn plan(
    timeline: &Timeline,
    ticks: &[i32],
    duration: i32,
) -> Result<(Vec<ScheduledFieldWrite>, Vec<Inspection>)> {
    ensure!(
        duration > 0 && !ticks.is_empty(),
        "provide a start tick and a positive duration"
    );
    let mut ticks = ticks.to_vec();
    ticks.sort_unstable();
    let mut writes = Vec::new();
    let mut report = Vec::new();
    let mut previous_end = None;
    for start in ticks {
        ensure!(
            previous_end.is_none_or(|prev| start > prev),
            "overlapping inspections at tick {start}"
        );
        let mut candidates = timeline
            .windows
            .iter()
            .filter(|w| w.first <= start && start < w.end);
        let w = candidates.next().with_context(|| {
            format!("no verified idle weapon at tick {start}. Use --list to find available windows")
        })?;
        ensure!(
            candidates.next().is_none(),
            "ambiguous active weapon at tick {start}"
        );
        let end = start.saturating_add(duration).min(w.end);
        let interrupted = w.interrupted && end == w.end;
        let mut schedule = |tick, value| -> Result<()> {
            let net = timeline
                .clock
                .get(&tick)
                .with_context(|| format!("no server clock at tick {tick}"))?;
            for (field_path, value) in [
                (w.state.clone(), ScheduledScalar::U32(value)),
                (w.time.clone(), ScheduledScalar::F32(*net as f32 / 64.0)),
            ] {
                writes.push(ScheduledFieldWrite {
                    tick,
                    entity_id: w.entity,
                    class_id: w.class_id,
                    serial: w.serial,
                    field_path,
                    value,
                });
            }
            Ok(())
        };
        schedule(start, INSPECT)?;
        if !interrupted {
            schedule(end, IDLE)?;
        }
        report.push(Inspection {
            start,
            end,
            weapon_entity: w.entity,
            weapon_class: w.class.clone(),
            capture: None,
            interrupted,
        });
        previous_end = Some(end);
    }
    Ok((writes, report))
}

#[derive(Debug, serde::Serialize)]
pub struct Capture {
    pub start: i32,
    pub end_exclusive: i32,
    pub server_start: u32,
    pub server_end_exclusive: u32,
    pub lead_in_rate: f32,
}

#[derive(Debug, PartialEq)]
struct FrameWindow {
    offset: i32,
    lead: i32,
    visible: i32,
}

impl FrameWindow {
    fn parse(bounds: &str, fps: u32, lead: Option<u32>) -> Result<Self> {
        ensure!(fps > 0, "fps must be positive");
        let (first, end) = bounds
            .split_once(':')
            .context("expected --inspect-frames START:END")?;
        let first = first.parse::<u32>().context("invalid first frame")?;
        let end = end.parse::<u32>().context("invalid exclusive end frame")?;
        let ticks = |frame: u32| {
            let fps = u64::from(fps);
            i32::try_from((u64::from(frame) * 64 + fps / 2) / fps)
                .context("frame outside demo tick range")
        };
        let offset = ticks(first)?;
        let visible = ticks(end)? - offset;
        ensure!(first == 0 || offset > 0, "first frame rounds to zero ticks");
        ensure!(visible > 0, "frame window must span at least one demo tick");
        let lead = lead.map(i32::try_from).transpose()?.unwrap_or(offset);
        ensure!(
            lead <= offset && (lead > 0 || offset == 0),
            "lead-in must be 1..={offset} ticks for a nonzero offset, or zero at frame 0"
        );
        Ok(Self {
            offset,
            lead,
            visible,
        })
    }

    fn schedule(
        &self,
        timeline: &Timeline,
        ticks: &[i32],
    ) -> Result<(Vec<ScheduledFieldWrite>, Vec<Inspection>)> {
        let starts = ticks
            .iter()
            .map(|&tick| {
                ensure!(tick >= self.lead, "insufficient lead-in before tick {tick}");
                Ok(tick - self.lead)
            })
            .collect::<Result<Vec<_>>>()?;
        let duration = self.lead + self.visible;
        let (writes, mut rows) = plan(timeline, &starts, duration)?;
        for row in &mut rows {
            let start = row.start + self.lead;
            ensure!(
                row.end - row.start == duration,
                "inspect window at tick {start} exceeds idle time. Use --list"
            );
            let net = timeline.clock[&row.start];
            let server_end_exclusive = net
                .checked_add(duration as u32)
                .context("server tick overflow")?;
            for tick in row.start..row.end {
                ensure!(
                    timeline.clock.get(&tick) == Some(&(net + (tick - row.start) as u32)),
                    "discontinuous server clock at tick {tick}"
                );
            }
            row.capture = Some(Capture {
                start,
                end_exclusive: row.end,
                server_start: net + self.lead as u32,
                server_end_exclusive,
                lead_in_rate: if self.lead == 0 {
                    1.0
                } else {
                    self.offset as f32 / self.lead as f32
                },
            });
        }
        Ok((writes, rows))
    }
}

/// Leave the recorded playback speed untouched unless a shortened lead-in was requested.
fn accelerate(
    builder: &boundary::BoundaryBuilder,
    timeline: &Timeline,
    writes: &mut Vec<ScheduledFieldWrite>,
    rows: &[Inspection],
) -> Result<()> {
    let classes: Vec<_> = rows.iter().map(|row| row.weapon_class.as_str()).collect();
    let paths = builder.class_field_paths_batch(&classes)?;
    for row in rows {
        let capture = row.capture.as_ref().context("missing capture interval")?;
        let fields = paths
            .get(&row.weapon_class)
            .context("missing weapon schema")?;
        let mut rates = fields
            .iter()
            .filter(|(name, path)| path.len() == 1 && name.rsplit('.').next() == Some(RATE));
        let (_, path) = rates.next().with_context(|| {
            format!(
                "{} has no playback rate field. Use normal lead-in",
                row.weapon_class
            )
        })?;
        ensure!(rates.next().is_none(), "ambiguous playback rate field");
        let write = writes
            .iter()
            .find(|w| w.tick == row.start)
            .context("missing inspect start")?
            .clone();
        let mut prior = None;
        for w in timeline.original.iter().filter(|w| {
            w.entity == write.entity_id
                && w.serial == write.serial
                && leaf(w) == RATE
                && w.tick < row.end
        }) {
            ensure!(
                w.tick < row.start,
                "recorded playback rate change at tick {}",
                w.tick
            );
            prior = Some(w);
        }
        ensure!(
            prior.is_none_or(|w| CompactVal::from_debug_str(&w.value).as_f32() == Some(1.0)),
            "cannot replace a nonstandard playback rate"
        );
        for (tick, rate) in [(row.start, capture.lead_in_rate), (capture.start, 1.0)] {
            writes.push(ScheduledFieldWrite {
                tick,
                field_path: SmallPath::from_slice(path),
                value: ScheduledScalar::F32(rate),
                ..write.clone()
            });
        }
    }
    Ok(())
}

fn frame_settings(details: &serde_json::Value) -> Result<Option<FrameWindow>> {
    details["frames"]
        .as_str()
        .map(|bounds| -> Result<_> {
            FrameWindow::parse(
                bounds,
                serde_json::from_value(details["fps"].clone())?,
                serde_json::from_value(details["lead_in_ticks"].clone())?,
            )
        })
        .transpose()
}

/// Keep the same pawn and requested duration. Search only verified idle
/// windows within a second. Preserve the original schedule for parent redo.
pub(crate) fn adapt(
    demo: &[u8],
    details: &serde_json::Value,
    parent: usize,
) -> Result<Option<Vec<u8>>> {
    let pawn: i32 = serde_json::from_value(details["pawn"].clone())?;
    let original = details["windows"]
        .as_array()
        .context("missing inspect windows")?;
    ensure!(
        !original.is_empty() && original.len() <= 256,
        "invalid inspect window count"
    );
    let source = scan(demo, pawn, FIELDS)?;
    let frames = frame_settings(details)?;
    let lead = frames.as_ref().map_or(0, |f| f.lead);
    let duration = match &frames {
        Some(f) => f
            .lead
            .checked_add(f.visible)
            .context("inspect duration overflow")?,
        None => serde_json::from_value(details["duration_ticks"].clone())?,
    };
    ensure!(duration > 0, "invalid inspection duration");
    let mut ticks = Vec::new();
    let mut previous_end = None;
    for row in original {
        let start: i32 = serde_json::from_value(row["start"].clone())?;
        let entity: i32 = serde_json::from_value(row["weapon_entity"].clone())?;
        let mut best = None;
        for offset in -64..=64i32 {
            let Some(candidate) = start.checked_add(offset) else {
                continue;
            };
            if candidate < 0 || previous_end.is_some_and(|end| candidate <= end) {
                continue;
            }
            let Some(visible) = candidate.checked_add(lead) else {
                continue;
            };
            let trial = match &frames {
                Some(f) => f.schedule(&source.timeline, &[visible]),
                None => plan(&source.timeline, &[candidate], duration),
            };
            let Ok((_, rows)) = trial else { continue };
            let result = &rows[0];
            if result.end - candidate != duration {
                continue;
            }
            let rank = (
                result.weapon_entity != entity,
                offset.unsigned_abs(),
                candidate,
            );
            if best.is_none_or(|(old, _, _)| rank < old) {
                best = Some((rank, visible, result.end));
            }
        }
        let Some((_, tick, end)) = best else {
            return Ok(None);
        };
        ticks.push(tick);
        previous_end = Some(end);
    }
    let mut updated = details.clone();
    updated["authored_windows"] = details["windows"].clone();
    updated["adapted_for"] = serde_json::json!(parent);
    Ok(Some(
        schedule(demo, source, &ticks, frames, duration, updated)?.0,
    ))
}

fn schedule(
    demo: &[u8],
    source: Source,
    ticks: &[i32],
    frames: Option<FrameWindow>,
    duration: i32,
    mut details: serde_json::Value,
) -> Result<(Vec<u8>, Vec<Inspection>)> {
    let (mut writes, report) = match &frames {
        Some(f) => f.schedule(&source.timeline, ticks)?,
        None => plan(&source.timeline, ticks, duration)?,
    };
    if frames.is_some_and(|f| f.lead < f.offset) {
        accelerate(&source.builder, &source.timeline, &mut writes, &report)?;
    }
    let edited = apply(demo, source, writes)?;
    details["windows"] = serde_json::to_value(&report)?;
    Ok((
        crate::history::record(demo, edited, "weapon_inspect", details)?,
        report,
    ))
}

pub(crate) fn replay(
    demo: &[u8],
    ticks: &[i32],
    details: &serde_json::Value,
) -> Result<(Vec<u8>, Vec<Inspection>)> {
    let pawn = serde_json::from_value(details["pawn"].clone())?;
    let frames = frame_settings(details)?;
    let duration = if frames.is_some() {
        0
    } else {
        serde_json::from_value(details["duration_ticks"].clone())?
    };
    schedule(
        demo,
        scan(demo, pawn, FIELDS)?,
        ticks,
        frames,
        duration,
        details.clone(),
    )
}

/// Schedule an end-exclusive frame interval. The supplied ticks mark the first visible frame.
pub fn insert_frames(
    demo: &[u8],
    pawn: i32,
    ticks: &[i32],
    bounds: &str,
    fps: u32,
    lead: Option<u32>,
) -> Result<(Vec<u8>, Vec<Inspection>)> {
    let details = serde_json::json!({"pawn":pawn,"frames":bounds,"fps":fps,"lead_in_ticks":lead});
    replay(demo, ticks, &details)
}

/// Start inspections at demo ticks. Duration is a maximum in ticks, not a playback speed.
pub fn insert(
    demo: &[u8],
    pawn: i32,
    ticks: &[i32],
    duration: i32,
) -> Result<(Vec<u8>, Vec<Inspection>)> {
    let details = serde_json::json!({"pawn":pawn,"duration_ticks":duration});
    replay(demo, ticks, &details)
}

fn apply(demo: &[u8], source: Source, writes: Vec<ScheduledFieldWrite>) -> Result<Vec<u8>> {
    let Source {
        index,
        builder,
        events,
        timeline,
        fields,
    } = source;
    // The public operation adds its specific semantic record after verification.
    let (chunks, _, _) = crate::scheduled_chunks(
        demo,
        &index,
        &builder,
        Vec::new(),
        writes.clone(),
        crate::ScheduledWriteOptions {
            parallel_single_clip: true,
            ..Default::default()
        },
        Some(&events),
        &crate::Stage6FrameHooks::default(),
    )?;
    let out = chunks.into_bytes();
    drop((index, builder, events));
    let candidate = DemoIndex::build(&out)?;
    let verify = || {
        crate::upgrader::pipeline::verify_indexed_candidate(
            &out,
            &candidate,
            &crate::upgrader::wire::event_rows(demo)?,
        )
    };
    let readback =
        || boundary::field_writes_matching(&out, &candidate, -1, i32::MIN, i32::MAX, fields);
    let actual = if crate::in_batch_worker() {
        verify()?;
        readback()?
    } else {
        let (verified, actual) = rayon::join(verify, readback);
        verified?;
        actual?
    };

    // Every original animation, active handle and life-state write must still be present in order.
    let mut expected = timeline.original.iter();
    let mut pending = writes
        .into_iter()
        .map(|w| {
            (
                (w.tick, w.entity_id, w.serial, w.class_id, w.field_path),
                w.value,
            )
        })
        .collect::<BTreeMap<_, _>>();
    for actual in actual {
        if let Some(value) = pending.remove(&(
            actual.tick,
            actual.entity,
            actual.serial,
            actual.class_id,
            SmallPath::from_slice(&actual.path),
        )) {
            let observed = CompactVal::from_debug_str(&actual.value);
            let matches = match value {
                ScheduledScalar::F32(t) => observed.as_f32() == Some(t),
                ScheduledScalar::U32(s) => observed.as_u32() == Some(s),
                ScheduledScalar::I32(s) => observed.as_i32() == Some(s),
                _ => false,
            };
            ensure!(
                matches,
                "animation readback mismatch at tick {}",
                actual.tick
            );
        } else {
            let old = expected.next().context("unexpected extra field")?;
            ensure!(
                old.tick == actual.tick
                    && old.entity == actual.entity
                    && old.class_id == actual.class_id
                    && old.serial == actual.serial
                    && old.path == actual.path
                    && old.bits == actual.bits,
                "original field changed at tick {}",
                actual.tick
            );
        }
    }
    ensure!(
        pending.is_empty() && expected.next().is_none(),
        "missing fields on animation readback"
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "set S2DVR_STACK_TEST_DEMO to Train round 12 with pawn 198"]
    fn scalar_edits_share_a_packet_without_clobbering_each_other() -> Result<()> {
        use crate::stack::{toggle, Mode};
        let data = std::fs::read(std::env::var("S2DVR_STACK_TEST_DEMO")?)?;
        let source = scan(&data, 198, FIELDS)?;
        let (writes, _) = plan(&source.timeline, &[951], 80)?;
        let edit = |input: &[u8], w: ScheduledFieldWrite| {
            crate::replace_scheduled_entity_writes_with_create(input, vec![w], false)
                .map(|(bytes, _)| bytes)
        };
        let first = edit(&data, writes[0].clone())?;
        let both = edit(&first, writes[1].clone())?;
        let (second, _) = toggle(&both, Some(1), false, Mode::Cascade)?;
        let (restored, _) = toggle(&second, Some(1), true, Mode::Cascade)?;
        ensure!(restored == both, "field replay changed the edited demo");
        let mut overlap = writes[0].clone();
        overlap.value = ScheduledScalar::U32(IDLE);
        let conflict = edit(&first, overlap)?;
        ensure!(toggle(&conflict, Some(1), false, Mode::Cascade).is_err(), "overlap accepted");
        Ok(())
    }

    fn fixture() -> Timeline {
        Timeline {
            windows: vec![Window {
                first: 10,
                end: 40,
                interrupted: true,
                entity: 73,
                serial: 6,
                class_id: 5,
                class: "CKnife".to_owned(),
                state: SmallPath::from_slice(&[98]),
                time: SmallPath::from_slice(&[99]),
            }],
            clock: (10..=40).map(|tick| (tick, 1024 + tick as u32)).collect(),
            original: vec![],
        }
    }

    #[test]
    fn frame_boundaries_round_independently_at_64_hz() {
        let parse = FrameWindow::parse;
        assert_eq!(
            parse("60:150", 30, None).unwrap(),
            FrameWindow {
                offset: 128,
                lead: 128,
                visible: 192
            }
        );
        assert_eq!(
            parse("3:4", 30, Some(2)).unwrap(),
            FrameWindow {
                offset: 6,
                lead: 2,
                visible: 3
            }
        );
        assert_eq!(parse("0:1", 60, None).unwrap().lead, 0);
        for (bounds, fps, lead) in [
            ("7", 30, None),
            ("7:6", 30, None),
            ("0:0", 30, None),
            ("1:5", 0, None),
            ("1:3", 240, None),
            ("0:1", 240, None),
            ("0:4294967295", 1, None),
            ("0:3", 30, Some(1)),
            ("1:3", 30, Some(0)),
            ("1:3", 30, Some(3)),
        ] {
            assert!(parse(bounds, fps, lead).is_err());
        }
    }

    #[test]
    fn pre_roll_moves_activation_but_preserves_capture_and_restoration() {
        let tl = fixture();
        for (lead, activation, rate) in [(None, 10, 1.0), (Some(2), 16, 4.0)] {
            let window = FrameWindow::parse("8:14", 64, lead).unwrap();
            let (writes, rows) = window.schedule(&tl, &[18]).unwrap();
            let capture = rows[0].capture.as_ref().unwrap();
            assert_eq!((writes[0].tick, writes[2].tick), (activation, 24));
            assert_eq!((capture.start, capture.end_exclusive), (18, 24));
            assert_eq!(
                (capture.server_start, capture.server_end_exclusive),
                (1042, 1048)
            );
            assert_eq!(capture.lead_in_rate, rate);
        }
    }

    #[test]
    fn reject_clipped_overlapping_or_discontinuous_frame_windows() {
        let mut tl = fixture();
        let window = FrameWindow::parse("8:14", 64, None).unwrap();
        for ticks in [&[7][..], &[17], &[35], &[18, 30]] {
            assert!(window.schedule(&tl, ticks).is_err());
        }
        assert!(window.schedule(&tl, &[34, 18]).is_ok());
        tl.clock.remove(&12);
        assert!(window.schedule(&tl, &[18]).is_err());
        tl.clock.insert(12, 4000);
        assert!(window.schedule(&tl, &[18]).is_err());
    }

    #[test]
    fn start_and_restore_use_each_packets_server_clock() {
        let mut tl = fixture();
        tl.clock.insert(30, 2048);
        let (writes, rows) = plan(&tl, &[16], 14).unwrap();
        assert_eq!(writes.len(), 4);
        assert_eq!(
            (rows[0].start, rows[0].end, rows[0].interrupted),
            (16, 30, false)
        );
        assert!(writes
            .iter()
            .all(|w| (w.entity_id, w.serial, w.class_id) == (73, 6, 5)));
        assert!(matches!(writes[0].value, ScheduledScalar::U32(INSPECT)));
        assert!(matches!(writes[1].value, ScheduledScalar::F32(v) if v == 16.25));
        assert!(matches!(writes[2].value, ScheduledScalar::U32(IDLE)));
        assert!(matches!(writes[3].value, ScheduledScalar::F32(v) if v == 32.0));
    }

    #[test]
    fn action_ends_inspect_without_rewriting_it_but_checkpoint_needs_idle() {
        let mut tl = fixture();
        let (writes, rows) = plan(&tl, &[31, 10], 10).unwrap();
        assert_eq!(writes.len(), 6);
        assert_eq!(rows[0].start, 10);
        assert_eq!(rows[1].end, 40);
        assert!(rows[1].interrupted);
        assert!(writes.iter().all(|w| w.tick < 40));
        tl.windows[0].interrupted = false;
        let (writes, _) = plan(&tl, &[31], 10).unwrap();
        assert_eq!(writes[2].tick, 40);
        assert!(matches!(writes[2].value, ScheduledScalar::U32(IDLE)));
    }

    #[test]
    fn invalid_or_ambiguous_batches_are_rejected_before_editing() {
        let mut tl = fixture();
        for ticks in [
            &[][..],
            &[9],
            &[40],
            &[10, 10],
            &[10, 14],
            &[10, 15],
            &[11, 43],
        ] {
            assert!(plan(&tl, ticks, 5).is_err());
        }
        assert!(plan(&tl, &[10], 0).is_err());
        tl.clock.remove(&15);
        assert!(plan(&tl, &[10], 5).is_err());
        assert!(plan(&tl, &[15], 5).is_err());
        tl.windows.push(tl.windows[0].clone());
        assert!(plan(&tl, &[20], 5).is_err());
    }
}
