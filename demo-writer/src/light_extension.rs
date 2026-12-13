use parser::first_pass::parser::demo_packet_data;
use crate::upgrader::wire::sha256_upper;
use std::borrow::Cow;

/// Only the selected checkpoint's table state is needed. Move it out of the builder.
fn checkpoint_tables(demo: &[u8], idx: &index::DemoIndex, frame: usize) -> Result<(BoundaryBuilder, Tables)> {
    let mut builder = BoundaryBuilder::new_for_checkpoints(demo, idx, Some(&BTreeSet::from([frame])))?;
    let tables = builder.checkpoints.remove(&frame).context("missing checkpoint")?.tables;
    Ok((builder, tables))
}

#[derive(Default)]
struct LightScan {
    payload: Vec<u8>,
    paths: Vec<FieldPath>,
}

impl LightScan {
    /// Visit only table changes and entity records, in wire order. The callback may replace
    /// individual records. Ordinary delta frames stay byte-for-byte intact.
    fn visit(
        &mut self,
        data: &[u8],
        tables: &mut Tables,
        state: &mut State<'_>,
        capture: Capture,
        mut on_entity: impl FnMut(usize, CsvcMsgPacketEntities, i32, usize, &State<'_>) -> Result<()>,
    ) -> Result<()> {
        bitwriter::for_each_message_filtered_slice_indexed_with_scratch(
            data,
            &mut self.payload,
            |kind| matches!(kind, 44 | 45 | 51 | 55),
            |ordinal, kind, bytes| {
                if kind == 55 {
                    let msg = CsvcMsgPacketEntities::decode(bytes)?;
                    let (last, used) = state.apply_packet(&msg, capture, &mut self.paths)?;
                    on_entity(ordinal, msg, last, used, state)?;
                } else if tables.message_slice(kind, bytes)? {
                    if kind == 51 {
                        state.clear_baselines();
                        state.alternate_baselines.clear();
                    } else {
                        state.tables(&tables.snapshot);
                    }
                }
                Ok(())
            },
        )
    }
}

pub fn light_snapshot(demo: &[u8], idx: &index::DemoIndex, id: i32, tick: i32) -> Result<serde_json::Value> {
    ensure!((0..32768).contains(&id) && tick >= 0, "invalid snapshot entity or tick");
    let checkpoint =
        idx.full_packets.iter().rev().copied().find(|&i| idx.frames[i].tick() <= tick).context("no checkpoint")?;
    let (builder, mut tables) = checkpoint_tables(demo, idx, checkpoint)?;
    let mut state = builder.empty_state();
    state.tables(&tables.snapshot);
    let mut scan = LightScan::default();
    let mut decoder = snap::raw::Decoder::new();
    let mut buffer = Vec::new();
    for frame in &idx.frames[checkpoint..] {
        if frame.tick() > tick {
            break;
        }
        if !matches!(frame.cmd, CMD_FULL_PACKET | CMD_PACKET) {
            continue;
        }
        let raw = crate::frame::payload_into(demo, frame, &mut decoder, &mut buffer)?;
        let packet;
        let data = if frame.cmd == CMD_FULL_PACKET {
            let Some(full) = CDemoFullPacket::decode(raw)?.packet else { continue };
            packet = full;
            Cow::Borrowed(packet.data())
        } else {
            demo_packet_data(raw)?
        };
        scan.visit(&data, &mut tables, &mut state, Capture::Only(id), |_, _, _, _, _| Ok(()))?;
    }
    let e = state.entities.get(&id).context("entity missing at requested tick")?;
    let class = &builder.classes[e.class as usize];
    let mut rows = Vec::with_capacity(e.values.len());
    for (key, bits) in &e.values {
        let (name, value) = decode_light_field(class, key, bits, &builder.qf)?;
        rows.push(serde_json::json!({
            "path": key, "name": name, "value": format!("{value:?}"),
            "bytes": &*bits.bytes, "bit_len": bits.len,
        }));
    }
    Ok(serde_json::json!({
        "donor_sha256": sha256_upper(demo).to_ascii_lowercase(),
        "tick": tick, "entity": id, "class_id": e.class, "class_name": class.name,
        "serial": e.serial, "unknown": e.unknown, "fields": rows,
        "baseline": state.baselines.get(&e.class).map(|b| &b[..]),
    }))
}

fn decode_light_field<'a>(
    class: &'a Class,
    key: &SmallPath,
    bits: &Bits,
    qf: &QfMapper,
) -> Result<(&'a str, Variant)> {
    let mut fp = generate_fp();
    fp.last = key.len() - 1;
    fp.path[..key.len()].copy_from_slice(key.as_slice());
    let field = find_field(&fp, &class.serializer)?;
    let mut reader = Bitreader::new(&bits.bytes);
    let value = reader.decode(&get_decoder_from_field(field)?, qf)?;
    let consumed = bits.bytes.len() * 8 - reader.bits_remaining().context("truncated field")?;
    ensure!(consumed == bits.len, "snapshot field {key:?} length does not match the schema");
    Ok((field_name_ref(field), value))
}

