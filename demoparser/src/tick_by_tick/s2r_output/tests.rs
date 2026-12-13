use super::*;

#[test]
fn anim_context_payload_encodes_ordered_full_snapshots_and_unknown_startup_id() {
    use parser::first_pass::anim_context::{AnimContextEntry, AnimContextSnapshot, ANIM_ASSET_DATA, NO_TABLE_ID};
    let snapshots = vec![
        AnimContextSnapshot { tick: -1, source_order: 1, epoch: 0, table_id: NO_TABLE_ID,
            kind: ANIM_ASSET_DATA, flags: 3, table_flags: 7,
            entries: vec![AnimContextEntry { index: 3, key: "asset".into(), value: vec![1, 2, 3] }] },
        AnimContextSnapshot { tick: 0, source_order: 2, epoch: 1, table_id: NO_TABLE_ID,
            kind: 0, flags: 0, table_flags: 0, entries: vec![] },
    ];
    let (bytes, count) = encode_anim_context(&snapshots).unwrap();
    assert_eq!(count, 2);
    assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 2);
    assert_eq!(i32::from_le_bytes(bytes[4..8].try_into().unwrap()), -1);
    assert_eq!(u64::from_le_bytes(bytes[8..16].try_into().unwrap()), 1);
    assert_eq!(u32::from_le_bytes(bytes[20..24].try_into().unwrap()), NO_TABLE_ID);
    assert_eq!(bytes[24], ANIM_ASSET_DATA);
    assert_eq!(bytes[25], 3);
    assert_eq!(u32::from_le_bytes(bytes[30..34].try_into().unwrap()), 1);
    let row = 34;
    assert_eq!(u32::from_le_bytes(bytes[row..row + 4].try_into().unwrap()), 3);
    assert_eq!(u32::from_le_bytes(bytes[row + 4..row + 8].try_into().unwrap()), 5);
    assert_eq!(u32::from_le_bytes(bytes[row + 8..row + 12].try_into().unwrap()), 3);
    assert_eq!(&bytes[row + 12..row + 20], b"asset\x01\x02\x03");
    let reset = row + 20;
    assert_eq!(i32::from_le_bytes(bytes[reset..reset + 4].try_into().unwrap()), 0);
    assert_eq!(u64::from_le_bytes(bytes[reset + 4..reset + 12].try_into().unwrap()), 2);
    assert_eq!(bytes[reset + 20], 0);
    assert_eq!(bytes[reset + 21], 0);
}

#[test]
fn anim_context_payload_rejects_duplicate_source_order() {
    use parser::first_pass::anim_context::AnimContextSnapshot;
    let row = AnimContextSnapshot { tick: 1, source_order: 1, epoch: 0, table_id: 0,
        kind: 1, flags: 3, table_flags: 0, entries: vec![] };
    assert!(encode_anim_context(&[row.clone(), row]).is_err());
}

#[test]
fn anim_context_payload_rejects_keys_over_reader_limit() {
    use parser::first_pass::anim_context::{AnimContextEntry, AnimContextSnapshot, ANIM_TASK_TYPES};
    let row = AnimContextSnapshot { tick: 1, source_order: 1, epoch: 0, table_id: 3,
        kind: ANIM_TASK_TYPES, flags: 3, table_flags: 0,
        entries: vec![AnimContextEntry { index: 0, key: "k".repeat(4097), value: vec![] }] };
    assert!(encode_anim_context(&[row]).is_err());
}

#[test]
fn anim_context_rejects_nul_keys_and_regressing_epochs() {
    use parser::first_pass::anim_context::{AnimContextEntry, AnimContextSnapshot};
    let row = AnimContextSnapshot { tick: 1, source_order: 1, epoch: 1, table_id: 0,
        kind: 1, flags: 3, table_flags: 0,
        entries: vec![AnimContextEntry { index: 0, key: "bad\0key".into(), value: vec![] }] };
    assert!(encode_anim_context(&[row.clone()]).is_err());
    let first = AnimContextSnapshot { entries: vec![], ..row };
    let second = AnimContextSnapshot { source_order: 2, epoch: 0, ..first.clone() };
    assert!(encode_anim_context(&[first, second]).is_err());
}

#[test]
fn model_transform_rows_require_exact_agent_life_and_encode_fixed_wire_contract() {
    use parser::second_pass::model_transforms::ModelTransformSnapshot;
    let mut lives = vec![1u32.to_le_bytes().to_vec()].concat();
    // tag1 record: player, reserved, ordinal, start, exclusive end, pawn, agent, serial
    lives.extend_from_slice(&[0, 0]);
    lives.extend_from_slice(&0u16.to_le_bytes());
    lives.extend_from_slice(&10i32.to_le_bytes());
    lives.extend_from_slice(&20i32.to_le_bytes());
    lives.extend_from_slice(&42u32.to_le_bytes());
    lives.extend_from_slice(&5109u32.to_le_bytes());
    lives.extend_from_slice(&9u32.to_le_bytes());
    let sample = |tick| ModelTransformSnapshot {
        tick, entity_id: 42, entity_serial: 9, reset_serial: 3,
        root_offset: [1.25, -2.5, -4.0], body_angles: [0.0, 90.0, 0.0],
    };
    let (bytes, count) = encode_model_transforms(&[sample(9), sample(10), sample(20)], &lives, 0, 30).unwrap();
    assert_eq!(count, 1);
    assert_eq!(bytes.len(), 44);
    assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 1);
    assert_eq!(i32::from_le_bytes(bytes[4..8].try_into().unwrap()), 10);
    assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()), 42);
    assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 9);
    assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 3);
    assert_eq!(f32::from_le_bytes(bytes[20..24].try_into().unwrap()), 1.25);
    assert_eq!(f32::from_le_bytes(bytes[36..40].try_into().unwrap()), 90.0);
}

#[test]
fn model_transform_life_ambiguity_and_conflicting_chunk_rows_fail_closed() {
    use parser::second_pass::model_transforms::ModelTransformSnapshot;
    let life = || {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&[0, 0]);
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&10i32.to_le_bytes());
        bytes.extend_from_slice(&20i32.to_le_bytes());
        bytes.extend_from_slice(&42u32.to_le_bytes());
        bytes.extend_from_slice(&5109u32.to_le_bytes());
        bytes.extend_from_slice(&9u32.to_le_bytes());
        bytes
    };
    let sample = ModelTransformSnapshot {
        tick: 11, entity_id: 42, entity_serial: 9, reset_serial: 3,
        root_offset: [1.0, 2.0, 3.0], body_angles: [0.0, 90.0, 0.0],
    };
    let (identical, count) = encode_model_transforms(&[sample, sample], &life(), 0, 20).unwrap();
    assert_eq!(count, 1);
    assert_eq!(identical.len(), 44);
    let conflicting = ModelTransformSnapshot { root_offset: [1.0, 2.0, 4.0], ..sample };
    assert!(encode_model_transforms(&[sample, conflicting], &life(), 0, 20).is_err());
    let mut overlapping = life();
    overlapping[0..4].copy_from_slice(&2u32.to_le_bytes());
    overlapping.extend_from_slice(&life()[4..]);
    assert!(encode_model_transforms(&[sample], &overlapping, 0, 20).is_err());
    let (_, count) = encode_model_transforms(&[ModelTransformSnapshot { tick: 21, ..sample }], &life(), 0, 20).unwrap();
    assert_eq!(count, 0);
}

#[test]
fn ag2_window_seed_does_not_carry_expired_capture_life_over_newer_life() {
    use parser::second_pass::ag2_recipes::Ag2RecipeSnapshot;
    let snapshot = |tick: i32, life_index: u32, header: u32| Ag2RecipeSnapshot {
        tick, entity_id: 250, entity_serial: 123, life_index,
        active_slot: Some(5), recipe_version: Some(3),
        graph_definition: Some(9_785_864_542_908_430_973), graph_iteration: Some(1),
        topologies: vec![vec![0xf3, 0x10, 0x10, 0x12, 0x90, 0xe6, 0x58, 0x0a]].into(),
        dynamic: header.to_le_bytes().to_vec(),
    };
    let (bytes, count) = encode_ag2_recipes(
        &[snapshot(1, 0, 2399), snapshot(326, 1, 2724), snapshot(327, 1, 2725)], 327, 327).unwrap();
    assert_eq!(count, 1);
    assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 327);
    assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 123);
    assert_eq!(u32::from_le_bytes(bytes[58..62].try_into().unwrap()), 2725);
}

