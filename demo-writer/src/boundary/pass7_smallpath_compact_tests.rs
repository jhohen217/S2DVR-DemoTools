use super::*;

#[test]
fn small_path_orders_identically_to_vec_and_compact_val_matches() {
    let mut samples: Vec<Vec<i32>> = vec![
        vec![0],
        vec![1, 2],
        vec![1, 2, 0],
        vec![1, 3],
        vec![10, 0, 5, 7],
        vec![10, 0, 5, 7, 1, 2, 3],
    ];
    let mut smalls: Vec<SmallPath> = samples.iter().map(|s| SmallPath::from_slice(s)).collect();
    samples.sort();
    smalls.sort();
    let back: Vec<Vec<i32>> = smalls.iter().map(|s| s.to_vec()).collect();
    assert_eq!(back, samples);

    for (v, expected) in [
        (Variant::Bool(true), CompactVal::Bool(true)),
        (Variant::I32(-42), CompactVal::I32(-42)),
        (Variant::U32(99), CompactVal::U32(99)),
        (Variant::U64(0x1234_5678_9abc), CompactVal::U64(0x1234_5678_9abc)),
        (Variant::F32(1.5), CompactVal::F32(1.5)),
        (Variant::VecXYZ([1.0, -2.5, 3.25]), CompactVal::Vec3([1.0, -2.5, 3.25])),
    ] {
        let c = CompactVal::from_variant(&v);
        assert_eq!(c, expected);
        let s = format!("{v:?}");
        assert_eq!(CompactVal::from_debug_str(&s), expected);
    }
}

