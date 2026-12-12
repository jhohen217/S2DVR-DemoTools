//! Add first-person inspect animations to recorded CS2 playback, without editing inputs.
use crate::boundary::{self, CompactVal, FieldWrite};
use crate::index::DemoIndex;
use crate::{suppress, ScheduledFieldWrite, ScheduledScalar, SmallPath};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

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

fn timeline(demo: &[u8], pawn: i32) -> Result<Timeline> {
    ensure!(
        (1..0x3fff).contains(&pawn),
        "expected a player pawn entity index"
    );
    let index = DemoIndex::build(demo)?;
    let (original, events, _) = boundary::scan_entity_stream(
        demo,
        &index,
        -1,
        i32::MIN,
        i32::MAX,
        Some(&[STATE, TIME, ACTIVE, LIFE]),
    )?;
    let scan = suppress::scan_packets_clocks_events_shots(demo, &index, &[])?;
    let mut clock = BTreeMap::new();
    let checkpoints: BTreeSet<_> = scan.checkpoint_ticks.into_iter().collect();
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
    Ok(Timeline {
        windows,
        clock,
        original,
    })
}

pub(crate) fn list(demo: &[u8], pawn: i32) -> Result<()> {
    let timeline = timeline(demo, pawn)?;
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
            interrupted,
        });
        previous_end = Some(end);
    }
    Ok((writes, report))
}

/// Start inspections at demo ticks. Duration is a maximum in ticks, not a playback speed.
pub fn insert(
    demo: &[u8],
    pawn: i32,
    ticks: &[i32],
    duration: i32,
) -> Result<(Vec<u8>, Vec<Inspection>)> {
    let timeline = timeline(demo, pawn)?;
    let (writes, report) = plan(&timeline, ticks, duration)?;
    let (out, _) = crate::apply_scheduled_entity_writes(demo, writes.clone())?;
    crate::upgrader::pipeline::verify_candidate_inproc(
        &out,
        &crate::upgrader::wire::event_rows(demo)?,
    )?;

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
    for actual in boundary::field_writes_matching(
        &out,
        &DemoIndex::build(&out)?,
        -1,
        i32::MIN,
        i32::MAX,
        &[STATE, TIME, ACTIVE, LIFE],
    )? {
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
                _ => false,
            };
            ensure!(
                matches,
                "inspection readback mismatch at tick {}",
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
        "missing fields on inspection readback"
    );
    Ok((out, report))
}

#[cfg(test)]
mod tests {
    use super::*;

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