#[test]
fn agent_life_uses_unique_live_ag2_pawn_identity_and_serial_when_dense_pawn_is_missing() {
    use parser::second_pass::ag2_recipes::Ag2RecipeSnapshot;
    let rows = HashMap::from([(11, vec![TickRecord {
        tick: 327, alive: 1, pawn_entity_id: None, agent_definition_index: Some(5109),
        ..Default::default()
    }])]);
    let recipes = vec![Ag2RecipeSnapshot {
        tick: 327, entity_id: 250, entity_serial: 123, life_index: 1,
        active_slot: Some(5), recipe_version: Some(3),
        graph_definition: Some(9_785_864_542_908_430_973), graph_iteration: Some(1),
        topologies: vec![].into(), dynamic: vec![1],
    }];
    let (bytes, count) = encode_agent_lives(&[11], &rows, &recipes, 327).unwrap();
    assert_eq!(count, 1);
    assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 250);
    assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 123);
}

#[test]
fn inferno_window_prunes_ended_lives_but_preserves_live_history_and_unknown_eof() {
    use parser::second_pass::infernos::InfernoPatchRecord;
    let row = |tick, serial, start_tick, flags| InfernoPatchRecord {
        tick, entity_id: 12, serial, start_tick, index: if flags == 16 { 255 } else { 0 },
        flags, inferno_type: 0, position: [0.; 3], normal: [0.; 3],
    };
    let rows = vec![row(1, 1, 1, 0), row(5, 1, 1, 7), row(20, 1, 1, 16),
        row(10, 2, 10, 0), row(11, 2, 10, 7), row(30, 2, 10, 3), row(40, 2, 10, 16),
        row(2, 3, 2, 0), row(3, 3, 2, 6), row(100_000, 3, 2, 7)];
    let selected = inferno_rows_for_window(&rows, 20, 30);
    assert_eq!(selected.len(), 5);
    assert!(selected.iter().all(|r| r.serial != 1 && r.tick <= 30));
    assert!(selected.iter().any(|r| r.serial == 2 && r.tick == 11 && r.start_tick == 10));
    assert!(selected.iter().any(|r| r.serial == 3 && r.flags == 6));
    // Unknown EOF is not an expiry, even for a very long intersecting life.
    let late = inferno_rows_for_window(&rows, 90_000, 100_000);
    assert_eq!(late.len(), 3);
    assert!(late.iter().all(|r| r.serial == 3 && r.start_tick == 2));
    assert!(inferno_rows_for_window(&rows, 20, 19).is_empty());
}
#[test]
fn round_kills_preserve_other_killers_and_unresolved_world_deaths() {
    let event = |tick, killer: u64, victim: u64| authority_event("player_death", tick, vec![
        ("attacker_steamid", Variant::String(killer.to_string())),
        ("user_steamid", Variant::String(victim.to_string())),
        ("weapon", Variant::String("ak47".into())), ("headshot", Variant::Bool(true))]);
    let kills = build_round_kill_events(&[event(99, 11, 22), event(104, 11, 33), event(108, 22, 11), event(110, 0, 22)],
        &HashMap::from([(11, 0), (22, 1), (33, 2)]), 100, 110);
    assert_eq!(kills.len(), 3);
    assert_eq!((kills[0].killer_idx, kills[0].victim_idx), (0, 2));
    assert_eq!((kills[1].killer_idx, kills[1].victim_idx), (1, 0));
    assert_eq!(kills[2].killer_idx, 255);
    assert_eq!(kills[0].kill_flags, 1);
    assert_eq!(kills[0].weapon_id, 7);
}

#[test]
fn replay_window_policy_invalidates_old_or_differently_configured_cache() {
    let json = br#"{"replay_window_version":2,"skip_buy_time":true,"padding":-1}"#;
    let mut bytes = vec![0; 24];
    bytes[20..24].copy_from_slice(&24_u32.to_le_bytes());
    bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
    bytes.extend_from_slice(json);
    assert!(matches_window_policy(&bytes, true, 0));
    assert!(!matches_window_policy(&bytes, false, 0));
    assert!(!matches_window_policy(&bytes, true, 256));
    bytes.truncate(bytes.len() - 1);
    assert!(!matches_window_policy(&bytes, true, 0));
    assert!(!matches_window_policy(&[], true, 0));
}

fn index_fixture_data(
    players: Vec<super::super::kill_collection_parser::PlayerInfo>,
) -> KillCollectionData {
    KillCollectionData {
        demo_info: super::super::kill_collection_parser::DemoInfo {
            demo_path: String::new(),
            demo_name: String::new(),
            map_name: String::new(),
            map_metadata: None,
            game_version: String::new(),
            folder: String::new(),
            total_ticks: 0,
            game_start_offset: 0.0,
            ace_count: 0,
            quad_count: 0,
            multi_count: 0,
            triple_count: 0,
            double_count: 0,
            single_count: 0,
        },
        rounds: Vec::new(),
        players,
        collections: Vec::new(),
        collection_details: HashMap::new(),
    }
}

#[test]
fn parser_entity_indexes_map_to_stable_s2r_player_indexes() {
    use super::super::kill_collection_parser::PlayerInfo;

    let data = index_fixture_data(vec![
        PlayerInfo {
            player_name: "first".to_owned(),
            steam_id: 300,
            killer_index: 42,
            team: "CT".to_owned(),
        },
        PlayerInfo {
            player_name: "second".to_owned(),
            steam_id: 100,
            killer_index: 90,
            team: "T".to_owned(),
        },
    ]);
    let stable = HashMap::from([(100, 0), (300, 1)]);

    assert_eq!(
        stable_player_index_from_entity_index(42, &data, &stable),
        Some(1)
    );
    assert_eq!(
        stable_player_index_from_entity_index(90, &data, &stable),
        Some(0)
    );
    assert_eq!(
        stable_player_index_from_entity_index(7, &data, &stable),
        None
    );
}

#[test]
fn frame_weapon_id_falls_back_to_display_name() {
    assert_eq!(resolve_frame_weapon_id("0", "MP9"), 34);
    assert_eq!(resolve_frame_weapon_id("invalid", "AK-47"), 7);
    assert_eq!(resolve_frame_weapon_id("60", "MP9"), 60);
}

/// The module docblock is the reference any consumer of this format reads, and it had
/// drifted two revisions (documenting version 4 and a 35-byte stride while the writer
/// emitted version 5 and 39). Pin the constants so the next change to them fails here
/// and prompts updating the docs above.
#[test]
fn documented_header_values_match_the_constants() {
    assert_eq!(S2R_VERSION, 18, "docblock documents version 18");
    assert_eq!(
        FRAME_STRIDE, 47,
        "docblock documents a 47-byte frame stride"
    );
    assert_eq!(
        TICK_PREFIX_SIZE, 4,
        "docblock documents a 4-byte tick prefix"
    );
    assert_eq!(
        FRAME_DATA_SIZE, 43,
        "docblock documents 43 bytes of frame data"
    );
    assert_eq!(FRAME_STRIDE, TICK_PREFIX_SIZE + FRAME_DATA_SIZE);
}

#[test]
fn ragdoll_impacts_join_death_samples_to_kill_event_ticks() {
    let mut grouped_records = HashMap::new();
    grouped_records.insert(
        22,
        vec![TickRecord {
            tick: 101,
            alive: 0,
            ragdoll_damage_bone: Some(17),
            ragdoll_damage_position: Some([10.0, 20.0, 30.0]),
            ragdoll_damage_force: Some([100.0, -200.0, 300.0]),
            ..Default::default()
        }],
    );
    let kills = vec![KillEvent {
        tick: 100,
        killer_idx: 0,
        victim_idx: 1,
        weapon_id: 7,
        kill_flags: 0,
        ..Default::default()
    }];

    let (payload, count) = encode_ragdoll_impacts(&[11, 22], &grouped_records, &kills).unwrap();

    assert_eq!(count, 1);
    assert_eq!(payload.len(), 40);
    assert_eq!(i32::from_le_bytes(payload[4..8].try_into().unwrap()), 100);
    assert_eq!(payload[8], 1);
    assert_eq!(payload[9], 0b111);
    assert_eq!(u16::from_le_bytes(payload[10..12].try_into().unwrap()), 0);
    assert_eq!(i32::from_le_bytes(payload[12..16].try_into().unwrap()), 17);
    assert_eq!(
        f32::from_le_bytes(payload[16..20].try_into().unwrap()),
        10.0
    );
    assert_eq!(
        f32::from_le_bytes(payload[28..32].try_into().unwrap()),
        100.0
    );
    assert_eq!(
        f32::from_le_bytes(payload[32..36].try_into().unwrap()),
        -200.0
    );
    assert_eq!(
        f32::from_le_bytes(payload[36..40].try_into().unwrap()),
        300.0
    );
}