fn add_light_baseline(tables: &mut CDemoStringTables, class: u32, bytes: &[u8]) -> Result<()> {
    let table = tables
        .tables
        .iter_mut()
        .find(|t| t.table_name() == "instancebaseline")
        .context("missing instancebaseline")?;
    let key = class.to_string();
    if let Some(existing) = table.items.iter().find(|i| i.str() == key) {
        ensure!(existing.data() == bytes, "conflicting light class baseline");
        return Ok(());
    }
    table
        .items
        .push(csgoproto::c_demo_string_tables::ItemsT { str: Some(key), data: Some(bytes.to_vec().into()) });
    Ok(())
}

fn parse_snapshot(snapshot: &serde_json::Value) -> Result<(Entity, Vec<u8>)> {
    #[derive(serde::Deserialize)]
    struct Snapshot {
        class_id: u32,
        serial: u32,
        unknown: u32,
        baseline: Vec<u8>,
        fields: Vec<SnapshotField>,
    }
    #[derive(serde::Deserialize)]
    struct SnapshotField {
        path: Vec<i32>,
        bytes: Vec<u8>,
        bit_len: usize,
    }
    let snap = <Snapshot as serde::Deserialize>::deserialize(snapshot).context("invalid light snapshot")?;
    ensure!(snap.serial < (1 << 17), "invalid snapshot serial");
    ensure!(!snap.fields.is_empty(), "snapshot has no fields");
    let mut values = BTreeMap::new();
    for row in snap.fields {
        ensure!(
            (1..=7).contains(&row.path.len()) && row.path.iter().all(|x| *x >= 0),
            "invalid snapshot field path"
        );
        ensure!(row.bit_len > 0 && row.bit_len <= row.bytes.len() * 8, "field bit count exceeds its bytes");
        let bits = Bits { bytes: row.bytes.into(), len: row.bit_len };
        ensure!(values.insert(SmallPath::from_slice(&row.path), bits).is_none(), "duplicate snapshot field path");
    }
    Ok((Entity { class: snap.class_id, serial: snap.serial, unknown: snap.unknown, values }, snap.baseline))
}

fn append_light(
    msg: &mut CsvcMsgPacketEntities,
    light: &Entity,
    new_id: i32,
    last: i32,
    used: usize,
    builder: &BoundaryBuilder,
) -> Result<()> {
    let mut writer = BitWriter::with_capacity(msg.entity_data().len() + 128);
    writer.write_bit_slice(msg.entity_data(), 0, used);
    writer.write_u_bit_var((new_id - last - 1) as u32);
    writer.write_nbits(2, 2);
    writer.write_nbits(light.class, (builder.classes.len() as f32).log2().ceil() as u32);
    writer.write_nbits(light.serial, 17);
    writer.write_varint(light.unknown);
    let start = writer.bits_written();
    encode_paths(&mut writer, light.values.keys(), builder.huf)?;
    for bits in light.values.values() {
        append_bits(&mut writer, bits);
    }
    // Do not introduce a partial length table on protocols which omit it.
    if !msg.serialized_entities().is_empty() || msg.updated_entries() == 0 {
        let mut lengths = msg.serialized_entities().to_vec();
        write_varint(&mut lengths, u32::try_from(writer.bits_written() - start)?);
        msg.serialized_entities = Some(lengths.into());
    }
    msg.entity_data = Some(writer.finish().into());
    msg.updated_entries = Some(msg.updated_entries() + 1);
    msg.max_entries = Some(msg.max_entries().max(new_id + 1));
    Ok(())
}

