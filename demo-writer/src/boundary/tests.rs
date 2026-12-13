use super::*;

#[test]
fn overlay_uses_wire_topology_and_detects_a_restart_on_the_final_tick() {
    use crate::poserecipe::{append_sample_payload, encode_topology, Task, Topology};
    let blob = encode_topology(&Topology {
        count_bits: 1, tasks: vec![Task { type_id: 1, deps: vec![] }],
    }).unwrap();
    let topology = FieldWrite {
        tick: 1, entity: 2, class_id: 0, serial: 1, schema_type: None,
        name: "Slot.m_topology".into(), path: vec![9, 32, 0, 0],
        value: format!("Binary({blob:?})"), bits: encode_binary_block(&blob),
    };
    let active = FieldWrite {
        name: "Pawn.m_nSerializePoseRecipeAG2ActiveSlot".into(),
        path: vec![9, 34], value: "U32(0)".into(), bits: encode_varint(0),
        ..topology.clone()
    };
    let mut writes = vec![topology, active];
    for (tick, time) in [(1, 300), (2, 10)] {
        let mut payload = [0u8; 8];
        append_sample_payload(&mut payload, 32, 17, time).unwrap();
        for (i, byte) in payload.into_iter().enumerate() {
            writes.push(FieldWrite {
                tick, name: "Pawn.m_SerializePoseRecipeAG2Dynamic".into(),
                path: vec![9, 33, i as i32], value: format!("U32({byte})"),
                bits: encode_varint(byte.into()), ..writes[0].clone()
            });
        }
    }
    let (decoded, restarts) = crate::suppress::pose_restarts(&writes);
    assert_eq!(decoded, [1, 2]);
    assert_eq!(restarts.len(), 1);
    assert_eq!((restarts[0].0, restarts[0].1.clip, restarts[0].1.was), (2, 17, Some(300)));
}

#[test]
fn sparse_overlay_holds_only_time_bits_then_restores_the_latest_source() {
    use crate::poserecipe::{append_sample_payload, encode_topology, Task, Topology};

    let builder = BoundaryBuilder {
        classes: vec![], qf: QfMapper { idx: 0, map: Default::default() },
        huf: &[], stateful: Vec::new(), checkpoints: BTreeMap::new(),
    };
    let mut editor = EntityEditor::new(&builder, EntityEdit {
        overlay_clip: BTreeMap::from([(2, BTreeMap::from([(100, 17)]))]),
        from_tick: 0, to_tick: 150, ..Default::default()
    });
    editor.seed_entities(&[(2, 0, 1)]);
    let tracker = editor.poses.entry(2).or_default();
    tracker.set_topology(0, encode_topology(&Topology {
        count_bits: 1, tasks: vec![Task { type_id: 1, deps: vec![] }],
    }).unwrap());
    tracker.set_active(0);
    let mut source = [0xa5; 8];
    append_sample_payload(&mut source, 32, 17, 1).unwrap();
    let path = |i: usize| SmallPath::from_slice(&[9, 33, i as i32]);
    for (i, &value) in source.iter().enumerate() {
        tracker.set_byte(i, value);
        editor.overlays.entry(2).or_default().paths.insert(i, path(i));
        editor.state.entities.get_mut(&2).unwrap().values.insert(path(i), encode_varint(value.into()));
    }
    let mut fields = Vec::new();
    editor.pin_overlays(2, 97, &mut fields).unwrap();
    assert!(fields.is_empty());

    // One missing path prevents the entire unaligned time rewrite.
    editor.overlays.get_mut(&2).unwrap().paths.remove(&6);
    editor.pin_overlays(2, 98, &mut fields).unwrap();
    assert!(fields.is_empty());
    assert_eq!(editor.stats.overlays_missed, 1);
    editor.overlays.get_mut(&2).unwrap().paths.insert(6, path(6));

    fields.push((path(6).to_vec(), encode_varint(0)));
    editor.pin_overlays(2, 98, &mut fields).unwrap();
    assert_eq!(fields.iter().map(|(p, _)| p[2]).collect::<Vec<_>>(), [5, 6, 7]);
    let mut pinned = source;
    append_sample_payload(&mut pinned, 32, 17, 65535).unwrap();
    assert_eq!(editor.poses[&2].payload(), pinned);

    // A later sparse update replaces a single byte of the hidden clock.
    source[6] = 23;
    fields.clear();
    editor.update_pose(2, 124, &[(0, PoseWrite::Byte { index: 6, value: 23 })]).unwrap();
    editor.state.entities.get_mut(&2).unwrap().values.insert(path(6), encode_varint(23));
    editor.pin_overlays(2, 124, &mut fields).unwrap();
    assert_eq!(editor.poses[&2].payload(), pinned);
    assert_eq!(fields.len(), 1);
    fields.clear();
    editor.update_pose(2, 125, &[]).unwrap();
    editor.pin_overlays(2, 125, &mut fields).unwrap();
    assert_eq!(editor.poses[&2].payload(), source);
    assert_eq!(fields.len(), 3);
    for (key, bits) in fields {
        assert!(bits == encode_varint(source[key[2] as usize].into()));
    }
}