#[test]
fn death_input_provenance_preserves_source_tick_and_nullable_server_origin() {
    let kills = [KillEvent {
        tick: 100,
        killer_idx: 0,
        victim_idx: 1,
        weapon_id: 7,
        ..Default::default()
    }];
    for (origin, expected_flags) in [
        (Some([12.25, -3.5, 0.0]), 1u8),
        (None, 0u8),
    ] {
        let records = HashMap::from([(22, vec![TickRecord {
            tick: 101,
            alive: 0,
            ragdoll_damage_bone: Some(5),
            ragdoll_server_origin: origin,
            ..Default::default()
        }])]);
        let (payload, count) =
            encode_death_input_provenance(&[11, 22], &records, &kills).unwrap();

        assert_eq!(count, 1);
        assert_eq!(payload.len(), 28);
        assert_eq!(i32::from_le_bytes(payload[4..8].try_into().unwrap()), 100);
        assert_eq!(i32::from_le_bytes(payload[8..12].try_into().unwrap()), 101);
        assert_eq!(payload[12], 1);
        assert_eq!(payload[13], expected_flags);
        assert_eq!(u16::from_le_bytes(payload[14..16].try_into().unwrap()), 0);
        let expected_origin = origin.unwrap_or([0.0; 3]);
        for (axis, expected) in expected_origin.into_iter().enumerate() {
            let offset = 16 + axis * 4;
            assert_eq!(
                f32::from_le_bytes(payload[offset..offset + 4].try_into().unwrap()),
                expected
            );
        }
    }
}

fn authority_event(name: &str, tick: i32, fields: Vec<(&str, Variant)>) -> GameEvent {
    GameEvent {
        name: name.to_string(),
        fields: fields
            .into_iter()
            .map(
                |(name, data)| parser::second_pass::game_events::EventField {
                    name: name.to_string(),
                    data: Some(data),
                },
            )
            .collect(),
        tick,
    }
}

fn world_row(
    tick: i32,
    entity_id: i32,
    serial: u32,
    operation: u8,
    origin: [f32; 3],
) -> parser::second_pass::world_entities::WorldEntityDelta {
    use parser::second_pass::world_entities::{class, field_flag};
    parser::second_pass::world_entities::WorldEntityDelta {
        tick,
        entity_id,
        serial,
        class_id: class::DOOR_ROTATING,
        operation,
        flags: field_flag::ORIGIN | field_flag::ANGLES,
        origin,
        angles: [0.0, -45.0, 0.0],
        simulation_time: 630.5,
        door_state: 1,
        model: 0x1234_5678_9abc_def0,
    }
}

fn world_rows(payload: &[u8]) -> Vec<(i32, u32, u8, [f32; 3])> {
    let count = u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
    assert_eq!(payload.len(), 4 + count * WORLD_ENTITY_ROW_SIZE);
    (0..count)
        .map(|index| {
            let row = &payload[4 + index * WORLD_ENTITY_ROW_SIZE..][..WORLD_ENTITY_ROW_SIZE];
            let float = |at: usize| f32::from_le_bytes(row[at..at + 4].try_into().unwrap());
            (
                i32::from_le_bytes(row[0..4].try_into().unwrap()),
                u32::from_le_bytes(row[4..8].try_into().unwrap()),
                row[13],
                [float(16), float(20), float(24)],
            )
        })
        .collect()
}

#[test]
fn world_entity_rows_round_trip_their_declared_layout() {
    use parser::second_pass::world_entities::operation as op;
    let door = world_row(120, 99, 7, op::UPDATE, [1047.0, -1040.0, -768.0]);
    let (payload, count) = encode_world_entities(&[door.clone()], 100, 200).unwrap();
    assert_eq!(count, 1);
    assert_eq!(payload.len(), 4 + WORLD_ENTITY_ROW_SIZE);
    let row = &payload[4..];
    assert_eq!(i32::from_le_bytes(row[0..4].try_into().unwrap()), 120);
    assert_eq!(u32::from_le_bytes(row[4..8].try_into().unwrap()), 99);
    assert_eq!(u32::from_le_bytes(row[8..12].try_into().unwrap()), 7);
    assert_eq!(row[12], door.class_id);
    assert_eq!(row[13], op::UPDATE);
    assert_eq!(u16::from_le_bytes(row[14..16].try_into().unwrap()), door.flags);
    assert_eq!(f32::from_le_bytes(row[16..20].try_into().unwrap()), 1047.0);
    assert_eq!(f32::from_le_bytes(row[28..32].try_into().unwrap()), 0.0);
    assert_eq!(f32::from_le_bytes(row[32..36].try_into().unwrap()), -45.0);
    assert_eq!(f32::from_le_bytes(row[40..44].try_into().unwrap()), 630.5);
    assert_eq!(row[44], 1);
    assert_eq!(&row[45..48], &[0, 0, 0], "reserved bytes stay zero");
    assert_eq!(
        u64::from_le_bytes(row[48..56].try_into().unwrap()),
        0x1234_5678_9abc_def0
    );
}

#[test]
fn a_door_respawned_by_a_replayed_full_packet_is_written_once() {
    use parser::second_pass::world_entities::operation as op;
    // The same door arrives from two spawn passes under different entity slots, and its
    // origin is quantised slightly differently each time.
    let deltas = vec![
        world_row(0, 99, 7, op::SPAWN, [1047.0, -1040.0, -768.0]),
        world_row(1, 564, 644, op::SPAWN, [1047.004, -1040.002, -768.0]),
    ];
    let (payload, count) = encode_world_entities(&deltas, 0, 500).unwrap();
    assert_eq!(count, 1, "one authored door is one record");
    assert_eq!(world_rows(&payload)[0].1, 99, "the earliest spawn wins");
}

#[test]
fn a_door_recreated_after_a_round_restart_is_written_again() {
    use parser::second_pass::world_entities::{field_flag, operation as op};
    let mut removed = world_row(100, 99, 7, op::DELETE, [1047.0, -1040.0, -768.0]);
    removed.flags = field_flag::ORIGIN;
    let deltas = vec![
        world_row(0, 99, 7, op::SPAWN, [1047.0, -1040.0, -768.0]),
        removed,
        // The restart re-creates the same door under a new entity slot. Dropping this as a
        // duplicate would leave the viewer hiding it for the rest of the clip.
        world_row(101, 564, 644, op::SPAWN, [1047.0, -1040.0, -768.0]),
    ];
    let (payload, count) = encode_world_entities(&deltas, 0, 500).unwrap();
    assert_eq!(count, 3);
    assert_eq!(
        world_rows(&payload).iter().map(|row| (row.0, row.2)).collect::<Vec<_>>(),
        vec![(0, op::SPAWN), (100, op::DELETE), (101, op::SPAWN)]
    );
}

#[test]
fn a_dormant_entity_does_not_reopen_the_spawn_slot() {
    use parser::second_pass::world_entities::{field_flag, operation as op};
    let mut dormant = world_row(100, 99, 7, op::DELETE, [1047.0, -1040.0, -768.0]);
    dormant.flags = field_flag::ORIGIN | field_flag::DORMANT;
    let deltas = vec![
        world_row(0, 99, 7, op::SPAWN, [1047.0, -1040.0, -768.0]),
        dormant,
        // Re-entering the PVS is not a new door.
        world_row(101, 99, 7, op::SPAWN, [1047.0, -1040.0, -768.0]),
    ];
    let (_, count) = encode_world_entities(&deltas, 0, 500).unwrap();
    assert_eq!(count, 2);
}