pub fn light_inject(
    demo: &[u8],
    donor: &[u8],
    snap: &serde_json::Value,
    new_id: i32,
) -> Result<(Vec<u8>, serde_json::Value)> {
    parse_snapshot(snap)?;
    let donor_hash = sha256_upper(donor).to_ascii_lowercase();
    ensure!(
        snap["donor_sha256"].as_str() == Some(donor_hash.as_str()),
        "snapshot is not bound to supplied donor; generate it with this tool"
    );
    let idx = index::DemoIndex::build(demo)?;
    let donor_idx = index::DemoIndex::build(donor)?;
    for cmd in [CMD_CLASS_INFO, CMD_SEND_TABLES] {
        let a = idx.frames.iter().find(|f| f.cmd == cmd).context("missing target schema")?;
        let b = donor_idx.frames.iter().find(|f| f.cmd == cmd).context("missing donor schema")?;
        ensure!(payload(demo, a)? == payload(donor, b)?, "donor and target schemas differ");
    }
    replay_light(demo, &idx, snap, new_id)
}

pub(crate) fn replay_light(demo:&[u8], idx:&index::DemoIndex, snap:&serde_json::Value, new_id:i32) -> Result<(Vec<u8>,serde_json::Value)> {
    let (mut light, baseline) = parse_snapshot(snap)?;
    ensure!((0..32768).contains(&new_id), "invalid reserved light index");
    let first_full = *idx.full_packets.first().context("target has no full checkpoint")?;
    let (builder, first) = checkpoint_tables(demo, &idx, first_full)?;
    let class = light.class;
    let schema = builder.classes.get(class as usize).context("snapshot class absent from target schema")?;
    ensure!(matches!(schema.name.as_str(), "COmniLight" | "CBarnLight" | "CRectLight"), "unsupported light class");
    // Resolve the path against the target schema. The human-readable JSON label is informational.
    for (key, bits) in &mut light.values {
        let (name, _) = decode_light_field(schema, key, bits, &builder.qf)?;
        if name == "m_nHierarchyId" {
            *bits = encode_varint(new_id as u32);
        }
    }
    let mut baseline_reader = Bitreader::new(&baseline);
    skip_entity_fields(&mut baseline_reader, &schema.serializer, &builder.qf, builder.huf, &mut Vec::new())
        .context("invalid light baseline")?;
    ensure!(baseline_reader.bits_remaining().is_some_and(|n| n < 8), "unexpected light baseline tail");
    let mut first_tables = first.snapshot;
    add_light_baseline(&mut first_tables, class, &baseline)?;
    let mut state = builder.empty_state();
    let mut tables = Tables::default();
    let mut scan = LightScan::default();
    let mut decoder = snap::raw::Decoder::new();
    let mut buffer = Vec::new();
    let mut out = Vec::with_capacity(demo.len());
    out.extend_from_slice(&demo[..HEADER_LEN]);
    let mut injected = Vec::new();
    let mut max_original = -1;
    let mut entity_packets = 0;
    let mut nondelta = 0;
    let mut offsets = BTreeMap::new();
    for frame in &idx.frames {
        let mut changed = None;
        if frame.cmd == CMD_STRING_TABLES {
            let raw = crate::frame::payload_into(demo, frame, &mut decoder, &mut buffer)?;
            let mut t = CDemoStringTables::decode(raw)?;
            state.tables(&t);
            tables.overlay(t.clone());
            add_light_baseline(&mut t, class, &baseline)?;
            changed = Some(t.encode_to_vec());
        } else if matches!(frame.cmd, CMD_PACKET | CMD_SIGNON_PACKET | CMD_FULL_PACKET) {
            let raw = crate::frame::payload_into(demo, frame, &mut decoder, &mut buffer)?;
            let mut full = None;
            let data = if frame.cmd == CMD_FULL_PACKET {
                let mut f = CDemoFullPacket::decode(raw)?;
                if let Some(t) = &mut f.string_table {
                    state.tables(t);
                    tables.overlay(t.clone());
                    add_light_baseline(t, class, &baseline)?;
                }
                full = Some(f);
                Cow::Borrowed(full.as_ref().and_then(|f| f.packet.as_ref()).map_or(&[][..], |p| p.data()))
            } else {
                demo_packet_data(raw)?
            };
            let mut edits = Vec::new();
            scan.visit(&data, &mut tables, &mut state, Capture::Metadata, |ordinal, mut msg, last, used, state| {
                ensure!(msg.entity_data().len() * 8 - used < 8, "unexpected entity packet tail");
                ensure!(last < new_id, "reserved light index is not above all source records");
                ensure!(!state.non_transmitted.contains(&new_id) && !state.alternate_baselines.contains_key(&new_id), "light index collision");
                if entity_packets == 0 {
                    // Synchronize class baselines before the first gameplay packet.
                    out.extend(frame_header(CMD_STRING_TABLES, false, frame.tick_raw, u32::try_from(first_tables.encoded_len())?));
                    first_tables.encode(&mut out)?;
                }
                max_original = max_original.max(last);
                entity_packets += 1;
                if !msg.legacy_is_delta() { nondelta += 1; }
                if !msg.legacy_is_delta() || frame.cmd == CMD_FULL_PACKET || entity_packets == 1 {
                    append_light(&mut msg, &light, new_id, last, used, &builder)?;
                    edits.push((ordinal, msg.encode_to_vec()));
                    injected.push(serde_json::json!({"frame":frame.index,"tick":frame.tick(),"full_checkpoint":frame.cmd==CMD_FULL_PACKET}));
                }
                Ok(())
            })?;
            if !edits.is_empty() {
                let mut messages = read_messages(&data)?;
                for (ordinal, bytes) in edits {
                    messages[ordinal].payload = bytes;
                }
                let replacement = Some(write_messages(&messages).into());
                if let Some(f) = &mut full {
                    f.packet.as_mut().context("missing checkpoint packet")?.data = replacement;
                } else {
                    let mut packet = CDemoPacket::decode(raw)?;
                    packet.data = replacement;
                    changed = Some(packet.encode_to_vec());
                }
            }
            if let Some(f) = full {
                changed = Some(f.encode_to_vec());
            }
        }
        if frame.frame_offset == u64::from(idx.header_file_info_offset)
            || frame.frame_offset == u64::from(idx.header_spawn_groups_offset)
        {
            offsets.insert(frame.frame_offset, u32::try_from(out.len())?);
        }
        if let Some(raw) = changed {
            let bytes = if frame.compressed { snap::raw::Encoder::new().compress_vec(&raw)? } else { raw };
            out.extend(frame_header(frame.cmd, frame.compressed, frame.tick_raw, u32::try_from(bytes.len())?));
            out.extend_from_slice(&bytes);
        } else {
            out.extend_from_slice(frame.bytes(demo));
        }
    }
    ensure!(entity_packets > 0, "no entity packets to inject");
    for (range, old) in [(8..12, idx.header_file_info_offset), (12..16, idx.header_spawn_groups_offset)] {
        let new = if old == 0 { 0 } else { *offsets.get(&(old as u64)).context("unmapped trailer pointer")? };
        out[range].copy_from_slice(&new.to_le_bytes());
    }
    let report = serde_json::json!({
        "new_entity": new_id, "class_id": class, "maximum_original_record": max_original,
        "entity_packets": entity_packets, "non_delta_packets": nondelta,
        "injected": injected, "output_bytes": out.len(),
    });
    Ok((out, report))
}