#[cfg(feature = "fixture-tests")]
fn fixture_demo() -> Vec<u8> {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let demo_path = [
        base.join("../src/demoparser_rust/src/parser/test_demo.dem"),
        base.join("../src/parser/test_demo.dem"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .expect("test_demo.dem present in workspace");
    std::fs::read(&demo_path).unwrap()
}

#[cfg(feature = "fixture-tests")]
#[test]
fn fused_animation_timing_matches_independent_packet_scan() {
    let demo = fixture_demo();
    let idx = index::DemoIndex::build(&demo).unwrap();
    let builder = BoundaryBuilder::new_schema_only(&demo).unwrap();
    let wanted = ["m_hActiveWeapon", "m_hMyWeapons", "m_lifeState"];
    let (writes, _, timing) = builder.animation_stream(&demo, &idx, &wanted).unwrap();
    assert!(writes.iter().any(|w| w.name.ends_with(".m_hActiveWeapon")));
    assert!(writes.iter().any(|w| w.name.ends_with(".m_hMyWeapons")));
    let reference = crate::suppress::scan_packets_clocks_events_shots(&demo, &idx, &[]).unwrap();
    assert_eq!(timing.net_ticks.len(), reference.net_ticks.len());
    for (tick, net) in reference.net_ticks {
        assert_eq!(timing.net_ticks.get(&tick), Some(&net));
    }
    let identity = |s: &crate::suppress::Shot| (s.frame, s.tick, s.entity_index);
    assert!(timing.shots.iter().map(identity).eq(reference.shots.iter().map(identity)));
    assert!(idx.full_packets.iter().map(|&i| idx.frames[i].tick())
        .collect::<std::collections::BTreeSet<_>>().into_iter().eq(reference.checkpoint_ticks));
}

#[cfg(feature = "fixture-tests")]
#[test]
fn serialized_entities_o1_skip_matches_field_walk_on_test_demo() {
    let demo = fixture_demo();
    let idx = index::DemoIndex::build(&demo).unwrap();
    let builder = BoundaryBuilder::new_schema_only(&demo).unwrap();

    let wanted_set: ahash::AHashSet<&str> =
        ["m_hPlayerPawn", "m_iItemDefinitionIndex", "m_iState", "m_bInReload"]
            .into_iter()
            .collect();
    let class_mask: Vec<bool> = vec![true; builder.classes.len()];
    let lookups: Vec<Option<ClassAg2FieldLookup>> = builder
        .classes
        .iter()
        .map(|c| Some(ClassAg2FieldLookup::from_serializer(&c.serializer, &wanted_set)))
        .collect();

    let mut st_ser = builder.empty_state();
    let mut st_walk = builder.empty_state();

    let events_list = entity_events(&demo, &idx).unwrap();
    let first_pawn = events_list
        .iter()
        .find(|e| e.class_name == "CCSPlayerPawn" && e.kind == "create")
        .unwrap();
    let hp_path = builder.classes[first_pawn.class_id as usize]
        .serializer
        .fields
        .iter()
        .position(|f| field_name_ref(f).ends_with("m_iHealth"))
        .map(|i| SmallPath::from_slice(&[i as i32]))
        .unwrap();
    let sched = vec![ScheduledFieldWrite {
        tick: first_pawn.tick + 10,
        entity_id: first_pawn.entity,
        class_id: first_pawn.class_id,
        serial: first_pawn.serial,
        field_path: hp_path,
        value: ScheduledScalar::I32(88),
    }];
    let mut ed_ser = EntityEditor::new(
        &builder,
        EntityEdit {
            scheduled_writes: sched.clone(),
            scheduled_write_is_create: vec![false],
            replace_scheduled_delta_writes: true,
            skip_verify_rebuilt: true,
            ..Default::default()
        },
    );
    let mut ed_walk = EntityEditor::new(
        &builder,
        EntityEdit {
            scheduled_writes: sched,
            scheduled_write_is_create: vec![false],
            replace_scheduled_delta_writes: true,
            skip_verify_rebuilt: true,
            ..Default::default()
        },
    );

    let mut tables = Tables::default();
    let mut decoder = snap::raw::Decoder::new();
    let mut dec_buf = Vec::new();
    let mut checked_entity_msgs = 0usize;
    let decompress_into =
        |frame: &FrameRef, decoder: &mut snap::raw::Decoder, dec_buf: &mut Vec<u8>| -> Vec<u8> {
            let raw = frame.payload(&demo);
            if frame.compressed {
                let len = snap::raw::decompress_len(raw).unwrap();
                if dec_buf.len() < len {
                    dec_buf.resize(len, 0);
                }
                let n = decoder.decompress(raw, dec_buf).unwrap();
                dec_buf[..n].to_vec()
            } else {
                raw.to_vec()
            }
        };

    for frame in idx.frames.iter().take(400) {
        match frame.cmd {
            CMD_STRING_TABLES => {
                let raw = decompress_into(frame, &mut decoder, &mut dec_buf);
                tables.overlay(CDemoStringTables::decode(raw.as_slice()).unwrap());
                st_ser.tables(&tables.snapshot);
                st_walk.tables(&tables.snapshot);
                ed_ser.state.tables(&tables.snapshot);
                ed_walk.state.tables(&tables.snapshot);
            }
            CMD_FULL_PACKET | CMD_SIGNON_PACKET | CMD_PACKET => {
                let raw = decompress_into(frame, &mut decoder, &mut dec_buf);
                let pkt_bytes = if frame.cmd == CMD_FULL_PACKET {
                    let full = CDemoFullPacket::decode(raw.as_slice()).unwrap();
                    if let Some(st) = full.string_table {
                        tables.overlay(st);
                        st_ser.tables(&tables.snapshot);
                        st_walk.tables(&tables.snapshot);
                        ed_ser.state.tables(&tables.snapshot);
                        ed_walk.state.tables(&tables.snapshot);
                    }
                    full.packet.map(|p| p.data().to_vec()).unwrap_or_default()
                } else {
                    CDemoPacket::decode(raw.as_slice()).unwrap().data().to_vec()
                };
                let msgs = read_messages(&pkt_bytes).unwrap();
                let last_idx = msgs.iter().rposition(|m| m.msg_type == 55);
                for (mi, m) in msgs.iter().enumerate() {
                    if matches!(m.msg_type, 44 | 45 | 51) {
                        tables.message(m).unwrap();
                        st_ser.tables(&tables.snapshot);
                        st_walk.tables(&tables.snapshot);
                        ed_ser.state.tables(&tables.snapshot);
                        ed_walk.state.tables(&tables.snapshot);
                    } else if m.msg_type == 55 {
                        let msg_ser = CsvcMsgPacketEntities::decode(m.payload.as_slice()).unwrap();
                        let mut msg_walk = msg_ser.clone();
                        msg_walk.serialized_entities = None;

                        let mut rw_ser = Vec::new();
                        let mut rw_walk = Vec::new();
                        let mut ag2_ser = Vec::new();
                        let mut ag2_walk = Vec::new();
                        let mut ev_ser = Vec::new();
                        let mut ev_walk = Vec::new();
                        let cp = frame.cmd == CMD_FULL_PACKET;
                        st_ser
                            .observe_inner_filtered_with_ag2(
                                &msg_ser,
                                frame.tick(),
                                frame.index,
                                frame.cmd,
                                -1,
                                i32::MIN,
                                i32::MAX,
                                WriteFilter::OnlyNames(&[]),
                                &mut rw_ser,
                                Some((&wanted_set, &class_mask, Some(&lookups), &mut ag2_ser)),
                                None,
                                None,
                                &mut ev_ser,
                                cp,
                                None,
                                None,
                                false,
                            )
                            .unwrap();
                        st_walk
                            .observe_inner_filtered_with_ag2(
                                &msg_walk,
                                frame.tick(),
                                frame.index,
                                frame.cmd,
                                -1,
                                i32::MIN,
                                i32::MAX,
                                WriteFilter::OnlyNames(&[]),
                                &mut rw_walk,
                                Some((&wanted_set, &class_mask, None, &mut ag2_walk)),
                                None,
                                None,
                                &mut ev_walk,
                                cp,
                                None,
                                None,
                                false,
                            )
                            .unwrap();
                        assert_eq!(ev_ser.len(), ev_walk.len());
                        assert_eq!(ag2_ser.len(), ag2_walk.len());
                        for (a, b) in ag2_ser.iter().zip(ag2_walk.iter()) {
                            assert_eq!((a.tick, a.entity, a.kind, a.path), (b.tick, b.entity, b.kind, b.path));
                        }

                        let is_last = Some(mi) == last_idx;
                        let mut e_ser = msg_ser.clone();
                        let mut e_walk = msg_walk;
                        ed_ser.rewrite(&mut e_ser, frame.tick(), is_last).unwrap();
                        ed_walk.rewrite(&mut e_walk, frame.tick(), is_last).unwrap();
                        assert_eq!(e_ser.entity_data(), e_walk.entity_data());
                        assert_eq!(e_ser.updated_entries(), e_walk.updated_entries());
                        checked_entity_msgs += 1;
                    }
                }
            }
            _ => {}
        }
    }
    assert!(checked_entity_msgs > 50);
}

#[test]
fn packet_entities_wire_parser_and_splicer_match_prost_roundtrip() {
    let mut msg = CsvcMsgPacketEntities {
        max_entries: Some(2048),
        updated_entries: Some(12),
        legacy_is_delta: Some(true),
        server_tick: Some(54321),
        entity_data: Some(vec![1u8, 2, 3, 4, 5].into()),
        serialized_entities: Some(vec![8u8, 16, 24].into()),
        has_pvs_vis_bits_deprecated: Some(1),
        non_transmitted_entities: Some(
            csgoproto::csvc_msg_packet_entities::NonTransmittedEntitiesT {
                header_count: Some(2),
                data: Some(vec![0xAA, 0xBB].into()),
            },
        ),
        ..Default::default()
    };
    // Append fields out of canonical tag order at end too (alternate_baseline)
    msg.alternate_baselines.push(
        csgoproto::csvc_msg_packet_entities::AlternateBaselineT {
            entity_index: Some(7),
            baseline_index: Some(3),
        },
    );
    let encoded = msg.encode_to_vec();

    let wire = parse_packet_entities_wire(&encoded).unwrap();
    assert_eq!(wire.view.updated_entries, 12);
    assert_eq!(wire.view.has_pvs_vis_bits_deprecated, 1);
    assert_eq!(wire.view.entity_data, &[1u8, 2, 3, 4, 5]);
    assert_eq!(wire.view.serialized_entities, Some(&[8u8, 16, 24][..]));
    assert!(!wire.view.non_transmitted_none);

    let new_ed = vec![9u8; 300];
    let new_se = vec![10u8, 20, 30, 40];
    let spliced = splice_packet_entities_wire(&encoded, &wire, 199, &new_ed, Some(&new_se)).unwrap();
    let decoded = CsvcMsgPacketEntities::decode(spliced.as_slice()).unwrap();

    let mut expected = msg.clone();
    expected.updated_entries = Some(199);
    expected.entity_data = Some(new_ed.into());
    expected.serialized_entities = Some(new_se.into());
    assert_eq!(decoded, expected);

    // Also test serialized_entities == None case
    let mut msg2 = msg;
    msg2.serialized_entities = None;
    let encoded2 = msg2.encode_to_vec();
    let wire2 = parse_packet_entities_wire(&encoded2).unwrap();
    assert!(wire2.view.serialized_entities.is_none());
    let spliced2 = splice_packet_entities_wire(&encoded2, &wire2, 3, b"xyz", None).unwrap();
    let decoded2 = CsvcMsgPacketEntities::decode(spliced2.as_slice()).unwrap();
    let mut expected2 = msg2;
    expected2.updated_entries = Some(3);
    expected2.entity_data = Some(b"xyz".to_vec().into());
    assert_eq!(decoded2, expected2);
}

#[cfg(feature = "fixture-tests")]
#[test]
fn shared_scheduled_editor_matches_owned_editor_byte_for_byte() {
    let demo = fixture_demo();
    let idx = index::DemoIndex::build(&demo).unwrap();
    let builder = BoundaryBuilder::new_schema_only(&demo).unwrap();
    let events_list = entity_events(&demo, &idx).unwrap();
    let first_pawn = events_list
        .iter()
        .find(|e| e.class_name == "CCSPlayerPawn" && e.kind == "create")
        .unwrap();
    let hp_path = builder.classes[first_pawn.class_id as usize]
        .serializer
        .fields
        .iter()
        .position(|f| field_name_ref(f).ends_with("m_iHealth"))
        .map(|i| SmallPath::from_slice(&[i as i32]))
        .unwrap();

    let sched: Vec<ScheduledFieldWrite> = (1..=12)
        .map(|dt| ScheduledFieldWrite {
            tick: first_pawn.tick + dt,
            entity_id: first_pawn.entity,
            class_id: first_pawn.class_id,
            serial: first_pawn.serial,
            field_path: hp_path,
            value: ScheduledScalar::I32(80 + dt),
        })
        .collect();
    let is_create = vec![false; sched.len()];
    let mut keys: Vec<(i32, i32, u32)> = sched
        .iter()
        .enumerate()
        .map(|(i, w)| (w.tick, w.entity_id, i as u32))
        .collect();
    keys.sort_unstable();

    let flags = EntityEdit {
        allow_scheduled_create_writes: false,
        replace_scheduled_delta_writes: true,
        create_only_scheduled_writes: false,
        skip_verify_rebuilt: true,
        ..Default::default()
    };
    let mut ed_owned = EntityEditor::new(
        &builder,
        EntityEdit {
            scheduled_writes: sched.clone(),
            scheduled_write_is_create: is_create.clone(),
            ..flags.clone()
        },
    );
    let mut ed_shared =
        EntityEditor::new_shared_scheduled(&builder, flags, &sched, &is_create, &keys);

    let mut decoder = snap::raw::Decoder::new();
    let mut dec_buf = Vec::new();
    let mut reusable_out = Vec::new();
    let mut rewritten_count = 0usize;

    for frame in idx.frames.iter().take(400) {
        if frame.tick() > first_pawn.tick + 15 {
            break;
        }
        if !matches!(frame.cmd, CMD_FULL_PACKET | CMD_SIGNON_PACKET | CMD_PACKET) {
            continue;
        }
        let raw = frame.payload(&demo);
        let dec = if frame.compressed {
            let len = snap::raw::decompress_len(raw).unwrap();
            if dec_buf.len() < len {
                dec_buf.resize(len, 0);
            }
            let n = decoder.decompress(raw, &mut dec_buf).unwrap();
            &dec_buf[..n]
        } else {
            raw
        };
        let pkt_bytes = if frame.cmd == CMD_FULL_PACKET {
            ed_owned.note_checkpoint(frame.tick());
            ed_shared.note_checkpoint(frame.tick());
            CDemoFullPacket::decode(dec)
                .unwrap()
                .packet
                .map(|p| p.data().to_vec())
                .unwrap_or_default()
        } else {
            CDemoPacket::decode(dec).unwrap().data().to_vec()
        };
        let msgs = read_messages(&pkt_bytes).unwrap();
        let last_idx = msgs.iter().rposition(|m| m.msg_type == 55);
        for (mi, m) in msgs.iter().enumerate() {
            if m.msg_type == 55 {
                let is_last = Some(mi) == last_idx;
                let a = ed_owned
                    .packet_entities_slice_with_packet_end(&m.payload, frame.tick(), is_last)
                    .unwrap();
                let changed = ed_shared
                    .packet_entities_slice_with_packet_end_into(
                        &m.payload,
                        frame.tick(),
                        is_last,
                        &mut reusable_out,
                    )
                    .unwrap();
                assert_eq!(a.is_some(), changed);
                if let Some(exp) = a {
                    assert_eq!(reusable_out, exp);
                    rewritten_count += 1;
                }
            }
        }
    }
    assert_eq!(ed_owned.stats.scheduled_writes, sched.len());
    assert_eq!(ed_shared.stats.scheduled_writes, sched.len());
    assert!(rewritten_count > 0);
}
