//! Recover only small, provably reproducible scalar edits. All other writes
//! keep the original hash-guarded frame recipe.
use super::*;
use crate::{
    boundary::CompactVal, EntityFieldAuditQuery, ScheduledFieldWrite, ScheduledScalar, SmallPath,
};

#[derive(Serialize, Deserialize, Ord, PartialOrd, Eq, PartialEq, Clone)]
struct Key {
    tick: i32,
    entity: i32,
    class: u32,
    serial: u32,
    path: Vec<i32>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Cell {
    key: Key,
    before: String,
    value: String,
}

impl Cell {
    fn write(&self) -> Result<ScheduledFieldWrite> {
        let k = &self.key;
        ensure!(
            (1..=7).contains(&k.path.len()) && k.path.iter().all(|v| *v >= 0),
            "invalid scalar path"
        );
        let value = match CompactVal::from_debug_str(&self.value) {
            CompactVal::Bool(x) => ScheduledScalar::Bool(x),
            CompactVal::I32(x) => ScheduledScalar::I32(x),
            CompactVal::U32(x) => ScheduledScalar::U32(x),
            CompactVal::U64(x) => ScheduledScalar::U64(x),
            CompactVal::F32(x) if x.is_finite() => ScheduledScalar::F32(x),
            _ => anyhow::bail!("unsupported scalar"),
        };
        Ok(ScheduledFieldWrite {
            tick: k.tick,
            entity_id: k.entity,
            class_id: k.class,
            serial: k.serial,
            field_path: SmallPath::from_slice(&k.path),
            value,
        })
    }
}

// Check effective state including values inherited from an earlier packet.
fn resident(data: &[u8], cells: &[Cell]) -> Result<BTreeMap<Key, String>> {
    let queries = cells
        .iter()
        .map(|c| {
            let k = &c.key;
            EntityFieldAuditQuery {
                tick: k.tick,
                entity_id: k.entity,
                class_id: k.class,
                serial: k.serial,
                field_paths: vec![k.path.clone()],
            }
        })
        .collect();
    let mut values = BTreeMap::new();
    for row in crate::audit_restore_entity_fields(data, queries)? {
        let key = Key {
            tick: row.tick,
            entity: row.entity_id,
            class: row.class_id,
            serial: row.serial,
            path: row.field_path,
        };
        ensure!(
            values.insert(key, row.value).is_none(),
            "ambiguous scalar state"
        );
    }
    ensure!(values.len() == cells.len(), "missing scalar state");
    Ok(values)
}

fn packet(data: &[u8], idx: &DemoIndex, group: &Value) -> Result<BTreeMap<Key, String>> {
    let entity = int(&group["entity"])?;
    let start = int(&group["first_tick"])?;
    let end = int(&group["last_tick"])?;
    ensure!(
        (0..32768).contains(&entity) && start <= end && end.saturating_sub(start) <= 2048,
        "unsupported range"
    );
    let mut rows = BTreeMap::new();
    for row in boundary::field_writes(data, idx, entity, start, end)? {
        let key = Key {
            tick: row.tick,
            entity,
            class: row.class_id,
            serial: row.serial,
            path: row.path,
        };
        ensure!(rows.insert(key, row.value).is_none(), "ambiguous packet");
    }
    Ok(rows)
}

fn body(data: &[u8]) -> Result<&[u8]> {
    let idx = DemoIndex::build(data)?;
    let start = idx.frames.first().context("missing header")?.end_offset as usize;
    data.get(start..idx.header_file_info_offset as usize)
        .context("invalid body")
}

pub(super) fn capture(before: &[u8], after: &[u8], details: &Value) -> Result<Recipe> {
    ensure!(
        details["allow_create"] == false && details["create_only"] == false,
        "create edit"
    );
    let groups = details["fields"].as_array().context("missing fields")?;
    ensure!((1..=8).contains(&groups.len()), "unsupported entity count");
    let mut cells = Vec::new();
    let old = DemoIndex::build(before)?;
    let new = DemoIndex::build(after)?;
    for group in groups {
        let count = usize::try_from(int(&group["writes"])?)?;
        ensure!(
            (1..=256 - cells.len()).contains(&count),
            "unsupported scalar count"
        );
        let initial = cells.len();
        let mut prior = packet(before, &old, group)?;
        for (key, value) in packet(after, &new, group)? {
            if prior.remove(&key).as_ref() == Some(&value) {
                continue;
            }
            ensure!(
                group["class_id"] == key.class
                    && group["serial"] == key.serial
                    && cells.len() - initial < count,
                "unrelated field"
            );
            cells.push(Cell {
                key,
                before: String::new(),
                value,
            });
        }
        ensure!(
            prior.is_empty() && cells.len() - initial == count,
            "ambiguous changes"
        );
    }
    let mut prior = resident(before, &cells)?;
    for cell in &mut cells {
        cell.before = prior.remove(&cell.key).context("missing original value")?;
    }
    let check = write(before, details, &cells)?;
    ensure!(
        body(&check)? == body(after)?,
        "inexact scalar reconstruction"
    );
    Ok(Recipe::Fields(cells))
}

fn write(data: &[u8], details: &Value, cells: &[Cell]) -> Result<Vec<u8>> {
    let writes = cells.iter().map(Cell::write).collect::<Result<Vec<_>>>()?;
    ensure!(
        crate::entity_summary(writes.iter()) == details["fields"],
        "incorrect scalar targets"
    );
    let replace = details["replace_delta"]
        .as_bool()
        .context("missing scalar mode")?;
    Ok(crate::apply_scheduled_entity_writes_mode(data, writes, false, false, replace)?.0)
}

pub(super) fn apply(data: &[u8], details: &Value, cells: &[Cell]) -> Result<Vec<u8>> {
    ensure!((1..=256).contains(&cells.len()), "invalid scalar recipe");
    for cell in cells {
        cell.write()?;
    }
    let mut current = resident(data, cells)?;
    for c in cells {
        ensure!(
            current.remove(&c.key).as_ref() == Some(&c.before),
            "overlap on entity {} field {:?} at tick {}",
            c.key.entity,
            c.key.path,
            c.key.tick
        );
    }
    write(data, details, cells)
}