#[test]
fn suppression_rebuilds_deferred_neighbors_after_the_edit_window() {
    use parser::first_pass::sendtables::ValueField;

    let huf = crate::rounds::shared_huffman_table().as_slice();
    let builder = BoundaryBuilder {
        classes: vec![Class {
            class_id: 0,
            name: "Test".into(),
            serializer: Serializer {
                name: "Test".into(),
                fields: vec![Field::Value(ValueField {
                    name: "m_iClip1".into(), full_name: "Test.m_iClip1".into(),
                    decoder: Decoder::UnsignedDecoder, schema_type: None, should_parse: true,
                    prop_id: 0, vec_depth: None, collect_vec: false, vec_bytes: false,
                })],
            },
        }],
        qf: QfMapper { idx: 0, map: Default::default() },
        huf, stateful: Vec::new(), checkpoints: BTreeMap::new(),
    };
    let edit = EntityEdit {
        targets: BTreeMap::from([(4, Vec::new())]),
        from_tick: 10, to_tick: 10, ..Default::default()
    };
    let mut full = EntityEditor::new(&builder, edit.clone());
    let mut fast = EntityEditor::for_suppression(&builder, edit);
    for editor in [&mut full, &mut fast] {
        editor.seed_entities(&[(2, 0, 0), (4, 0, 0), (9, 0, 0)]);
    }
    // The edit at 10 changes the count at 11. Preserve both unaligned
    // neighbors in that packet, then let the reload cancel the correction.
    for (tick, count, changed) in [(9, 8, false), (10, 7, true), (11, 6, true), (12, 9, false)] {
        let mut writer = BitWriter::new();
        for (gap, value) in [(2, 173), (1, count), (4, 13885)] {
            writer.write_u_bit_var(gap);
            writer.write_nbits(0, 2);
            encode_paths(&mut writer, [&[0]].into_iter(), huf).unwrap();
            writer.write_varint(value);
        }
        let packet = CsvcMsgPacketEntities {
            updated_entries: Some(3), entity_data: Some(writer.finish().into()),
            serialized_entities: Some(Default::default()), ..Default::default()
        }.encode_to_vec();
        let expected = full.packet_entities_slice_with_packet_end(&packet, tick, true).unwrap();
        let actual = fast.packet_entities_slice_with_packet_end(&packet, tick, true).unwrap();
        assert_eq!(actual.is_some(), changed);
        assert_eq!(actual, expected);
    }
    assert_eq!(fast.stats.identity_checks, 2);
    assert_eq!(fast.stats.identity_failures, 0);
}

#[test]
fn spin_yaw_preserves_half_turn_sign_and_wraps_multiple_turns() {
    assert_eq!(spin_yaw_at(3, 180.0), 180.0);
    assert_eq!(spin_yaw_at(3, -180.0), -180.0);
    assert_eq!(spin_yaw_at(9, 120.0), 0.0);
    assert_eq!(spin_yaw_at(1, 181.0), -179.0);
    assert_eq!(spin_yaw_at(1, -181.0), 179.0);
}

#[test]
fn scheduled_bools_roundtrip_exactly_one_bit_through_actual_decoder() {
    let qf = QfMapper { idx: 0, map: Default::default() };
    for value in [false, true] {
        let bits = encode_scheduled_bool(value, &Decoder::BooleanDecoder).unwrap();
        assert_eq!(bits.len, 1);
        assert_eq!(bits.bytes.as_slice(), &[u8::from(value)]);
        let mut reader = Bitreader::new(&bits.bytes);
        let before = reader.bits_remaining().unwrap();
        assert!(matches!(reader.decode(&Decoder::BooleanDecoder, &qf).unwrap(),
            Variant::Bool(actual) if actual == value));
        assert_eq!(before - reader.bits_remaining().unwrap(), 1);
        assert_eq!(reader.read_nbits(7).unwrap(), 0);
    }
}

#[test]
fn scheduled_bools_reject_non_boolean_schema_decoders() {
    for decoder in [
        Decoder::UnsignedDecoder, Decoder::Unsigned64Decoder, Decoder::BaseDecoder,
        Decoder::CentityHandleDecoder, Decoder::NoscaleDecoder, Decoder::SignedDecoder,
        Decoder::StringDecoder, Decoder::FloatSimulationTimeDecoder,
        Decoder::QuantalizedFloatDecoder(0),
    ] {
        for value in [false, true] {
            assert!(encode_scheduled_bool(value, &decoder).is_err());
        }
    }
}

#[test]
fn scheduled_strings_roundtrip_through_the_actual_decoder() {
    for value in ["", "active_weapon", "weapon_é"] {
        let bits = encode_scheduled_string(value).unwrap();
        let mut reader = Bitreader::new(&bits.bytes);
        assert_eq!(reader.read_string().unwrap(), value);
        assert_eq!(bits.len, (value.len() + 1) * 8);
    }
}

#[test]
fn scheduled_strings_roundtrip_without_byte_alignment() {
    let bits = encode_scheduled_string("active_weapon").unwrap();
    let mut writer = BitWriter::new();
    writer.write_nbits(5, 3);
    writer.write_bytes(&bits.bytes);
    writer.write_nbits(6, 3);
    let bytes = writer.finish();
    let mut reader = Bitreader::new(&bytes);
    assert_eq!(reader.read_nbits(3).unwrap(), 5);
    assert_eq!(reader.read_string().unwrap(), "active_weapon");
    assert_eq!(reader.read_nbits(3).unwrap(), 6);
}