#[test]
fn two_doors_at_different_origins_are_both_written() {
    use parser::second_pass::world_entities::operation as op;
    let deltas = vec![
        world_row(0, 99, 7, op::SPAWN, [1047.0, -1040.0, -768.0]),
        world_row(0, 100, 8, op::SPAWN, [1047.0, -920.0, -768.0]),
    ];
    let (_, count) = encode_world_entities(&deltas, 0, 500).unwrap();
    assert_eq!(count, 2);
}

#[test]
fn a_spawn_before_the_window_is_kept_and_clamped_but_its_earlier_motion_is_not() {
    use parser::second_pass::world_entities::operation as op;
    let deltas = vec![
        world_row(10, 99, 7, op::SPAWN, [1047.0, -1040.0, -768.0]),
        world_row(40, 99, 7, op::UPDATE, [1047.0, -1040.0, -768.0]),
        world_row(150, 99, 7, op::UPDATE, [1047.0, -1040.0, -768.0]),
        world_row(400, 99, 7, op::DELETE, [1047.0, -1040.0, -768.0]),
    ];
    let (payload, count) = encode_world_entities(&deltas, 100, 300).unwrap();
    assert_eq!(count, 2);
    let rows = world_rows(&payload);
    assert_eq!(
        rows.iter().map(|row| (row.0, row.2)).collect::<Vec<_>>(),
        vec![(100, op::SPAWN), (150, op::UPDATE)],
        "the door is placed at the window start; the pre-window swing and the post-window \
         delete are outside what this clip shows"
    );
}

#[test]
fn an_empty_lane_still_encodes_a_valid_section() {
    let (payload, count) = encode_world_entities(&[], 0, 500).unwrap();
    assert_eq!(count, 0);
    assert_eq!(payload, 0u32.to_le_bytes().to_vec());
}

#[test]
fn bullet_impacts_preserve_exact_positions_and_unknown_shooters() {
    let events = vec![
        authority_event(
            "bullet_impact",
            100,
            vec![
                ("user_steamid", Variant::String("22".to_string())),
                ("x", Variant::F32(10.25)),
                ("y", Variant::F32(-20.5)),
                ("z", Variant::F32(30.75)),
            ],
        ),
        authority_event(
            "bullet_impact",
            101,
            vec![
                ("x", Variant::F32(-1.0)),
                ("y", Variant::F32(2.0)),
                ("z", Variant::F32(3.0)),
            ],
        ),
        authority_event(
            "bullet_impact",
            102,
            vec![
                ("x", Variant::F32(f32::NAN)),
                ("y", Variant::F32(2.0)),
                ("z", Variant::F32(3.0)),
            ],
        ),
    ];
    let players = HashMap::from([(11, 0usize), (22, 1usize)]);
    let (payload, count) = encode_bullet_impacts(&events, &players, 100, 102).unwrap();

    assert_eq!(count, 2);
    assert_eq!(payload.len(), 4 + 2 * 20);
    assert_eq!(i32::from_le_bytes(payload[4..8].try_into().unwrap()), 100);
    assert_eq!(payload[8], 1);
    assert_eq!(payload[9], 0);
    assert_eq!(u16::from_le_bytes(payload[10..12].try_into().unwrap()), 0);
    assert_eq!(
        f32::from_le_bytes(payload[12..16].try_into().unwrap()),
        10.25
    );
    assert_eq!(
        f32::from_le_bytes(payload[16..20].try_into().unwrap()),
        -20.5
    );
    assert_eq!(
        f32::from_le_bytes(payload[20..24].try_into().unwrap()),
        30.75
    );
    assert_eq!(payload[28], u8::MAX);
}

#[test]
fn grenade_detonations_reuse_utility_types_and_preserve_source_events() {
    let position = || {
        vec![
            ("x", Variant::F32(1.25)),
            ("y", Variant::F32(-2.5)),
            ("z", Variant::F32(3.75)),
        ]
    };
    let mut fire_fields = position();
    fire_fields.push(("entityid", Variant::I32(44)));
    let events = vec![
        authority_event("flashbang_detonate", 10, position()),
        authority_event("hegrenade_detonate", 11, position()),
        authority_event("smokegrenade_detonate", 12, position()),
        authority_event("inferno_startburn", 13, fire_fields),
        authority_event("inferno_startburn", 13, position()),
        authority_event("decoy_started", 14, position()),
    ];
    let (payload, count) = encode_grenade_detonations(&events, 10, 14).unwrap();

    assert_eq!(count, 6);
    assert_eq!(payload.len(), 4 + 6 * 24);
    for (index, expected_type) in [1u8, 2, 3, 4, 4, 5].into_iter().enumerate() {
        assert_eq!(payload[8 + index * 24], expected_type);
    }
    assert_eq!(payload[9], 0);
    assert_eq!(
        u32::from_le_bytes(payload[12..16].try_into().unwrap()),
        u32::MAX
    );
    let fire_start = 4 + 3 * 24;
    assert_eq!(payload[fire_start + 5], 1);
    assert_eq!(
        u32::from_le_bytes(payload[fire_start + 8..fire_start + 12].try_into().unwrap()),
        44
    );
    assert_eq!(
        f32::from_le_bytes(
            payload[fire_start + 12..fire_start + 16]
                .try_into()
                .unwrap()
        ),
        1.25
    );
}

#[test]
fn eight_section_directory_offsets_are_relative_to_s2ex() {
    let sections: Vec<_> = (1u16..=8)
        .map(|tag| (tag, 1, vec![tag as u8; tag as usize], u32::from(tag)))
        .collect();
    let block = encode_extension_block(&sections).unwrap();
    assert_eq!(&block[0..4], b"S2EX");
    assert_eq!(u16::from_le_bytes(block[4..6].try_into().unwrap()), 1);
    assert_eq!(u16::from_le_bytes(block[6..8].try_into().unwrap()), 8);

    let mut expected_offset = 8 + 8 * 16;
    for index in 0..8 {
        let entry = 8 + index * 16;
        assert_eq!(
            u16::from_le_bytes(block[entry..entry + 2].try_into().unwrap()),
            index as u16 + 1
        );
        assert_eq!(
            u32::from_le_bytes(block[entry + 4..entry + 8].try_into().unwrap()),
            expected_offset as u32
        );
        expected_offset += index + 1;
    }
    assert_eq!(block.len(), expected_offset);
}