#[cfg(test)]
mod release_light_tests {
    use super::*;
    fn snapshot() -> serde_json::Value {
        serde_json::json!({"class_id":1,"serial":1,"unknown":0,"baseline":[],
            "fields":[{"path":[0],"bytes":[1],"bit_len":1}]})
    }
    #[test]
    fn malformed_snapshots_fail_before_demo_processing() {
        assert!(parse_snapshot(&snapshot()).is_ok());
        let mut value = snapshot();
        value["serial"] = serde_json::json!(1 << 17);
        assert!(light_inject(&[], &[], &value, 2047).is_err());
        let mut value = snapshot();
        value["fields"][0]["bit_len"] = serde_json::json!(9);
        assert!(light_inject(&[], &[], &value, 2047).is_err());
        let mut value = snapshot();
        value["fields"][0]["path"] = serde_json::json!([-1]);
        assert!(parse_snapshot(&value).is_err());
        let mut value = snapshot();
        let duplicate = value["fields"][0].clone();
        value["fields"].as_array_mut().unwrap().push(duplicate);
        assert!(parse_snapshot(&value).is_err());
    }
    #[test]
    fn snapshots_from_another_donor_are_rejected_before_decoding() {
        let mut value = snapshot();
        value["donor_sha256"] = serde_json::json!("0".repeat(64));
        let error = light_inject(&[], b"different donor", &value, 2047).unwrap_err();
        assert!(error.to_string().contains("supplied donor"));
    }
}