#[test]
fn scheduled_strings_reject_nul_and_excessive_byte_length() {
    assert!(encode_scheduled_string("active\0weapon").is_err());
    assert!(encode_scheduled_string(&"é".repeat(513)).is_err());
    assert!(encode_scheduled_string(&"a".repeat(1024)).is_ok());
}

fn audit_query(tick: i32, entity_id: i32, class_id: u32, serial: u32) -> EntityFieldAuditQuery {
    EntityFieldAuditQuery {
        tick,
        entity_id,
        class_id,
        serial,
        field_paths: vec![vec![1]],
    }
}

fn audit_entity(class: u32, serial: u32) -> Entity {
    Entity {
        class,
        serial,
        unknown: 0,
        values: BTreeMap::new(),
    }
}

#[test]
fn entity_field_audit_includes_unchanged_resident_at_next_packet_tick() {
    let query = audit_query(34, 368, 73, 420);
    let mut entities = ahash::AHashMap::new();
    entities.insert(368, audit_entity(73, 420));

    assert!(matching_entity_field_audits(&[query.clone()], &entities, 34, false).is_empty());
    let queries = [query];
    let matches = matching_entity_field_audits(&queries, &entities, 34, true);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].1.serial, 420);
}

#[test]
fn entity_field_audit_rejects_deleted_and_reused_entity_indices() {
    let query = audit_query(34, 368, 73, 420);
    let entities = ahash::AHashMap::new();
    assert!(matching_entity_field_audits(&[query.clone()], &entities, 34, true).is_empty());

    let mut entities = ahash::AHashMap::new();
    entities.insert(368, audit_entity(73, 421));
    assert!(matching_entity_field_audits(&[query.clone()], &entities, 34, true).is_empty());
    entities.insert(368, audit_entity(74, 420));
    assert!(matching_entity_field_audits(&[query], &entities, 34, true).is_empty());
}

#[test]
fn entity_field_audit_reads_values_after_final_packet_updates() {
    let query = audit_query(34, 368, 73, 420);
    let mut entities = ahash::AHashMap::new();
    let mut current = audit_entity(73, 420);
    current.values.insert(
        SmallPath::from_slice(&[1]),
        Bits {
            bytes: smallvec::smallvec![0x2a],
            len: 8,
        },
    );
    entities.insert(368, current);

    let queries = [query];
    let matches = matching_entity_field_audits(&queries, &entities, 34, true);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].1.values.get(&SmallPath::from_slice(&[1])).unwrap().bytes.as_slice(), &[0x2a]);
}

#[test]
fn scheduled_u64_preserves_varint_boundaries_without_narrowing() {
    let qf = QfMapper {
        idx: 0,
        map: Default::default(),
    };
    for value in [
        0,
        1,
        127,
        128,
        u32::MAX as u64,
        u32::MAX as u64 + 1,
        1u64 << 63,
        u64::MAX,
    ] {
        let bits = encode_scheduled_u64(value, &Decoder::Unsigned64Decoder).unwrap();
        assert_eq!(
            decode_stored_u64(&bits, &Decoder::Unsigned64Decoder, &qf).unwrap(),
            value
        );
    }
}

#[test]
fn scheduled_u64_rejects_other_schema_decoders() {
    for decoder in [
        Decoder::UnsignedDecoder,
        Decoder::BaseDecoder,
        Decoder::CentityHandleDecoder,
        Decoder::NoscaleDecoder,
    ] {
        assert!(encode_scheduled_u64(1, &decoder).is_err());
    }
}

#[test]
fn scheduled_time_ticks_preserve_exact_varint_wire_values() {
    for (value, expected) in [
        (0, vec![0x00]),
        (23356, vec![0xbc, 0xb6, 0x01]),
        (114171, vec![0xfb, 0xfb, 0x06]),
        (u32::MAX, vec![0xff, 0xff, 0xff, 0xff, 0x0f]),
    ] {
        let bits =
            encode_scheduled_time_ticks(value, &Decoder::FloatSimulationTimeDecoder).unwrap();
        assert_eq!(bits.bytes.as_slice(), expected.as_slice());
        assert_eq!(bits.len, expected.len() * 8);
        let mut reader = Bitreader::new(&bits.bytes);
        assert_eq!(reader.read_varint().unwrap(), value);
        assert_eq!(reader.bits_remaining().unwrap(), 0);
    }
}

#[test]
fn scheduled_time_ticks_reject_non_time_schema_decoders() {
    for decoder in [
        Decoder::UnsignedDecoder,
        Decoder::Unsigned64Decoder,
        Decoder::BaseDecoder,
        Decoder::CentityHandleDecoder,
        Decoder::NoscaleDecoder,
        Decoder::SignedDecoder,
    ] {
        assert!(encode_scheduled_time_ticks(23356, &decoder).is_err());
    }
}