#[test]
fn fire_bullets_inputs_preserve_raw_fields_source_order_and_missing_values() {
    let events = vec![
        authority_event("weapon_fire", 199, vec![]),
        authority_event(
            "fire_bullets",
            200,
            vec![
                ("user_steamid", Variant::String("22".to_string())),
                ("player", Variant::U32(0x0102_0304)),
                ("weapon_id", Variant::U32(7)),
                ("item_def_index", Variant::U32(8)),
                ("mode", Variant::U32(9)),
                ("attack_type", Variant::U32(10)),
                ("seed", Variant::U32(11)),
                ("num_bullets_remaining", Variant::U32(12)),
                ("message_tick", Variant::I32(13)),
                ("origin_x", Variant::F32(1.0)),
                ("origin_y", Variant::F32(2.0)),
                ("origin_z", Variant::F32(3.0)),
                ("angles_x", Variant::F32(4.0)),
                ("angles_y", Variant::F32(5.0)),
                ("angles_z", Variant::F32(6.0)),
                ("ent_origin_x", Variant::F32(7.0)),
                ("ent_origin_y", Variant::F32(8.0)),
                ("ent_origin_z", Variant::F32(9.0)),
                ("inaccuracy", Variant::F32(0.1)),
                ("recoil_index", Variant::F32(0.2)),
                ("spread", Variant::F32(0.3)),
                ("player_inair", Variant::Bool(true)),
                ("player_scoped", Variant::Bool(false)),
                ("extra_type", Variant::I32(14)),
                ("attack_tick_count", Variant::I32(15)),
                ("attack_tick_fraction", Variant::F32(0.4)),
                ("render_tick_count", Variant::I32(16)),
                ("render_tick_fraction", Variant::F32(0.5)),
                ("inaccuracy_move", Variant::F32(0.6)),
                ("inaccuracy_air", Variant::F32(0.7)),
                ("aim_punch_x", Variant::F32(10.0)),
                ("aim_punch_y", Variant::F32(11.0)),
                ("aim_punch_z", Variant::F32(12.0)),
                ("sound_type", Variant::I32(17)),
                ("sound_dsp_effect", Variant::U32(18)),
            ],
        ),
        authority_event("fire_bullets", 200, vec![]),
    ];
    let players = HashMap::from([(22, 3usize)]);
    let (payload, count) = encode_fire_bullets_inputs(&events, &players, 200, 200).unwrap();

    assert_eq!(count, 2);
    assert_eq!(payload.len(), 4 + 2 * 152);
    let first = 4;
    assert_eq!(
        i32::from_le_bytes(payload[first..first + 4].try_into().unwrap()),
        200
    );
    assert_eq!(
        u32::from_le_bytes(payload[first + 4..first + 8].try_into().unwrap()),
        1
    );
    assert_eq!(
        u32::from_le_bytes(payload[first + 8..first + 12].try_into().unwrap()),
        (1u32 << 26) - 1
    );
    assert_eq!(payload[first + 12], 3);
    assert_eq!(payload[first + 13], 1);
    assert_eq!(
        u32::from_le_bytes(payload[first + 16..first + 20].try_into().unwrap()),
        0x0102_0304
    );
    assert_eq!(
        f32::from_le_bytes(payload[first + 48..first + 52].try_into().unwrap()),
        1.0
    );
    assert_eq!(payload[first + 96], 1);
    assert_eq!(payload[first + 97], 0);
    assert_eq!(
        f32::from_le_bytes(payload[first + 128..first + 132].try_into().unwrap()),
        10.0
    );
    assert_eq!(
        u32::from_le_bytes(payload[first + 144..first + 148].try_into().unwrap()),
        18
    );

    let second = first + 152;
    assert_eq!(payload[second + 12], u8::MAX);
    assert_eq!(payload[second + 13], 0);
    assert_eq!(
        u32::from_le_bytes(payload[second + 16..second + 20].try_into().unwrap()),
        u32::MAX
    );
    assert_eq!(
        u32::from_le_bytes(payload[second + 48..second + 52].try_into().unwrap()),
        0x7fc0_0000
    );
}

fn audio_event(order: u32, payload: AudioEventPayload) -> AudioEvent {
    AudioEvent {
        tick: 100 + order as i32,
        order: AudioEventOrder {
            demo_frame_offset: 1000 + order as u64,
            network_message_index: order,
        },
        payload,
    }
}

#[test]
fn audio_block_covers_every_current_variant_and_sorts_by_source_key() {
    let events = vec![
        audio_event(
            6,
            AudioEventPayload::SosSetLibraryStackFields {
                stack_hash: None,
                packed_fields: None,
            },
        ),
        audio_event(
            5,
            AudioEventPayload::SosSetSoundEventParams {
                soundevent_guid: None,
                packed_params: None,
            },
        ),
        audio_event(
            4,
            AudioEventPayload::SosStopSoundEventHash {
                soundevent_hash: None,
                source_entity_index: None,
            },
        ),
        audio_event(
            3,
            AudioEventPayload::SosStopSoundEvent {
                soundevent_guid: None,
            },
        ),
        audio_event(
            2,
            AudioEventPayload::SosStartSoundEvent {
                soundevent_guid: None,
                soundevent_hash: None,
                source_entity_index: None,
                seed: None,
                packed_params: None,
                start_time: None,
            },
        ),
        audio_event(1, AudioEventPayload::SvcStopSound { guid: None }),
        audio_event(
            0,
            AudioEventPayload::SvcSounds {
                reliable_sound: None,
                sounds: vec![SvcSoundEntry {
                    origin_x: None,
                    origin_y: None,
                    origin_z: None,
                    volume: None,
                    delay_value: None,
                    sequence_number: None,
                    entity_index: None,
                    channel: None,
                    pitch: None,
                    flags: None,
                    sound_num: None,
                    sound_num_handle: None,
                    speaker_entity: None,
                    random_seed: None,
                    sound_level: None,
                    is_sentence: None,
                    is_ambient: None,
                    guid: None,
                    sound_resource_id: None,
                }],
            },
        ),
    ];
    let block = encode_audio_block(&events).unwrap();
    validate_audio_block(&block).unwrap();
    assert_eq!(u32::from_le_bytes(block[0..4].try_into().unwrap()), 7);

    let mut cursor = 4;
    for expected_tag in 1..=7 {
        assert_eq!(block[cursor], expected_tag);
        let payload_len =
            u32::from_le_bytes(block[cursor + 4..cursor + 8].try_into().unwrap()) as usize;
        assert!(payload_len >= AUDIO_COMMON_SIZE + 1);
        assert_eq!(
            u64::from_le_bytes(block[cursor + 12..cursor + 20].try_into().unwrap()),
            1000 + (expected_tag - 1) as u64
        );
        cursor += AUDIO_EVENT_HEADER_SIZE + payload_len;
    }
    assert_eq!(cursor, block.len());
}

#[test]
fn audio_block_rejects_duplicate_keys_and_malformed_known_records() {
    let first = audio_event(0, AudioEventPayload::SvcStopSound { guid: Some(1) });
    let mut duplicate = first.clone();
    duplicate.payload = AudioEventPayload::SosStopSoundEvent {
        soundevent_guid: Some(1),
    };
    assert!(encode_audio_block(&[first, duplicate]).is_err());

    // A known tag with no common 16-byte provenance must not validate.
    let malformed_common = vec![1, 0, 0, 0, 1, 0, 0, 0, AUDIO_TAG_SVC_STOP_SOUND];
    assert!(validate_audio_block(&malformed_common).is_err());
    // Count and declared payload lengths are independently checked.
    assert!(validate_audio_block(&[1, 0, 0, 0]).is_err());
    let truncated_payload = vec![1, 0, 0, 0, 255, 0, 0, 0, 4, 0, 0, 0];
    assert!(validate_audio_block(&truncated_payload).is_err());
}

#[test]
fn audio_block_skips_unknown_variants_by_declared_length() {
    let block = vec![1, 0, 0, 0, 99, 0, 0, 0, 3, 0, 0, 0, 9, 8, 7];
    validate_audio_block(&block).unwrap();
}

#[test]
fn v6_has_no_audio_block_and_v7_offset_is_validated() {
    assert!(audio_block_from_s2r_bytes(&header_with_version(6))
        .unwrap()
        .is_none());

    let audio = encode_audio_block(&[]).unwrap();
    let mut bytes = header_with_version(7);
    bytes[AUDIO_OFFSET_HEADER_BYTE..AUDIO_OFFSET_HEADER_BYTE + 4]
        .copy_from_slice(&(HEADER_SIZE).to_le_bytes());
    bytes.extend_from_slice(&audio);
    assert_eq!(
        audio_block_from_s2r_bytes(&bytes).unwrap(),
        Some(audio.as_slice())
    );

    bytes[AUDIO_OFFSET_HEADER_BYTE..AUDIO_OFFSET_HEADER_BYTE + 4]
        .copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(audio_block_from_s2r_bytes(&bytes).is_err());
}

#[test]
fn playback_bounds_include_dead_and_out_of_order_records() {
    let frames = [(25, 1), (30, 0), (10, 0), (20, 1)]
        .into_iter().map(|(tick, alive)| TickRecord { tick, alive, ..Default::default() })
        .collect();
    let records = HashMap::from([(1, frames)]);
    let catalog = CosmeticCatalog::from_records(&[1], &records, &[]).unwrap();
    assert_eq!((catalog.min_tick, catalog.max_tick), (10, 30));
    assert_eq!(catalog.alive_counts, [2]);
    assert_eq!(catalog.frame_indexes.len(), 2);
}

