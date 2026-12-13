//! Temporary first-person inventory switches. Reuse the actual recorded entities so the
//! client gets the original model, finish, stickers and native draw sequence.
use super::*;
use boundary::EntityEvent;

const INVENTORY: &str = "m_hMyWeapons";
const LENGTH: &str = "<vector length>";
const LAST: &str = "m_hLastWeapon";
const DEPLOY_TICK: &str = "m_nDeployTick";
const NEXT: &str = "m_nNextPrimaryAttackTick";
const HOLSTER: u32 = 10;
const DRAW: u32 = 11;
const TRACKED: &[&str] = &[
    STATE,
    TIME,
    ACTIVE,
    LIFE,
    RATE,
    INVENTORY,
    LENGTH,
    LAST,
    DEPLOY_TICK,
    NEXT,
    "m_bIsScoped",
    "m_bIsDefusing",
];

#[derive(Debug, serde::Serialize)]
pub struct Choice {
    pub weapon: i32,
    pub class: String,
    pub ready: i32,
    pub earliest_return: i32,
    pub latest_return: i32,
}

#[derive(Debug, serde::Serialize)]
pub struct Options {
    pub tick: i32,
    pub original: i32,
    pub original_class: String,
    pub return_draw_ticks: i32,
    pub choices: Vec<Choice>,
}

#[derive(Debug, serde::Serialize)]
pub struct Switch {
    pub tick: i32,
    pub weapon: i32,
    pub class: String,
    pub ready: i32,
    pub return_tick: i32,
    pub original: i32,
    pub original_class: String,
    pub original_ready: i32,
}

fn schedule(w: &FieldWrite, tick: i32, value: ScheduledScalar) -> ScheduledFieldWrite {
    ScheduledFieldWrite {
        tick,
        entity_id: w.entity,
        class_id: w.class_id,
        serial: w.serial,
        field_path: SmallPath::from_slice(&w.path),
        value,
    }
}

struct Item<'a> {
    handle: u32,
    class: &'a str,
    state: &'a FieldWrite,
    time: &'a FieldWrite,
    deploy: Option<&'a FieldWrite>,
    draw_ticks: i32,
    edge: i32,
}

fn signed(w: &FieldWrite) -> Option<i32> {
    CompactVal::from_debug_str(&w.value).as_i32()
}