#[test]
fn baseline_stored_model_handle_satisfies_only_its_exact_manifest_guard() {
    let baseline_model_handle = 0x00a1_b2c3_d4e5_u64;
    let encoded = encode_varint_u64(baseline_model_handle);
    let qf = QfMapper {
        idx: 0,
        map: Default::default(),
    };
    let decoded = decode_stored_u64(&encoded, &Decoder::Unsigned64Decoder, &qf).unwrap();
    assert_eq!(decoded, baseline_model_handle);
    assert!(model_handle_matches_guard(
        Some(decoded),
        baseline_model_handle
    ));
    assert!(!model_handle_matches_guard(
        Some(decoded),
        baseline_model_handle ^ 1
    ));
}

#[test]
fn create_schedule_matches_every_exact_copy_but_never_an_absent_or_reused_serial() {
    let row = ScheduledFieldWrite {
        tick: 1550,
        entity_id: 341,
        class_id: 195,
        serial: 632,
        field_path: SmallPath::from_slice(&[101]),
        value: ScheduledScalar::U32(11),
    };
    // Ordinary packet and FullPacket checkpoint entries are two views of the
    // same extant create; each must qualify independently.
    assert!(scheduled_create_copy_matches(&row, 1550, 341, 195, 632));
    assert!(scheduled_create_copy_matches(&row, 1550, 341, 195, 632));
    // A numerically reused entity index is a different lifetime, and an absent
    // entity has no create entry to match at all.
    assert!(!scheduled_create_copy_matches(&row, 1550, 341, 195, 633));
    assert!(!scheduled_create_copy_matches(&row, 1550, 341, 196, 632));
    assert!(!scheduled_create_copy_matches(&row, 1551, 341, 195, 632));
    assert!(!scheduled_create_copy_matches(&row, 1550, 342, 195, 632));
}

#[test]
fn create_only_schedule_targets_create_copy_and_preserves_same_tick_delta() {
    // A same-tick ordinary delta may legitimately write the same field after
    // the create. Create-only repairs must land on extant create copies and
    // leave that delta to the original stream unchanged.
    assert!(scheduled_write_targets_entry(false, true, 2));
    assert!(!scheduled_write_targets_entry(false, true, 0));
    assert!(!scheduled_write_targets_entry(false, true, 1));
    // Existing modes retain their established delta and opt-in create rules.
    assert!(scheduled_write_targets_entry(false, false, 0));
    assert!(!scheduled_write_targets_entry(false, false, 2));
    assert!(scheduled_write_targets_entry(true, false, 2));
}

fn graft_pool_test_tick(
    inherited: Vec<(Vec<i32>, Bits)>,
    desired: &[Vec<u8>],
    previous: &mut Option<Vec<Vec<u8>>>,
    checkpoint: bool,
    cached: &mut BTreeMap<Vec<i32>, Bits>,
) -> Vec<(Vec<i32>, Bits)> {
    let mut kept = inherited;
    observe_slot_pool_input(previous, &kept, 12, 58, checkpoint);
    let mut writes = slot_pool_writes(
        desired,
        if checkpoint {
            None
        } else {
            previous.as_deref()
        },
        12,
        58,
    );
    // Same authored dynamic and active-slot writes as the slot-stream branch.
    writes.push((vec![12, 59], encode_varint(4)));
    writes.extend((0..4).map(|i| (vec![12, 59, i], encode_varint(42 + i as u32))));
    writes.push((vec![12, 60], encode_varint(1)));
    for (path, bits) in writes {
        if path == [12, 58] || path == [12, 59] {
            let len = if path[1] == 58 { desired.len() } else { 4 };
            prune_vector_delta(&mut kept, &path, len);
        }
        if let Some(old) = kept.iter_mut().find(|(p, _)| *p == path) {
            old.1 = bits;
        } else {
            kept.push((path, bits));
        }
    }
    kept.sort_by(|a, b| a.0.cmp(&b.0));
    // Decode the outgoing wire, not the desired table, into resident state.
    let huf = create_huffman_lookup_table().to_vec();
    let mut writer = BitWriter::new();
    encode_paths(&mut writer, kept.iter().map(|(p, _)| p), &huf).unwrap();
    for (_, value) in &kept {
        append_bits(&mut writer, value);
    }
    let wire = writer.finish();
    let mut reader = Bitreader::new(&wire);
    let fps = paths(&mut reader, &huf).unwrap();
    for fp in fps {
        let path = fp.path[..=fp.last].to_vec();
        let value = if path.starts_with(&[12, 58]) && path.len() == 4 {
            let len = reader.read_varint().unwrap() as usize;
            let bytes = (0..len)
                .map(|_| reader.read_nbits(8).unwrap() as u8)
                .collect::<Vec<_>>();
            encode_binary_block(&bytes)
        } else {
            let value = reader.read_varint().unwrap();
            if path == [12, 58] || path == [12, 59] {
                cached.retain(|child, _| vector_child_in_bounds(child, &path, value as usize));
            }
            encode_varint(value)
        };
        cached.insert(path, value);
    }
    *previous = Some(desired.to_vec());
    kept
}