#[test]
fn repeated_cosmetics_preserve_bit_changes_and_unknown_frames() {
    let mut weapon = WeaponCosmeticObservation {
        item_definition_index: Some(1), paint_kit_id: Some(0),
        stickers: vec![StickerObservation { sticker_id: 5, slot: Some(0), wear: Some(0.0), ..Default::default() }],
        ..Default::default()
    };
    let row = |weapon_cosmetic: Option<WeaponCosmeticObservation>| TickRecord { alive: 1, weapon_cosmetic: weapon_cosmetic.map(Into::into), ..Default::default() };
    let mut frames = vec![row(None), row(Some(weapon.clone())), row(Some(weapon.clone()))];
    weapon.stickers[0].wear = Some(-0.0);
    frames.extend([row(Some(weapon.clone())), row(None), row(Some(weapon))]);
    let records = HashMap::from([(1, frames)]);
    let catalog = CosmeticCatalog::from_records(&[1], &records, &[]).unwrap();
    assert_eq!(catalog.frame_indexes, [(0, 0), (1, 0), (1, 0), (2, 0), (0, 0), (2, 0)]);
    assert_eq!(s2r_count(65535, "frames").unwrap(), u16::MAX);
    assert!(s2r_count(65536, "frames").is_err());
}

#[test]
fn cosmetic_schema_two_catalog_is_normalized_contiguous_and_json_safe() {
    let observation = WeaponCosmeticObservation {
        item_definition_index: Some(7),
        item_id: Some(0x0102_0304_0506_0708),
        paint_kit_id: Some(180),
        paint_seed: Some(42),
        wear: Some(0.123),
        quality: Some(4),
        stattrak: Some(1337),
        custom_name: Some("fixture AK".to_string()),
        stickers: vec![
            StickerObservation {
                sticker_id: 123,
                wear: Some(0.5),
                slot: Some(4),
                scale: Some(f32::NAN),
                rotation: Some(f32::INFINITY),
                offset_x: Some(-0.2),
                offset_y: Some(0.3),
                schema: Some(2),
            },
            StickerObservation {
                sticker_id: 0,
                wear: Some(0.1),
                slot: Some(5),
                scale: Some(0.2),
                rotation: Some(0.3),
                offset_x: None,
                offset_y: None,
                schema: None,
            },
        ],
        keychain: Some(KeychainObservation {
            keychain_id: 17,
            offset_x: Some(0.1),
            offset_y: Some(0.2),
            offset_z: Some(0.3),
            seed: Some(42),
            highlight: Some(7),
            sticker_id: Some(456),
            display_case_keychain_id: Some(37),
        }),
    };
    let glove = GloveCosmeticObservation {
        item_definition_index: Some(5030),
        item_id: Some(99),
        paint_kit_id: Some(10018),
        paint_seed: Some(9),
        wear: Some(0.6),
        quality: Some(3),
    };
    let mut records = HashMap::new();
    records.insert(
        2,
        vec![TickRecord {
            alive: 1,
            weapon_cosmetic: Some(observation.clone().into()),
            glove_cosmetic: Some(glove.clone()),
            ..Default::default()
        }],
    );
    records.insert(
        1,
        vec![TickRecord {
            alive: 1,
            weapon_cosmetic: Some(observation.into()),
            glove_cosmetic: Some(glove),
            ..Default::default()
        }],
    );

    let catalog = CosmeticCatalog::from_records(&[1, 2], &records, &[]).unwrap();
    assert_eq!(catalog.weapon_signatures.len(), 2);
    assert_eq!(catalog.glove_signatures.len(), 2);
    assert_eq!(
        catalog.weapon_index(records[&1][0].weapon_cosmetic.as_deref()),
        1
    );
    assert_eq!(
        catalog.glove_index(records[&1][0].glove_cosmetic.as_ref()),
        1
    );

    let metadata = serde_json::to_value(catalog.metadata()).unwrap();
    assert!(metadata["weapon_signatures"][0].is_null());
    assert_eq!(metadata["weapon_signatures"][1]["index"], 1);
    assert_eq!(metadata["glove_signatures"][1]["index"], 1);
    assert_eq!(
        metadata["weapon_signatures"][1]["stickers"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(metadata["schema_version"], COSMETIC_SCHEMA_VERSION);
    assert_eq!(metadata["weapon_signatures"][1]["stickers"][0]["slot"], 4);
    assert!(metadata["weapon_signatures"][1]["stickers"][0]
        .get("scale")
        .is_none());
    assert!(metadata["weapon_signatures"][1]["stickers"][0]
        .get("rotation")
        .is_none());
    assert_eq!(
        metadata["weapon_signatures"][1]["stickers"][0]["offset_x"].as_f64(),
        Some(f64::from(-0.2f32))
    );
    assert_eq!(
        metadata["weapon_signatures"][1]["keychain"]["keychain_id"],
        17
    );
    assert_eq!(
        metadata["weapon_signatures"][1]["keychain"]["sticker_id"],
        456
    );
}

#[test]
fn cosmetic_schema_version_is_pinned_independently_of_the_container() {
    assert_eq!(S2R_VERSION, 18, "AG2 recipe lane uses container v18");
    assert_eq!(COSMETIC_SCHEMA_VERSION, 2, "cosmetic metadata is schema 2");
}

#[test]
fn v6_frame_fixture_places_cosmetic_indexes_after_the_v5_prefix() {
    // This is a deliberately small deterministic byte builder for any
    // external reader certification: a v6 frame is a v5 39-byte prefix
    // followed by little-endian weapon/glove table indexes.
    let weapon_index = 0x0102_0304u32;
    let glove_index = 0xA0B0_C0D0u32;
    let mut frame = vec![0u8; FRAME_STRIDE as usize];
    frame[39..43].copy_from_slice(&weapon_index.to_le_bytes());
    frame[43..47].copy_from_slice(&glove_index.to_le_bytes());

    assert_eq!(frame.len(), 47);
    assert_eq!(
        u32::from_le_bytes(frame[39..43].try_into().unwrap()),
        weapon_index
    );
    assert_eq!(
        u32::from_le_bytes(frame[43..47].try_into().unwrap()),
        glove_index
    );
}

#[test]
fn missing_required_cosmetic_fields_use_the_zero_sentinel() {
    let catalog = CosmeticCatalog::new();
    assert_eq!(
        catalog.weapon_index(Some(&WeaponCosmeticObservation {
            paint_kit_id: Some(1),
            ..Default::default()
        })),
        0
    );
    assert_eq!(
        catalog.glove_index(Some(&GloveCosmeticObservation {
            item_definition_index: Some(5030),
            ..Default::default()
        })),
        0
    );
}

fn header_with_version(version: u16) -> Vec<u8> {
    let mut bytes = vec![0u8; HEADER_SIZE as usize];
    bytes[0..4].copy_from_slice(S2R_MAGIC);
    bytes[4..6].copy_from_slice(&version.to_le_bytes());
    bytes
}

fn current_file_bytes(section_count: u16) -> Vec<u8> {
    let sections: Vec<_> = (1..=section_count)
        .map(|tag| (tag, if tag == 12 { 2 } else { 1 }, if tag == 12 {
            super::super::utility::encode(Some(&parser::second_pass::utility::UtilityData {
                captured: true, ..Default::default() }), 0).unwrap().0
        } else { 0u32.to_le_bytes().to_vec() }, 0))
        .collect();
    let extension = encode_extension_block(&sections).unwrap();
    let mut bytes = header_with_version(S2R_VERSION);
    bytes[54..58].copy_from_slice(&HEADER_SIZE.to_le_bytes());
    bytes[58..62].copy_from_slice(&(extension.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&extension);
    bytes
}

#[test]
fn cached_file_and_byte_checks_agree_on_source_range_policy_and_damage() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("round.s2r");
    let source = dir.path().join("round.dem");
    std::fs::write(&source, b"test").unwrap();
    let json = serde_json::to_vec(&serde_json::json!({
        "source_cache_key": source_cache_key(&source), "replay_window_version": 2,
        "skip_buy_time": true, "padding": -1
    })).unwrap();
    let mut bytes = current_file_bytes(17);
    let extension = bytes.split_off(HEADER_SIZE as usize);
    bytes[8..12].copy_from_slice(&10u32.to_le_bytes());
    bytes[12..16].copy_from_slice(&100u32.to_le_bytes());
    bytes[20..24].copy_from_slice(&HEADER_SIZE.to_le_bytes());
    bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&json);
    bytes.resize(65536, 0);
    bytes[54..58].copy_from_slice(&65536u32.to_le_bytes());
    bytes.extend_from_slice(&extension);
    std::fs::write(&path, &bytes).unwrap();
    assert!(is_current_s2r_for(&path, true, 0));
    assert!(!is_current_s2r_for(&path, false, 0));
    assert!(cached_replay_matches(&bytes, &source, (100, 109), true, 0));
    assert!(!cached_replay_matches(&bytes, &source, (100, 110), true, 0));
    std::fs::write(&source, b"changed").unwrap();
    assert!(!cached_replay_matches(&bytes, &source, (100, 109), true, 0));
    bytes.pop();
    std::fs::write(&path, &bytes).unwrap();
    assert!(!is_current_s2r_for(&path, true, 0));
    assert!(!has_current_extensions(&bytes));
}

#[test]
fn current_version_file_is_accepted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.s2r");
    std::fs::write(&path, current_file_bytes(17)).unwrap();

    assert_eq!(read_s2r_version(&path), Some(S2R_VERSION));
    assert!(is_current_s2r(&path));
}