// Prefer a measured, uninterrupted draw for this exact item. If the demo begins after
// deployment, use the same lead times as the upgrader's gameplay-state converter.
fn draw_duration(rows: &[&FieldWrite], knife: bool) -> i32 {
    let mut draw = None;
    let mut measured = None;
    let mut deploy = None;
    let mut inferred = None;
    let lead = if knife { 13 } else { 7 };
    for &w in rows {
        match leaf(w) {
            STATE => {
                if let (Some(start), Some(IDLE)) = (draw, number(w)) {
                    let duration = w.tick.saturating_sub(start);
                    if (16..=128).contains(&duration) {
                        measured = Some(duration);
                    }
                }
                draw = (number(w) == Some(DRAW)).then_some(w.tick);
            }
            DEPLOY_TICK => deploy = signed(w).map(|net| (w.tick, net)),
            NEXT => {
                if let (Some((tick, net)), Some(next)) = (deploy, signed(w)) {
                    if tick == w.tick {
                        let duration = i64::from(next) - i64::from(net) - lead;
                        if (16..=128).contains(&duration) {
                            inferred = Some(duration as i32);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    measured.or(inferred).unwrap_or(64 - lead as i32)
}

impl<'a> Item<'a> {
    fn resolve(
        tl: &'a Timeline,
        events: &'a [EntityEvent],
        handle: u32,
        tick: i32,
        expected: u32,
        limit: i32,
    ) -> Result<Self> {
        let id = (handle & 0x3fff) as i32;
        let serial = handle >> 14;
        let mut life = events.iter().filter(|e| e.entity == id);
        let create = life
            .clone()
            .rev()
            .find(|e| e.tick < tick)
            .context("missing entity creation")?;
        ensure!(
            create.kind == "create" && create.serial == serial,
            "stale inventory handle"
        );
        let class = create.class_name.as_str();
        let knife = matches!(class, "CKnife" | "CKnifeGG");
        ensure!(
            knife || matches!(class, "CAK47" | "CDEagle") || class.starts_with("CWeapon"),
            "unsupported item class {class}"
        );
        let mut edge = life
            .find(|e| e.tick >= tick)
            .map_or(limit, |e| limit.min(e.tick));
        let rows: Vec<_> = tl
            .original
            .iter()
            .filter(|w| {
                w.entity == id
                    && w.serial == serial
                    && w.class_id == create.class_id
                    && w.tick >= create.tick
                    && w.tick < edge
            })
            .collect();
        let before = |name: &str| {
            rows.iter()
                .rev()
                .copied()
                .find(|w| w.tick < tick && leaf(w) == name)
        };
        let state = before(STATE).context("missing recorded weapon state")?;
        let time = before(TIME).context("missing recorded weapon timestamp")?;
        ensure!(
            number(state) == Some(expected) && time.tick == state.tick,
            "item is not in its expected animation state"
        );
        for w in rows.iter().filter(|w| w.tick >= tick) {
            if matches!(leaf(w), STATE | TIME | RATE | DEPLOY_TICK | NEXT) {
                edge = edge.min(w.tick);
            }
        }
        ensure!(
            before(RATE).is_none_or(|w| CompactVal::from_debug_str(&w.value).as_f32() == Some(1.0)),
            "nonstandard animation playback rate"
        );
        let draw_ticks = draw_duration(&rows[..rows.partition_point(|w| w.tick < tick)], knife);
        Ok(Self {
            handle,
            class,
            state,
            time,
            deploy: before(DEPLOY_TICK),
            draw_ticks,
            edge,
        })
    }

    fn animate(
        &self,
        tl: &Timeline,
        tick: i32,
        state: u32,
        out: &mut Vec<ScheduledFieldWrite>,
    ) -> Result<()> {
        let net = tl.clock[&tick];
        out.push(schedule(self.state, tick, ScheduledScalar::U32(state)));
        out.push(schedule(
            self.time,
            tick,
            ScheduledScalar::F32(net as f32 / 64.0),
        ));
        if let (DRAW, Some(field)) = (state, self.deploy) {
            out.push(schedule(
                field,
                tick,
                ScheduledScalar::I32(i32::try_from(net)?),
            ));
        }
        Ok(())
    }
}

struct Plan<'a> {
    active: &'a FieldWrite,
    last: Option<&'a FieldWrite>,
    original: Item<'a>,
    replacements: Vec<Item<'a>>,
    tick: i32,
}

fn inventory<'a>(rows: &[&'a FieldWrite], tick: i32) -> Result<(BTreeSet<u32>, i32)> {
    let slot = rows
        .iter()
        .copied()
        .find(|w| w.tick < tick && leaf(w) == INVENTORY)
        .context("no recorded inventory")?;
    let (_, prefix) = slot.path.split_last().context("missing inventory path")?;
    let mut slots = BTreeMap::new();
    let mut size = None;
    let mut edge = i32::MAX;
    for &w in rows {
        let len = w.path == prefix;
        if !len && leaf(w) != INVENTORY {
            continue;
        }
        if w.tick >= tick {
            edge = edge.min(w.tick);
            continue;
        }
        let value = number(w).context("invalid inventory value")?;
        if len {
            size = Some(value);
            slots.retain(|&index, _| index < value);
        } else {
            let (index, parent) = w.path.split_last().context("missing inventory slot")?;
            ensure!(parent == prefix, "ambiguous inventory paths");
            let index = u32::try_from(*index)?;
            ensure!(
                size.is_none_or(|n| index < n),
                "out-of-range inventory slot"
            );
            slots.insert(index, value);
        }
    }
    Ok((slots.into_values().collect(), edge))
}

impl<'a> Plan<'a> {
    fn new(tl: &'a Timeline, events: &'a [EntityEvent], pawn: i32, tick: i32) -> Result<Self> {
        let mut windows = tl
            .windows
            .iter()
            .filter(|w| w.first <= tick && tick < w.end);
        let window = windows.next().context(
            "switch must start during a verified idle interval. See weapon-inspect --list",
        )?;
        ensure!(windows.next().is_none(), "ambiguous active item");
        let active = tl
            .original
            .iter()
            .rev()
            .find(|w| w.entity == pawn && w.tick < tick && leaf(w) == ACTIVE)
            .context("missing active item")?;
        let handle = number(active).context("invalid active handle")?;
        ensure!(
            handle == (window.serial << 14) | window.entity as u32,
            "active item changed"
        );
        let birth = events
            .iter()
            .rev()
            .find(|e| e.entity == pawn && e.tick < tick)
            .context("missing pawn")?;
        ensure!(
            birth.kind == "create" && birth.serial == active.serial && birth.tick <= active.tick,
            "stale player handle"
        );
        let rows: Vec<_> = tl
            .original
            .iter()
            .filter(|w| w.entity == pawn && w.tick >= birth.tick && w.serial == active.serial)
            .collect();
        let (held, mut edge) = inventory(&rows, tick)?;
        ensure!(held.contains(&handle), "active item missing from inventory");
        edge = edge.min(window.end);
        let mut last = None;
        for &w in &rows {
            if matches!(leaf(w), LAST | "m_bIsScoped" | "m_bIsDefusing") {
                if w.tick >= tick {
                    edge = edge.min(w.tick);
                } else if leaf(w) == LAST {
                    last = Some(w);
                }
            }
        }
        for field in ["m_bIsScoped", "m_bIsDefusing"] {
            if let Some(w) = rows
                .iter()
                .rev()
                .find(|w| w.tick < tick && leaf(w) == field)
            {
                ensure!(
                    CompactVal::from_debug_str(&w.value).as_bool() == Some(false),
                    "cannot switch during {field}"
                );
            }
        }
        // Keep --list and the writer on the same side of any timestamp discontinuity.
        let net = *tl.clock.get(&tick).context("missing switch clock")?;
        for t in tick..edge {
            if net
                .checked_add((t - tick) as u32)
                .is_none_or(|expected| tl.clock.get(&t) != Some(&expected))
            {
                edge = t;
                break;
            }
        }
        let original = Item::resolve(tl, events, handle, tick, IDLE, edge)?;
        let replacements = held
            .into_iter()
            .filter(|&h| h != handle)
            .filter_map(|h| Item::resolve(tl, events, h, tick, HOLSTER, original.edge).ok())
            .collect();
        Ok(Self {
            active,
            last,
            original,
            replacements,
            tick,
        })
    }

    fn choice(&self, item: &Item) -> Option<Choice> {
        let ready = self.tick.checked_add(item.draw_ticks)?;
        let earliest_return = ready.checked_add(1)?;
        let latest_return = item.edge.checked_sub(self.original.draw_ticks + 1)?;
        (earliest_return <= latest_return).then(|| Choice {
            weapon: item.state.entity,
            class: item.class.to_owned(),
            ready,
            earliest_return,
            latest_return,
        })
    }

    fn options(&self) -> Options {
        Options {
            tick: self.tick,
            original: self.original.state.entity,
            original_class: self.original.class.to_owned(),
            return_draw_ticks: self.original.draw_ticks,
            choices: self
                .replacements
                .iter()
                .filter_map(|item| self.choice(item))
                .collect(),
        }
    }

    fn writes(
        &self,
        tl: &Timeline,
        weapon: i32,
        until: i32,
    ) -> Result<(Vec<ScheduledFieldWrite>, Switch)> {
        let mut matches = self
            .replacements
            .iter()
            .filter(|item| item.state.entity == weapon);
        let item = matches.next().context(
            "replacement must be a holstered weapon in this player's inventory. Use --list",
        )?;
        ensure!(matches.next().is_none(), "ambiguous replacement");
        let choice = self
            .choice(item)
            .context("not enough idle time for both draws")?;
        ensure!(
            (choice.earliest_return..=choice.latest_return).contains(&until),
            "return tick must be in {}..={} to fit both draws",
            choice.earliest_return,
            choice.latest_return
        );
        let end = until + self.original.draw_ticks;
        let mut out = Vec::new();
        for (tick, from, to) in [
            (self.tick, &self.original, item),
            (until, item, &self.original),
        ] {
            out.push(schedule(self.active, tick, ScheduledScalar::U32(to.handle)));
            if let Some(last) = self.last {
                // Restore the recording's prior selection on exit, including an empty handle.
                let value = if tick == self.tick {
                    from.handle
                } else {
                    number(last).context("invalid previous item")?
                };
                out.push(schedule(last, tick, ScheduledScalar::U32(value)));
            }
            from.animate(tl, tick, HOLSTER, &mut out)?;
            to.animate(tl, tick, DRAW, &mut out)?;
            to.animate(tl, tick + to.draw_ticks, IDLE, &mut out)?;
        }
        Ok((
            out,
            Switch {
                tick: self.tick,
                weapon,
                class: choice.class,
                ready: choice.ready,
                return_tick: until,
                original: self.original.state.entity,
                original_class: self.original.class.to_owned(),
                original_ready: end,
            },
        ))
    }
}

pub fn list(demo: &[u8], pawn: i32, tick: i32) -> Result<Options> {
    let source = scan(demo, pawn, TRACKED)?;
    Ok(Plan::new(&source.timeline, &source.events, pawn, tick)?.options())
}

pub fn insert(
    demo: &[u8],
    pawn: i32,
    tick: i32,
    weapon: i32,
    until: i32,
) -> Result<(Vec<u8>, Switch)> {
    let source = scan(demo, pawn, TRACKED)?;
    let (writes, report) = Plan::new(&source.timeline, &source.events, pawn, tick)?.writes(
        &source.timeline,
        weapon,
        until,
    )?;
    let edited = apply(demo, source, writes)?;
    let edited = crate::history::record(
        demo,
        edited,
        "weapon_switch",
        serde_json::json!({"pawn":pawn,"switch":report}),
    )?;
    Ok((edited, report))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(entity: i32, tick: i32, name: &str, path: &[i32], value: u32) -> FieldWrite {
        FieldWrite {
            tick,
            entity,
            serial: 2,
            class_id: 1,
            name: name.into(),
            path: path.into(),
            schema_type: None,
            value: format!("U32({value})"),
            bits: Default::default(),
        }
    }

    fn create(entity: i32, class: &str) -> EntityEvent {
        EntityEvent {
            tick: 1,
            entity,
            class_id: 1,
            class_name: class.into(),
            serial: 2,
            kind: "create",
            checkpoint: false,
            frame_ordinal: 1,
            frame_command: 0,
        }
    }

    const SOURCE: u32 = (2 << 14) | 2;
    const TARGET: u32 = (2 << 14) | 3;

    fn fixture() -> (Timeline, Vec<EntityEvent>) {
        let events = vec![
            create(1, "CCSPlayerPawn"),
            create(2, "CAK47"),
            create(3, "CKnife"),
        ];
        let original = vec![
            field(1, 1, LENGTH, &[4, 0], 2),
            field(1, 1, INVENTORY, &[4, 0, 0], SOURCE),
            field(1, 1, INVENTORY, &[4, 0, 1], TARGET),
            field(1, 1, ACTIVE, &[4, 1], SOURCE),
            field(1, 1, LAST, &[4, 5], TARGET),
            field(2, 1, STATE, &[7], IDLE),
            field(2, 1, TIME, &[8], 0),
            field(3, 1, STATE, &[9], HOLSTER),
            field(3, 1, TIME, &[10], 0),
            field(3, 1, DEPLOY_TICK, &[11], 500),
        ];
        let windows = vec![Window {
            first: 2,
            end: 300,
            interrupted: true,
            entity: 2,
            serial: 2,
            class_id: 1,
            class: "CAK47".into(),
            state: SmallPath::from_slice(&[7]),
            time: SmallPath::from_slice(&[8]),
        }];
        (
            Timeline {
                windows,
                original,
                clock: (1..=300).map(|t| (t, 1000 + t as u32)).collect(),
            },
            events,
        )
    }

    #[test]
    fn both_draws_use_recorded_paths_handles_and_server_time() {
        let (tl, events) = fixture();
        let plan = Plan::new(&tl, &events, 1, 50).unwrap();
        let (writes, report) = plan.writes(&tl, 3, 200).unwrap();
        assert_eq!((report.ready, report.original_ready), (101, 257));
        let ints: Vec<_> = writes
            .iter()
            .filter_map(|w| match w.value {
                ScheduledScalar::U32(n) => Some((w.tick, w.entity_id, w.field_path.to_vec(), n)),
                _ => None,
            })
            .collect();
        assert_eq!(
            ints,
            vec![
                (50, 1, vec![4, 1], TARGET),
                (50, 1, vec![4, 5], SOURCE),
                (50, 2, vec![7], HOLSTER),
                (50, 3, vec![9], DRAW),
                (101, 3, vec![9], IDLE),
                (200, 1, vec![4, 1], SOURCE),
                (200, 1, vec![4, 5], TARGET),
                (200, 3, vec![9], HOLSTER),
                (200, 2, vec![7], DRAW),
                (257, 2, vec![7], IDLE)
            ]
        );
        assert!(writes
            .iter()
            .any(|w| matches!(w.value, ScheduledScalar::I32(1050))));
        for w in writes {
            if let ScheduledScalar::F32(net) = w.value {
                assert_eq!(net, (1000 + w.tick) as f32 / 64.0);
            }
        }
    }

    #[test]
    fn draw_timing_prefers_uninterrupted_recording() {
        let start = field(3, 3, STATE, &[9], DRAW);
        let ready = field(3, 46, STATE, &[9], IDLE);
        let interrupt = field(3, 35, STATE, &[9], INSPECT);
        let deploy = field(3, 3, DEPLOY_TICK, &[10], 500);
        let next = field(3, 3, NEXT, &[11], 560);
        assert_eq!(draw_duration(&[&start, &deploy, &next, &ready], false), 43);
        assert_eq!(
            draw_duration(&[&start, &deploy, &next, &interrupt, &ready], false),
            53
        );
    }

    #[test]
    fn both_draws_must_fit_before_a_clock_gap_or_action() {
        let (mut tl, events) = fixture();
        tl.clock.remove(&250);
        let plan = Plan::new(&tl, &events, 1, 50).unwrap();
        let choice = &plan.options().choices[0];
        assert_eq!((choice.earliest_return, choice.latest_return), (102, 192));
        for t in [102, 192] {
            assert!(plan.writes(&tl, 3, t).is_ok());
        }
        for t in [101, 193, i32::MAX] {
            assert!(plan.writes(&tl, 3, t).is_err());
        }
        assert!(plan.writes(&tl, 2, 170).is_err());
        assert!(plan.writes(&tl, 4, 170).is_err());
    }

    #[test]
    fn stale_truncated_and_changing_inventory_cannot_supply_a_switch() {
        for case in 0..5 {
            let (mut tl, mut events) = fixture();
            match case {
                0 => events[2].serial += 1,
                1 => tl.original.push(field(1, 10, LENGTH, &[4, 0], 1)),
                2 => tl.original.push(field(1, 100, INVENTORY, &[4, 0, 1], 123)),
                3 => tl.original.push(field(3, 150, STATE, &[9], DRAW)),
                _ => events.push(EntityEvent {
                    tick: 125,
                    kind: "delete",
                    ..create(3, "CKnife")
                }),
            }
            assert!(Plan::new(&tl, &events, 1, 50)
                .unwrap()
                .options()
                .choices
                .is_empty());
        }
    }
}