#[test]
fn unchanged_scheduled_pool_overrides_inherited_old_graft_and_checkpoint() {
    let desired = vec![vec![0xb1, 0xb2], vec![0xb3]];
    for checkpoint in [false, true] {
        let mut previous = None;
        let mut cached = BTreeMap::new();
        graft_pool_test_tick(Vec::new(), &desired, &mut previous, false, &mut cached);
        // The second scheduled tick asks for the same B table, but the base
        // demo contains an old A pool delta (including an oversized tail).
        let old = vec![
            (vec![12, 58], encode_varint(3)),
            (vec![12, 58, 0, 0], encode_binary_block(&[0xa1])),
            (vec![12, 58, 1, 0], encode_binary_block(&[0xa2])),
            (vec![12, 58, 2, 0], encode_binary_block(&[0xa3])),
            (vec![12, 59], encode_varint(8)),
            (vec![12, 59, 7], encode_varint(99)),
            (vec![12, 60], encode_varint(2)),
            (vec![99], encode_varint(123)),
        ];
        let emitted =
            graft_pool_test_tick(old, &desired, &mut previous, checkpoint, &mut cached);
        assert!(cached[&vec![12, 58]] == encode_varint(2));
        assert_eq!(
            binary_block(&cached[&vec![12, 58, 0, 0]]),
            Some(desired[0].clone())
        );
        assert_eq!(
            binary_block(&cached[&vec![12, 58, 1, 0]]),
            Some(desired[1].clone())
        );
        assert!(!cached.contains_key(&vec![12, 58, 2, 0]));
        assert!(cached[&vec![12, 59]] == encode_varint(4));
        assert!(!cached.contains_key(&vec![12, 59, 7]));
        assert!(cached[&vec![12, 60]] == encode_varint(1));
        assert!(cached[&vec![99]] == encode_varint(123));
        assert!(emitted
            .iter()
            .any(|(p, b)| *p == [12, 58] && *b == encode_varint(2)));
        assert_eq!(previous, Some(desired.clone()));
    }
}

#[test]
fn unscheduled_pool_write_invalidates_cache_without_editing_input() {
    let desired = vec![vec![0xb1], vec![0xb2]];
    let mut previous = Some(desired.clone());
    let inherited = vec![(vec![12, 58, 0, 0], encode_binary_block(&[0xa1]))];
    let before = inherited.clone();
    // Observation also runs on a selected pawn's unscheduled updates, but
    // authoring remains behind the existing exact tick/class/serial guard.
    observe_slot_pool_input(&mut previous, &inherited, 12, 58, false);
    assert!(inherited == before);
    assert_eq!(previous, None);
    let next = slot_pool_writes(&desired, previous.as_deref(), 12, 58);
    assert_eq!(next.len(), 3); // complete B pool, even with no new incoming delta
    let mut other = Some(desired.clone());
    observe_slot_pool_input(&mut other, &inherited, 9, 32, false);
    assert_eq!(other, Some(desired));
}

#[test]
fn unscheduled_checkpoint_without_pool_delta_invalidates_cache() {
    let desired = vec![vec![0xb1], vec![0xb2]];
    let mut previous = Some(desired.clone());
    observe_slot_pool_input(&mut previous, &[], 12, 58, true);
    assert_eq!(previous, None);
    let next = slot_pool_writes(&desired, previous.as_deref(), 12, 58);
    assert_eq!(next.len(), 3);
}

#[test]
fn pose_vector_shrink_prunes_same_packet_children_on_the_wire() {
    // The original update contains all 96 bytes. Replacing only its size and
    // first 64 values used to leave 32 illegal children in the same delta.
    let vector = vec![12, 59];
    let mut fields = vec![(vector.clone(), encode_varint(64))];
    fields.extend((0..96).map(|i| (vec![12, 59, i], encode_varint(i as u32))));
    fields.push((vec![12, 60], encode_varint(7)));
    prune_vector_delta(&mut fields, &vector, 64);
    let huf = create_huffman_lookup_table().to_vec();
    let mut writer = BitWriter::new();
    writer.write_u_bit_var(152);
    writer.write_nbits(0, 2); // entity update
    encode_paths(&mut writer, fields.iter().map(|(p, _)| p), &huf).unwrap();
    for (_, value) in &fields {
        append_bits(&mut writer, value);
    }
    let message = CsvcMsgPacketEntities {
        updated_entries: Some(1),
        entity_data: Some(writer.finish().into()),
        ..Default::default()
    };
    let encoded = message.encode_to_vec();
    let decoded = CsvcMsgPacketEntities::decode(encoded.as_slice()).unwrap();
    let mut reader = Bitreader::new(decoded.entity_data());
    assert_eq!(reader.read_u_bit_var().unwrap(), 152);
    assert_eq!(reader.read_nbits(2).unwrap(), 0);
    let decoded_paths = paths(&mut reader, &huf).unwrap();
    let mut length = None;
    let mut child_count = 0;
    for fp in decoded_paths {
        let path = &fp.path[..=fp.last];
        let value = reader.read_varint().unwrap();
        if path == vector {
            length = Some(value);
        } else if path.starts_with(&vector) {
            assert!(
                (path[2] as u32) < length.unwrap(),
                "native out-of-bounds child"
            );
            assert_eq!(path[2] as u32, value);
            child_count += 1;
        } else {
            assert_eq!(path, &[12, 60]);
            assert_eq!(value, 7);
        }
    }
    assert_eq!(length, Some(64));
    assert_eq!(child_count, 64);
}