#[test]
fn current_cache_rejects_overlapping_sections_and_legacy_utility_schema() {
    let mut bytes = current_file_bytes(17);
    let first = HEADER_SIZE as usize + 8;
    let offset = bytes[first+4..first+8].to_vec();
    bytes[first+16+4..first+16+8].copy_from_slice(&offset);
    assert!(!has_current_extensions(&bytes));
    let mut bytes = current_file_bytes(17);
    let utility = first + 11*16;
    bytes[utility+2..utility+4].copy_from_slice(&1u16.to_le_bytes());
    assert!(!has_current_extensions(&bytes));
}

#[test]
fn current_version_missing_event_sections_is_not_current() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing-event-sections.s2r");
    std::fs::write(&path, current_file_bytes(5)).unwrap();

    assert_eq!(read_s2r_version(&path), Some(S2R_VERSION));
    assert!(!is_current_s2r(&path));
}

#[test]
fn current_version_missing_fire_bullets_section_is_not_current() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing-fire-bullets-section.s2r");
    std::fs::write(&path, current_file_bytes(7)).unwrap();

    assert_eq!(read_s2r_version(&path), Some(S2R_VERSION));
    assert!(!is_current_s2r(&path));
}

#[test]
fn current_version_missing_player_states_is_not_current() {
    assert!(!has_current_extensions(&current_file_bytes(8)));
    assert!(!has_current_extensions(&current_file_bytes(9)));
}

#[test]
fn pre_context_v18_cache_requires_refresh_without_changing_container_version() {
    assert!(!has_current_extensions(&current_file_bytes(15)));
    assert!(!has_current_extensions(&current_file_bytes(16)));
    assert!(has_current_extensions(&current_file_bytes(17)));
}

#[test]
fn collection_modifiers_join_both_players_and_keep_simultaneous_flags() {
    use parser::second_pass::kill_modifiers::*;
    let event = authority_event("player_death", 100, vec![
        ("attacker_steamid", Variant::U64(11)),
        ("user_steamid", Variant::U64(22)),
        ("weapon", Variant::String("awp".into())),
        ("headshot", Variant::Bool(true)), ("thrusmoke", Variant::Bool(true)),
        ("noscope", Variant::Bool(true)), ("attackerblind", Variant::Bool(true)),
        ("penetrated", Variant::I32(2)),
    ]);
    let players = HashMap::from([(11, 0), (22, 1), (33, 2)]);
    let mut kills = vec![
        KillEvent { tick: 100, killer_idx: 0, victim_idx: 1, ..Default::default() },
        KillEvent { tick: 100, killer_idx: 0, victim_idx: 2, ..Default::default() },
    ];
    let mut attacker = TickRecord { tick: 100, alive: 1, ..Default::default() };
    attacker.state.airborne = Some(true);
    let mut victim = TickRecord { tick: 99, alive: 1, ..Default::default() };
    victim.state.airborne = Some(false);
    let records = HashMap::from([(11, vec![attacker]), (22, vec![victim])]);
    enrich_kill_events(&mut kills, &[event], &players, &records);
    assert_eq!(kills[0].kill_flags, HEADSHOT | THROUGH_SMOKE | NOSCOPE | ATTACKER_BLIND | WALLBANG | ATTACKER_AIRBORNE);
    assert_eq!(kills[0].known_flags, 127);
    assert_eq!(kills[0].penetrated, Some(2));
    assert_eq!(kills[1].kill_flags, ATTACKER_AIRBORNE);
    assert_eq!(kills[1].known_flags, ATTACKER_AIRBORNE);
    assert_eq!(kills[1].penetrated, None);
}

#[test]
fn production_writer_exports_modifiers_and_states_for_rounds_and_collections() {
    use super::super::kill_collection_parser::PlayerInfo;
    let collection = Collection {
        collection_type: "SINGLE".into(), collection_num: 1, tick_duration: 2,
        map_name: "de_test".into(), killer_index: 10, killer_team: "T".into(),
        start_kill_tick: 100, end_kill_tick: 100, killer_name: "a".into(), steam_id: 11,
        demo_name: "fixture".into(), folder: String::new(), killer_radius: 0.0,
        victims_radius: 0.0, killer_move_distance: 0.0, victim_team: "CT".into(),
        round_start_tick: 99, round_end_tick: 101, round_freeze_end: 99, round: 1,
        weapons: "[awp]".into(), weapons_id: "[9]".into(), kill_ticks: "[100]".into(),
        victims_index: "[20]".into(), tick_parsed: 0,
    };
    let mut data = index_fixture_data(vec![
        PlayerInfo { player_name: "a".into(), steam_id: 11, killer_index: 10, team: "T".into() },
        PlayerInfo { player_name: "b".into(), steam_id: 22, killer_index: 20, team: "CT".into() },
    ]);
    data.collection_details.insert(1, vec![
        super::super::kill_collection_parser::CollectionDetail {
            collection_type: "SINGLE".into(), kill_tick: 100,
            killer_name: "a".into(), killer_steamid: 11,
            player_team: "T".into(), player_weapon: "awp".into(), player_weapon_id: 9,
            player_pos_x: 1.0, player_pos_y: 2.0, player_pos_z: 3.0,
            player_view_pitch: 0.0, player_view_yaw: 0.0,
            victim_name: "b".into(), victim_steamid: 22, victim_team: "CT".into(),
            victim_pos_x: 4.0, victim_pos_y: 5.0, victim_pos_z: 6.0,
            distance_to_enemy: 5.196, ticks_since_last_kill: 0,
            distance_moved_since_last_kill: 0.0, killer_index: 10, victim_index: 20,
        }
    ]);
    let rows = HashMap::from([(11, vec![TickRecord { tick: 100, alive: 1, ..Default::default() }]),
        (22, vec![TickRecord { tick: 99, alive: 1, ..Default::default() }])]);
    let events = vec![authority_event("player_death", 100, vec![
        ("attacker_steamid", Variant::U64(11)), ("user_steamid", Variant::U64(22)),
        ("weapon", Variant::String("awp".into())), ("headshot", Variant::Bool(true)),
        ("noscope", Variant::Bool(true)), ("thrusmoke", Variant::Bool(true)),
        ("attackerblind", Variant::Bool(false)), ("penetrated", Variant::I32(3)),
        ("attacker_is_airborne", Variant::Bool(true)), ("user_is_airborne", Variant::Bool(false)),
    ])];
    let dir = tempfile::tempdir().unwrap();
    for shared_round in [false, true] {
        let path = dir.path().join(format!("{shared_round}.s2r"));
        write_replay_s2r(&path, &rows, &collection, &data, &[], &[], &[],
            &GrenadeStats::default(), &[], 0, &[], &[], &[], &events, true,
            Some((99, 101)), shared_round, &[], Some(&parser::second_pass::utility::UtilityData { captured: true, ..Default::default() }), &[], &[], &[], &[]).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(has_current_extensions(&bytes));
        let offset = u32::from_le_bytes(bytes[28..32].try_into().unwrap()) as usize;
        assert_eq!(&bytes[offset..offset + 2], &1u16.to_le_bytes());
        let kill = &bytes[offset + 2..offset + 14];
        assert_eq!(kill[8], 55); // headshot + smoke + noscope + wallbang + airborne
        assert_eq!(kill[9], 127);
        assert_eq!(&kill[10..12], &3u16.to_le_bytes());
        let extension = u32::from_le_bytes(bytes[54..58].try_into().unwrap()) as usize;
        // S2EX includes model transforms (16) and source animation context (17).
        assert_eq!(u16::from_le_bytes(bytes[extension + 6..extension + 8].try_into().unwrap()), 17);
    }
}

#[test]
fn airborne_fallback_does_not_use_future_dead_or_stale_rows() {
    let players = HashMap::from([(11, 0)]);
    let mut rows = vec![
        TickRecord { tick: 98, alive: 1, ..Default::default() },
        TickRecord { tick: 100, alive: 0, ..Default::default() },
        TickRecord { tick: 101, alive: 1, ..Default::default() },
    ];
    for row in &mut rows { row.state.airborne = Some(true); }
    let mut kills = vec![KillEvent { tick: 100, killer_idx: 0, victim_idx: 255, ..Default::default() }];
    enrich_kill_events(&mut kills, &[], &players, &HashMap::from([(11, rows)]));
    assert_eq!(kills[0].known_flags, 0);
}

#[test]
fn diagnostic_interval_has_source_identity_and_exact_observations_without_collection_or_round() {
    use crate::tick_by_tick::kill_collection_parser::PlayerInfo;
    use super::super::button_press::{ButtonObservation, ButtonSource};
    let mut data = index_fixture_data(vec![PlayerInfo {
        player_name: "Observed player".into(), steam_id: 11, killer_index: 7, team: "T".into(),
    }]);
    data.demo_info.demo_path = "synthetic-source.dem".into();
    data.demo_info.demo_name = "synthetic-source".into();
    data.demo_info.map_name = "de_test".into();
    data.demo_info.game_version = "source-version".into();
    let rows = HashMap::from([(11, vec![
        TickRecord { tick: 100, steamid: 11, alive: 1,
            button_observation: Some(ButtonObservation { mask: 0, source: ButtonSource::MovementPrevious }), ..Default::default() },
        TickRecord { tick: 101, steamid: 11, alive: 1, fire: 1,
            button_observation: Some(ButtonObservation { mask: 1, source: ButtonSource::UserCommandState1 }), ..Default::default() },
        TickRecord { tick: 102, steamid: 11, alive: 1, fire: 1, ..Default::default() },
    ])]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("diagnostic.s2r");
    write_diagnostic_interval_s2r(&path, &rows, &data, &[], &[], &[], &[], &[], &[], &[], (99, 103), &[], None, &[], &[], &[], &[]).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(read_s2r_version(&path), Some(18));
    assert_eq!(u16::from_le_bytes(bytes[36..38].try_into().unwrap()), 47);
    assert_eq!(i32::from_le_bytes(bytes[12..16].try_into().unwrap()), 99);
    let meta_at = u32::from_le_bytes(bytes[20..24].try_into().unwrap()) as usize;
    let meta_len = u32::from_le_bytes(bytes[meta_at..meta_at+4].try_into().unwrap()) as usize;
    let meta: serde_json::Value = serde_json::from_slice(&bytes[meta_at+4..meta_at+4+meta_len]).unwrap();
    assert_eq!(meta["replay_scope"], "diagnostic_interval");
    assert_eq!(meta["source_demo_path"], "synthetic-source.dem");
    assert_eq!(meta["map_name"], "de_test");
    assert_eq!(meta["interval_start_tick"], 99);
    assert_eq!(meta["interval_end_tick"], 103);
    assert!(meta.as_object().unwrap().keys().all(|key|
        !key.starts_with("round") && !key.starts_with("killer") && !key.starts_with("collection")));
    let frames = u32::from_le_bytes(bytes[24..28].try_into().unwrap()) as usize;
    for (index, expected) in [0x2000u16, 0x6400, 0x0400].iter().enumerate() {
        assert_eq!(u16::from_le_bytes(bytes[frames+index*47+26..frames+index*47+28].try_into().unwrap()) & 0x7400, *expected);
    }
    let kills = u32::from_le_bytes(bytes[28..32].try_into().unwrap()) as usize;
    assert_eq!(u16::from_le_bytes(bytes[kills..kills+2].try_into().unwrap()), 0);
}

#[test]
fn diagnostic_interval_rejects_bad_windows_before_creating_output() {
    let data = index_fixture_data(vec![]);
    let rows = HashMap::from([(11, vec![TickRecord { tick: 100, alive: 1, ..Default::default() }])]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invalid.s2r");
    for interval in [(-1, 101), (102, 101), (0, 65535), (101, 102)] {
        assert!(write_diagnostic_interval_s2r(&path, &rows, &data, &[], &[], &[], &[], &[], &[], &[], interval, &[], None, &[], &[], &[], &[]).is_err());
        assert!(!path.exists());
    }
    let duplicate = HashMap::from([(11, vec![rows[&11][0].clone(), rows[&11][0].clone()])]);
    assert!(write_diagnostic_interval_s2r(&path, &duplicate, &data, &[], &[], &[], &[], &[], &[], &[], (100, 100), &[], None, &[], &[], &[], &[]).is_err());
    assert!(!path.exists());
}

#[test]
fn diagnostic_interval_routes_real_kill_and_fire_actors_without_a_collection_killer() {
    use crate::tick_by_tick::kill_collection_parser::PlayerInfo;
    let data = index_fixture_data(vec![
        PlayerInfo { player_name: "victim".into(), steam_id: 11, killer_index: 7, team: "CT".into() },
        PlayerInfo { player_name: "attacker".into(), steam_id: 22, killer_index: 3, team: "T".into() },
    ]);
    let rows = HashMap::from([
        (11, vec![TickRecord { tick: 100, steamid: 11, alive: 1, ..Default::default() }]),
        (22, vec![TickRecord { tick: 100, steamid: 22, alive: 1, ..Default::default() }]),
    ]);
    let death = |tick| authority_event("player_death", tick, vec![
        ("attacker_steamid", Variant::U64(22)), ("user_steamid", Variant::U64(11)),
        ("weapon", Variant::String("ak47".into())),
    ]);
    let fire = WeaponFireEvent { tick: 100, weapon: "ak47".into(), attacker_steamid: 22,
        hit_players: vec!["victim".into()], victim_steamids: vec![11], damages: vec![100],
        kill_flags: vec![true], impact_tick: Some(100) };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("actors.s2r");
    write_diagnostic_interval_s2r(&path, &rows, &data, &[], &[], &[fire], &[], &[], &[],
        &[death(50), death(100)], (100, 101), &[], None, &[], &[], &[], &[]).unwrap();
    let bytes = std::fs::read(path).unwrap();
    let kills = u32::from_le_bytes(bytes[28..32].try_into().unwrap()) as usize;
    assert_eq!(u16::from_le_bytes(bytes[kills..kills+2].try_into().unwrap()), 1);
    assert_eq!(i32::from_le_bytes(bytes[kills+2..kills+6].try_into().unwrap()), 100);
    assert_eq!(&bytes[kills+6..kills+8], &[1, 0]); // Sorted SteamID indices, not old entity indices.
    let shots = u32::from_le_bytes(bytes[42..46].try_into().unwrap()) as usize;
    assert_eq!(u16::from_le_bytes(bytes[shots..shots+2].try_into().unwrap()), 1);
    assert_eq!(i32::from_le_bytes(bytes[shots+2..shots+6].try_into().unwrap()), 100);
    assert_eq!(bytes[shots+10], 1); // Actual decoded attacker22.
    assert_eq!(bytes[shots+14], 0); // Victim11.
}

/// An output written by an older revision must not suppress regeneration.
#[test]
fn older_version_file_is_not_current() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.s2r");
    std::fs::write(&path, header_with_version(S2R_VERSION - 1)).unwrap();

    assert!(!is_current_s2r(&path));
}

#[test]
fn missing_truncated_and_foreign_files_are_not_current() {
    let dir = tempfile::tempdir().unwrap();

    let missing = dir.path().join("absent.s2r");
    assert!(!is_current_s2r(&missing));

    // Survivor of an interrupted write: correct magic, too short to be a header.
    let truncated = dir.path().join("truncated.s2r");
    std::fs::write(&truncated, b"S2RF\x05\x00").unwrap();
    assert!(!is_current_s2r(&truncated));

    let foreign = dir.path().join("foreign.s2r");
    std::fs::write(&foreign, vec![0u8; HEADER_SIZE as usize]).unwrap();
    assert!(!is_current_s2r(&foreign));
}