#[test]
fn topology_vector_shrink_removes_nested_children_but_keeps_siblings() {
    let mut fields = vec![
        (vec![12, 58], encode_varint(1)),
        (vec![12, 58, 0, 0], encode_binary_block(&[1, 2])),
        (vec![12, 58, 1, 0], encode_binary_block(&[3, 4])),
        (vec![12, 59, 95], encode_varint(17)),
    ];
    prune_vector_delta(&mut fields, &[12, 58], 1);
    assert_eq!(
        fields.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(),
        vec![vec![12, 58], vec![12, 58, 0, 0], vec![12, 59, 95]]
    );
    prune_vector_delta(&mut fields, &[12, 58], 0);
    assert_eq!(fields.len(), 2);
    prune_vector_delta(&mut fields, &[12, 59], 128);
    assert_eq!(fields.len(), 2); // expansion must preserve existing values
}

#[test]
fn checkpoint_scan_preserves_order_across_parallel_chunks() {
    let packet = |kind, byte| CDemoPacket {
        data: Some(write_messages(&[NetMessage { msg_type: kind, payload: vec![byte] }]).into()),
    }.encode_to_vec();
    let full = |flags| CDemoFullPacket {
        string_table: Some(CDemoStringTables {
            tables: vec![csgoproto::c_demo_string_tables::TableT {
                table_name: Some("example".into()),
                table_flags: Some(flags),
                ..Default::default()
            }],
            ..Default::default()
        }),
        ..Default::default()
    }.encode_to_vec();
    for padding in [0, 1021] {
        let mut demo = MAGIC.to_vec();
        demo.resize(HEADER_LEN, 0);
        let mut push = |cmd, payload: &[u8]| {
            demo.extend(frame_header(cmd, false, 1, payload.len() as u32));
            demo.extend(payload);
        };
        push(CMD_SIGNON_PACKET, &packet(6, 0));
        push(CMD_FULL_PACKET, &full(1));
        for _ in 0..padding {
            push(CMD_SYNC_TICK, &[]);
        }
        push(CMD_PACKET, &packet(6, 1));
        push(CMD_PACKET, &packet(8, 2));
        push(CMD_PACKET, &packet(55, 3));
        push(CMD_FULL_PACKET, &full(2));
        // An unreadable later packet must not be visited for these windows.
        push(CMD_PACKET, &[0xff]);
        let idx = index::DemoIndex::build(&demo).unwrap();
        let needed = BTreeSet::from([1, 5 + padding]);
        let schema = BoundaryBuilder {
            classes: vec![], qf: QfMapper { idx: 0, map: Default::default() },
            huf: &[], stateful: Vec::new(), checkpoints: BTreeMap::new(),
        };
        let builder = BoundaryBuilder::new_for_checkpoints_with_schema(
            schema, &demo, &idx, Some(&needed),
        ).unwrap();
        let first = &builder.checkpoints[&1];
        let last = &builder.checkpoints[&(5 + padding)];
        assert_eq!((first.stateful_len, last.stateful_len), (0, 2));
        assert_eq!(first.tables.snapshot.tables[0].table_flags, Some(1));
        assert_eq!(last.tables.snapshot.tables[0].table_flags, Some(2));
        let messages: Vec<_> = builder.stateful.iter().map(|m| (m.msg_type, m.payload[0])).collect();
        assert_eq!(messages, [(6, 1), (8, 2)]);
    }
}

#[test]
fn empty_checkpoint_snapshot_preserves_signon_instancebaseline() {
    let classes = [];
    let qf = QfMapper {
        idx: 0,
        map: Default::default(),
    };
    let huf = [];
    let mut state = State::new(&classes, &qf, &huf);
    let table = |data: u8| CDemoStringTables {
        tables: vec![csgoproto::c_demo_string_tables::TableT {
            table_name: Some("instancebaseline".into()),
            items: vec![csgoproto::c_demo_string_tables::ItemsT {
                str: Some("45".into()),
                data: Some(vec![data].into()),
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    state.tables(&table(7));
    assert_eq!(state.baseline(421, 45).unwrap(), Some(&[7][..]));
    state.tables(&CDemoStringTables::default());
    assert_eq!(state.baseline(421, 45).unwrap(), Some(&[7][..]));
    state.tables(&table(9));
    assert_eq!(state.baseline(421, 45).unwrap(), Some(&[9][..]));
}

#[test]
fn a_binary_block_round_trips_at_every_length_that_changes_the_varint() {
    // Lengths either side of the one and two byte varint boundary, plus a real topology blob,
    // because appending a task is precisely the case where the blob grows across that edge.
    let topology: &[u8] = &[
        0x15, 0x43, 0x08, 0x27, 0x88, 0x70, 0x06, 0x39, 0xa0, 0x84, 0x70, 0x0e, 0x42, 0x26,
        0x05, 0xa5, 0x56, 0x40, 0xac, 0x39, 0x57, 0x1e,
    ];
    let mut cases: Vec<Vec<u8>> = vec![
        vec![],
        vec![0xff],
        vec![7; 126],
        vec![7; 127],
        vec![7; 128],
        vec![7; 300],
        topology.to_vec(),
    ];
    // And one longer than any real blob, to be sure the length prefix is not assumed single byte.
    cases.push(vec![0xab; 1000]);

    for blob in cases {
        let bits = encode_binary_block(&blob);
        assert_eq!(
            bits.len,
            bits.bytes.len() * 8,
            "bit count disagrees with bytes"
        );
        assert_eq!(
            binary_block(&bits).as_deref(),
            Some(blob.as_slice()),
            "round trip failed at length {}",
            blob.len()
        );
    }
}

#[test]
fn restoring_alternates_keeps_live_overrides_and_entity_data() {
    let mut packet = CsvcMsgPacketEntities {
        entity_data: Some(vec![1, 2, 3].into()),
        alternate_baselines: vec![csgoproto::csvc_msg_packet_entities::AlternateBaselineT {
            entity_index: Some(98),
            baseline_index: Some(42),
        }],
        ..Default::default()
    };
    restore_alternates(&mut packet, &BTreeMap::from([(98, 37), (203, 34)]));
    assert_eq!(packet.entity_data(), &[1, 2, 3]);
    assert_eq!(
        packet
            .alternate_baselines
            .iter()
            .map(|b| (b.entity_index(), b.baseline_index()))
            .collect::<Vec<_>>(),
        [(98, 42), (203, 34)]
    );
}

#[test]
fn network_create_baseline_survives_unrelated_checkpoint_and_changes_on_update() {
    let mut bits = BitWriter::new();
    bits.write_nbits(1, 1); // sequential slot zero
    bits.write_nbits(1, 1); // key present
    bits.write_nbits(0, 1); // literal key
    for byte in b"45\0" { bits.write_nbits(*byte as u32, 8); }
    bits.write_nbits(1, 1); // data present
    bits.write_nbits(1, 17); // one byte
    bits.write_nbits(7, 8);
    let create = csgoproto::CsvcMsgCreateStringTable {
        name: Some("instancebaseline".into()), num_entries: Some(1),
        string_data: Some(bits.finish().into()), ..Default::default()
    };
    let mut tables = Tables::default();
    tables.message(&NetMessage { msg_type: 44, payload: create.encode_to_vec() }).unwrap();
    assert_eq!(tables.snapshot.tables[0].items[0].str(), "45");
    assert_eq!(tables.snapshot.tables[0].items[0].data(), &[7]);
    tables.overlay(CDemoStringTables { tables: vec![csgoproto::c_demo_string_tables::TableT {
        table_name: Some("unrelated".into()), ..Default::default()
    }], ..Default::default() });
    assert_eq!(tables.snapshot.tables.iter().find(|t| t.table_name() == "instancebaseline").unwrap().items[0].data(), &[7]);

    let mut update_bits = BitWriter::new();
    update_bits.write_nbits(1, 1); // slot zero
    update_bits.write_nbits(0, 1); // keep prior key
    update_bits.write_nbits(1, 1); // data present
    update_bits.write_nbits(1, 17);
    update_bits.write_nbits(9, 8);
    let update = csgoproto::CsvcMsgUpdateStringTable { table_id: Some(0), num_changed_entries: Some(1),
        string_data: Some(update_bits.finish().into()) };
    tables.message(&NetMessage { msg_type: 45, payload: update.encode_to_vec() }).unwrap();
    let item = &tables.snapshot.tables.iter().find(|t| t.table_name() == "instancebaseline").unwrap().items[0];
    assert_eq!(item.str(), "45");
    assert_eq!(item.data(), &[9]);
}

#[test]
fn string_table_explicit_indices_are_absolute_and_values_can_omit_keys() {
    let mut tables = Tables::default();
    tables.formats.push(TableFormat {
        name: Some("instancebaseline".into()),
        ..Default::default()
    });
    tables
        .snapshot
        .tables
        .push(csgoproto::c_demo_string_tables::TableT {
            table_name: Some("instancebaseline".into()),
            items: (0..4)
                .map(|i| csgoproto::c_demo_string_tables::ItemsT {
                    str: Some(i.to_string()),
                    data: Some(vec![i as u8].into()),
                })
                .collect(),
            ..Default::default()
        });
    let mut bits = BitWriter::new();
    // Absolute index 3, followed by absolute index 1; each retains its key.
    for (index, value) in [(3, 99), (1, 42)] {
        bits.write_nbits(0, 1);
        bits.write_varint(index - 1);
        bits.write_nbits(0, 1);
        bits.write_nbits(1, 1);
        bits.write_nbits(1, 17);
        bits.write_nbits(value, 8);
    }
    let update = csgoproto::CsvcMsgUpdateStringTable {
        table_id: Some(0),
        num_changed_entries: Some(2),
        string_data: Some(bits.finish().into()),
    };
    tables
        .message(&NetMessage {
            msg_type: 45,
            payload: update.encode_to_vec(),
        })
        .unwrap();
    let items = &tables.snapshot.tables[0].items;
    assert_eq!(items.len(), 4);
    assert_eq!(items[3].str(), "3");
    assert_eq!(items[3].data(), &[99]);
    assert_eq!(items[1].str(), "1");
    assert_eq!(items[1].data(), &[42]);
    assert_eq!(items[2].data(), &[2]);
}

#[test]
fn entity_record_bounds_are_checked_before_allocation_or_indexing() {
    assert_eq!(next_entity_id(-1, 32767).unwrap(), 32767);
    assert!(next_entity_id(32767, 0).is_err());
    assert!(next_entity_id(-1, u32::MAX).is_err());
    let qf = QfMapper { idx: 0, map: Default::default() };
    let mut state = State::new(&[], &qf, &[]);
    for count in [-1, 32769] {
        let msg = CsvcMsgPacketEntities { updated_entries: Some(count), ..Default::default() };
        assert!(state.apply_packet(&msg, Capture::Metadata, &mut Vec::new()).is_err());
    }
    assert!(state.read_class(&mut Bitreader::new(&[0]), 1).is_err());
}

#[test]
fn metadata_scan_reports_exact_unpadded_append_position() {
    let qf = QfMapper { idx: 0, map: Default::default() };
    let mut state = State::new(&[], &qf, &[]);
    let mut writer = BitWriter::new();
    writer.write_u_bit_var(23);
    writer.write_nbits(3, 2);
    let used = writer.bits_written();
    let msg = CsvcMsgPacketEntities {
        updated_entries: Some(1),
        entity_data: Some(writer.finish().into()),
        ..Default::default()
    };
    assert_eq!(state.apply_packet(&msg, Capture::Metadata, &mut Vec::new()).unwrap(), (23, used));
    assert!(used < msg.entity_data().len() * 8);
}

#[test]
fn non_transmitted_delta_accumulates_and_snapshot_roundtrips() {
    let classes = [];
    let qf = QfMapper {
        idx: 0,
        map: Default::default(),
    };
    let huf = [];
    let mut state = State::new(&classes, &qf, &huf);
    state.baselines.insert(43, vec![10].into());
    state.baseline_entries = vec![vec![20].into(), vec![30].into()];
    state.alternate_baselines.insert(98, 1);
    assert_eq!(state.baseline(98, 43).unwrap(), Some([30].as_slice()));
    assert_eq!(state.baseline(99, 43).unwrap(), Some([10].as_slice()));
    for command in [1, 3] {
        let mut bits = BitWriter::new();
        bits.write_u_bit_var(98);
        bits.write_nbits(command, 2);
        state
            .packet(
                &CsvcMsgPacketEntities {
                    updated_entries: Some(1),
                    entity_data: Some(bits.finish().into()),
                    ..Default::default()
                }
                .encode_to_vec(),
            )
            .unwrap();
        assert_eq!(state.alternate_baselines.contains_key(&98), command == 1);
    }
    for entries in [
        vec![(67, true), (501, true)],
        vec![(67, false), (400, true)],
    ] {
        let mut bits = BitWriter::new();
        let mut previous = -1;
        for &(id, value) in &entries {
            bits.write_u_bit_var((id - previous - 1) as u32);
            bits.write_nbits(value as u32, 1);
            previous = id;
        }
        let packet = CsvcMsgPacketEntities {
            updated_entries: Some(0),
            non_transmitted_entities: Some(
                csgoproto::csvc_msg_packet_entities::NonTransmittedEntitiesT {
                    header_count: Some(entries.len() as i32),
                    data: Some(bits.finish().into()),
                },
            ),
            ..Default::default()
        };
        state.packet(&packet.encode_to_vec()).unwrap();
    }
    assert_eq!(state.non_transmitted, BTreeSet::from([400, 501]));
    let encoded = state.encode().unwrap();
    state.non_transmitted.clear();
    state.packet(&encoded).unwrap();
    assert_eq!(state.non_transmitted, BTreeSet::from([400, 501]));
    assert_eq!(
        CsvcMsgPacketEntities::decode(encoded.as_slice())
            .unwrap()
            .delta_from,
        None
    );
}

#[test]
fn encode_paths_roundtrips_compact_opcodes_and_fallbacks() {
    let huf = create_huffman_lookup_table();
    let sample_paths: Vec<Vec<i32>> = vec![
        vec![0],
        vec![1],
        vec![3],
        vec![6],
        vec![10],
        vec![16],
        vec![16, 0],
        vec![16, 4],
        vec![17, 0],
        vec![18, 9],
        vec![21, 0],
        vec![24, 3],
        vec![24, 3, 2, 1],
        vec![24, 3, 2, 0], // non-topo fallback (36)
        vec![24, 3, 3],    // pop 1, +1 (27)
        vec![24, 3, 7],    // pop? no, same len +4 (3)
        vec![24, 5],       // pop 1, +2 (28)
        vec![25],          // pop all but one, +1 (29)
        vec![25, 1, 2],
        vec![30],          // pop all but one, +5 (30)
        vec![30, 1, 2, 3],
        vec![30, 2],       // pop 2, +1 (33)
        vec![30, 2, 1, 4],
        vec![30, 6],       // pop 2, +4 (34)
        vec![30, 5, 1],    // push fallback non-mono on same prefix (26)
        vec![30, 2],       // pop fallback decreasing (35)
    ];
    let mut writer = BitWriter::new();
    encode_paths(&mut writer, sample_paths.iter(), &huf).unwrap();
    let bytes = writer.finish();
    let mut reader = Bitreader::new(&bytes);
    let decoded: Vec<Vec<i32>> = paths(&mut reader, &huf)
        .unwrap()
        .into_iter()
        .map(|fp| fp.path[..=fp.last].to_vec())
        .collect();
    assert_eq!(decoded, sample_paths);
}
