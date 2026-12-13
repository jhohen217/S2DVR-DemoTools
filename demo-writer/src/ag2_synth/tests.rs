use super::*;

fn hex_to_bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn roundtrip_real_65539_source_control_recipes() {
    let ctx = RecipeContext::default();
    let fixtures: Vec<(&str, Vec<u8>, usize)> = vec![
        (
            "c310105204",
            vec![
                121, 0, 0, 0, 91, 3, 0, 24, 20, 0, 192, 255, 0, 8, 0, 0, 9, 9, 15, 0, 221,
                238, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
            109,
        ),
        (
            "84211c88806402a22a06",
            vec![
                72, 1, 0, 0, 91, 3, 0, 176, 203, 30, 85, 131, 65, 1, 0, 252, 15, 0, 98, 173,
                26, 80, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
            181,
        ),
        (
            "b4211c88806482a20ac8ce6149",
            vec![
                128, 2, 0, 0, 118, 249, 255, 223, 26, 0, 0, 20, 163, 0, 0, 252, 15, 128, 88, 1,
                16, 252, 15, 128, 197, 1, 0, 252, 251, 255, 3, 0, 148, 15, 0, 0, 108, 2, 104,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 63, 20, 130, 133, 75, 144, 130, 124, 66,
                0, 0, 128, 63,
            ],
            332,
        ),
        (
            "b421841382604238658ace6149",
            vec![
                201, 2, 0, 0, 130, 2, 0, 48, 10, 0, 192, 230, 0, 0, 40, 252, 31, 0, 128, 136,
                34, 86, 255, 255, 247, 0, 32, 64, 209, 125, 0, 0, 34, 148, 255, 63, 0, 64, 249,
                0, 0, 233, 61, 128, 134, 38, 0, 0, 0, 0, 128, 63, 20, 130, 133, 75, 144, 130,
                124, 66, 0, 0, 128, 63,
            ],
            376,
        ),
        (
            "3543082788034608a718444e08e1a8751253a805e49e832502",
            vec![
                123, 7, 0, 0, 84, 3, 0, 128, 9, 109, 49, 76, 246, 168, 198, 53, 88, 25, 0, 192,
                230, 0, 0, 40, 252, 31, 0, 128, 136, 98, 35, 0, 92, 247, 0, 32, 184, 7, 0, 1,
                10, 20, 255, 7, 0, 32, 66, 33, 214, 170, 1, 5, 0, 64, 115, 192, 13, 25, 0, 192,
                61, 128, 134, 60, 0, 127, 178, 66, 73, 3, 0, 0, 23, 127, 178, 66, 73, 3, 0, 0,
                39, 127, 178, 66, 73, 3, 0, 0, 33, 118, 178, 66, 73, 3, 0, 0,
            ],
            520,
        ),
        (
            "d4211c8810ce10920aca2e204ca76501",
            vec![
                131, 7, 0, 0, 84, 3, 0, 128, 201, 189, 60, 158, 149, 1, 0, 108, 14, 0, 96, 214,
                255, 1, 0, 136, 102, 239, 1, 64, 242, 63, 0, 136, 5, 192, 51, 11, 0, 208, 28,
                16, 224, 22, 64, 122, 15, 0, 47, 15, 0, 0, 212, 242, 0, 0, 115, 64, 128, 65, 0,
                233, 61, 0, 168, 60, 0, 127, 178, 66, 73, 3, 0, 0, 23, 127, 178, 66, 73, 3, 0,
                0, 39, 127, 178, 66, 73, 3, 0, 0, 33, 118, 178, 66, 73, 3, 0, 0,
            ],
            390,
        ),
    ];

    for (top_hex, pay, expected_bits) in fixtures {
        let top = hex_to_bytes(top_hex);
        let decoded = decode_recipe(&top, &pay, &ctx).unwrap();
        assert_eq!(decoded.consumed_payload_bits, expected_bits);

        let (re_top, re_pay) = encode_recipe(decoded.header, &decoded.tasks, &ctx, 0).unwrap();
        assert_eq!(re_top, top, "topology mismatch for {top_hex}");
        let full_bytes = expected_bits / 8;
        assert_eq!(re_pay[..full_bytes], pay[..full_bytes]);
        let rem = expected_bits % 8;
        if rem > 0 {
            let mask = (1u8 << rem) - 1;
            assert_eq!(re_pay[full_bytes] & mask, pay[full_bytes] & mask);
        }
    }
}

#[test]
fn codec_handles_cached_pose_and_all_mask_ops() {
    let ctx = RecipeContext::default();
    let tasks = vec![
        RecipeTask {
            type_id: TASK_SAMPLE,
            dependencies: smallvec::SmallVec::new(),
            payload: TaskPayload::Sample {
                resource_index: 852,
                normalized_time_raw16: 12345,
            },
        },
        RecipeTask {
            type_id: TASK_CACHE_STORE,
            dependencies: smallvec::smallvec![0],
            payload: TaskPayload::CachedPose { cache_id_raw6: 17 },
        },
        RecipeTask {
            type_id: TASK_CACHE_LOAD,
            dependencies: smallvec::SmallVec::new(),
            payload: TaskPayload::CachedPose { cache_id_raw6: 17 },
        },
        RecipeTask {
            type_id: TASK_BLEND,
            dependencies: smallvec::smallvec![0, 2],
            payload: TaskPayload::Blend {
                weight_raw8: 200,
                mask: Some(smallvec::smallvec![
                    MaskOp::Named { mask_index: 0 },
                    MaskOp::Constant { weight_raw8: 128 },
                    MaskOp::Lerp {
                        op0: 0,
                        op1: 1,
                        weight_raw8: 64,
                    },
                    MaskOp::Scale {
                        op0: 2,
                        weight_raw8: 192,
                    },
                    MaskOp::Combine { op0: 1, op1: 3 },
                ]),
            },
        },
        RecipeTask {
            type_id: TASK_AIM_CS,
            dependencies: smallvec::smallvec![3],
            payload: TaskPayload::AimCs(AimCsPayload {
                member74_raw16: 32768,
                member78_raw16: 33000,
                member80_raw8: 255,
                member84_raw8: 0,
                member88_raw8: 0,
                member7c_raw8: 210,
                member97_raw3: 3,
                member98_raw5: 15,
                member8c_raw8: 0,
                member90_raw8: 45,
                member95_raw3: 2,
                member96_raw5: 10,
                member70_raw6: 0,
                member94_raw1: 1,
            }),
        },
        RecipeTask {
            type_id: TASK_SNAP_WEAPON,
            dependencies: smallvec::smallvec![4],
            payload: TaskPayload::SnapWeapon { raw2: 1 },
        },
    ];
    let (top, pay) = encode_recipe(999, &tasks, &ctx, 96).unwrap();
    assert_eq!(pay.len(), 96);
    let dec = decode_recipe(&top, &pay, &ctx).unwrap();
    assert_eq!(dec.header, 999);
    assert_eq!(dec.tasks, tasks);
}

#[test]
fn body_yaw_solver_stationary_hold_and_turn_and_moving_align() {
    let mut solver = BodyYawSolver::new(0.0);
    // Stationary within +-58 deg holds exact yaw.
    assert_eq!(solver.step(10, 45.0, 0.0, 0.0, 250.0, true, 2), 0.0);
    assert_eq!(solver.step(11, -55.0, 0.5, 0.5, 250.0, true, 2), 0.0);

    // Exceeding 58 deg triggers smooth turning (does not snap instantaneously).
    let y1 = solver.step(12, 70.0, 0.0, 0.0, 250.0, true, 2);
    assert!(y1 > 0.0 && y1 < 70.0, "expected smooth partial turn, got {y1}");
    for t in 13..60 {
        solver.step(t, 70.0, 0.0, 0.0, 250.0, true, 2);
    }
    assert!(
        angle_diff(70.0, solver.yaw()).abs() <= 0.5,
        "expected convergence to 70, got {}",
        solver.yaw()
    );

    // Moving aligns smoothly toward eye yaw.
    let mut mv = BodyYawSolver::new(0.0);
    let m1 = mv.step(100, 40.0, 250.0, 0.0, 250.0, true, 2);
    assert!(m1 > 0.0 && m1 < 40.0);
    for t in 101..150 {
        mv.step(t, 40.0, 250.0, 0.0, 250.0, true, 2);
    }
    assert!(angle_diff(40.0, mv.yaw()).abs() < 0.01);

    // Airborne and ladder align immediately to eye yaw.
    assert_eq!(mv.step(200, -120.0, 100.0, 0.0, 250.0, false, 2), -120.0);
    assert_eq!(mv.step(201, 35.0, 0.0, 0.0, 250.0, true, 9), 35.0);
}

#[test]
fn blend2d_grid_weights_and_hull_projection() {
    let idle = blend2d_weights(&STANDING_POINTS, &STANDING_TRIS, &STANDING_HULL, [0.0, 0.0]);
    assert_eq!(idle.len(), 1);
    assert_eq!(idle[0].0, 0);

    let run_n = blend2d_weights(&STANDING_POINTS, &STANDING_TRIS, &STANDING_HULL, [250.0, 0.0]);
    assert!((run_n.iter().map(|x| x.1).sum::<f32>() - 1.0).abs() < 1e-4);
    assert!(run_n.iter().any(|&(pt, w)| pt == 1 && w > 0.99));

    let crouch_e = blend2d_weights(&CROUCH_POINTS, &CROUCH_TRIS, &CROUCH_HULL, [0.0, -85.0]);
    assert!((crouch_e.iter().map(|x| x.1).sum::<f32>() - 1.0).abs() < 1e-4);
    assert!(crouch_e.iter().any(|&(pt, w)| pt == 3 && w > 0.8));
}

#[test]
fn synthesizer_produces_decodable_65539_recipes_from_profiles() {
    let pdir = Path::new("D:/demoparser/DemoWriter/tools/upgrader/profiles");
    if !pdir.exists() {
        return;
    }
    let profiles = SynthProfiles::load(pdir).unwrap();
    let snap = PawnSnapshot {
        eye_angles: [2.0, 45.0, 0.0],
        active_weapon_handle: 0x0040_0064,
        ..Default::default()
    };
    let mut st = PawnSynthState::new(snap.clone(), &profiles, "weapon_ak47");
    for (i, &(vel, on_ground, fire)) in [
        ([0.0, 0.0, 0.0], true, false),
        ([215.0, 0.0, 0.0], true, false),
        ([215.0, 120.0, 0.0], true, true),
        ([180.0, 0.0, 150.0], false, false),
        ([0.0, 0.0, 0.0], true, false),
    ]
    .iter()
    .enumerate()
    {
        let tick = 100 + i as i32;
        let yaw = st.yaw_solver.step(tick, 45.0, vel[0], vel[1], 250.0, on_ground, 2);
        let (top, pay) = build_pawn_recipe(
            tick,
            1000 + tick as u32,
            yaw,
            vel,
            on_ground,
            !on_ground,
            fire,
            false,
            i == 0,
            &mut st,
            "weapon_ak47",
            &profiles,
        )
        .unwrap();
        assert!(
            pay.len() >= 32 && pay.len() <= RECIPE_PAYLOAD_BYTES && pay.len() % 4 == 0,
            "unexpected compact recipe length {}",
            pay.len()
        );
        let dec = decode_recipe(&top, &pay, &profiles.ctx).unwrap();
        assert_eq!(dec.header, 1000 + tick as u32);
        assert!(dec.tasks.len() >= 4);
        assert_eq!(dec.tasks[dec.tasks.len() - 2].type_id, TASK_AIM_CS);
        assert_eq!(dec.tasks[dec.tasks.len() - 1].type_id, TASK_SNAP_WEAPON);
    }
}

#[test]
fn airborne_blendspace_crouch_phase_and_additive_curves() {
    let pdir = Path::new("D:/demoparser/DemoWriter/tools/upgrader/profiles");
    if !pdir.exists() {
        return;
    }
    let profiles = SynthProfiles::load(pdir).unwrap();
    let rifle = profiles.loco(LocomotionBank::Rifle);
    for d in 0..4 {
        assert_ne!(rifle.jump_crouch_nesw[d], rifle.jump_nesw[d]);
        assert_ne!(rifle.inair_crouch_nesw[d], rifle.inair_nesw[d]);
    }

    let snap = PawnSnapshot {
        eye_angles: [0.0, 0.0, 0.0],
        active_weapon_handle: 0x0040_0064,
        ..Default::default()
    };
    let mut st = PawnSynthState::new(snap.clone(), &profiles, "weapon_ak47");
    let wpn = profiles.weapon_for("weapon_ak47");

    // Warmup ground running so had_ground_pose = true.
    for t in 0..6 {
        let yaw = st.yaw_solver.step(t, 0.0, 215.0, 0.0, 250.0, true, 2);
        let (top, pay) = build_pawn_recipe(
            t,
            100 + t as u32,
            yaw,
            [215.0, 0.0, 0.0],
            true,
            false,
            false,
            false,
            t == 0,
            &mut st,
            "weapon_ak47",
            &profiles,
        )
        .unwrap();
        decode_recipe(&top, &pay, &profiles.ctx).unwrap();
    }

    // Simulate jump -> air strafe -> mid-air crouch ramp -> fire -> land -> run.
    let mut inair_t16_standing = Vec::new();
    let mut inair_t16_crouching = Vec::new();
    let mut jump_add_weights = Vec::new();
    let mut land_add_weights = Vec::new();
    let mut desires_duck_no_blend_checked = false;

    for step in 0..56 {
        let tick = 6 + step;
        let on_ground = step >= 42;
        let jump_pulse = step == 0;
        let fire_pulse = step == 20;
        if step == 0 {
            st.snap.desires_duck = true;
            st.snap.duck_amount = 0.0;
        } else if !on_ground && (16..26).contains(&step) {
            st.snap.desires_duck = true;
            st.snap.duck_amount = ((step - 15) as f32 / 10.0).clamp(0.0, 1.0);
        } else if !on_ground && step >= 26 {
            st.snap.duck_amount = 1.0;
        } else if on_ground {
            st.snap.desires_duck = false;
            st.snap.duck_amount = if step == 42 { 0.5 } else { 0.0 };
        }

        // Rotate eye yaw smoothly across 45 deg and move diagonally mid-air.
        let eye_yaw = if !on_ground { (step as f32) * 2.5 } else { 0.0 };
        st.snap.eye_angles[1] = eye_yaw;
        let vel = if !on_ground {
            let rad = (eye_yaw + 45.0).to_radians();
            [225.0 * rad.cos(), 225.0 * rad.sin(), if step == 0 { 260.0 } else { 0.0 }]
        } else {
            [215.0, 0.0, 0.0]
        };

        let yaw = st.yaw_solver.step(tick, eye_yaw, vel[0], vel[1], 250.0, on_ground, 2);
        let (top, pay) = build_pawn_recipe(
            tick,
            100 + tick as u32,
            yaw,
            vel,
            on_ground,
            jump_pulse,
            fire_pulse,
            false,
            false,
            &mut st,
            "weapon_ak47",
            &profiles,
        )
        .unwrap();
        assert!(
            pay.len() >= 32 && pay.len() <= RECIPE_PAYLOAD_BYTES && pay.len() % 4 == 0,
            "unexpected compact recipe length {}",
            pay.len()
        );
        let dec = decode_recipe(&top, &pay, &profiles.ctx).unwrap();

        let sample_res: Vec<(u16, u16)> = dec
            .tasks
            .iter()
            .filter_map(|t| match t.payload {
                TaskPayload::Sample {
                    resource_index,
                    normalized_time_raw16,
                } => Some((resource_index, normalized_time_raw16)),
                _ => None,
            })
            .collect();

        // Tick 0 of takeoff: desires_duck=true with duck=0.0 must NOT snap to crouched clips,
        // and takeoff must blend ground locomotion into jump (both run/walk and jump samples present).
        if step == 0 {
            assert!(
                sample_res.iter().any(|&(r, _)| rifle.run.contains(&r) || rifle.walk.contains(&r)),
                "takeoff tick 0 must crossfade from ground locomotion"
            );
            assert!(
                sample_res.iter().any(|&(r, _)| r == rifle.jump_stand || rifle.jump_nesw.contains(&r)),
                "takeoff tick 0 must include standing jump clips"
            );
            assert!(
                !sample_res.iter().any(|&(r, _)| r == rifle.jump_crouch_stand || rifle.jump_crouch_nesw.contains(&r)),
                "desires_duck=true with duck=0.0 must not snap to crouch jump"
            );
            desires_duck_no_blend_checked = true;
        }

        // Pure airborne standing diagonal checks: multiple inair directional clips blended.
        if step == 28 {
            // Step 28 is full crouch + airborne diagonal
            let crouch_air_clips: Vec<u16> = sample_res
                .iter()
                .filter(|&&(r, _)| r == rifle.inair_crouch_stand || rifle.inair_crouch_nesw.contains(&r))
                .map(|&(r, _)| r)
                .collect();
            assert!(
                crouch_air_clips.len() >= 2,
                "crouched airborne diagonal must blend >=2 crouch clips, got {crouch_air_clips:?}"
            );
        }

        // Mid-crouch check (step == 20, duck == 0.5): blends both stand & crouch inair and weapon idle!
        if step == 20 {
            assert!(sample_res.iter().any(|&(r, _)| r == wpn.idle));
            assert!(sample_res.iter().any(|&(r, _)| r == wpn.idle_crouch));
            assert!(sample_res.iter().any(|&(r, _)| rifle.inair_nesw.contains(&r) || r == rifle.inair_stand));
            assert!(sample_res.iter().any(|&(r, _)| rifle.inair_crouch_nesw.contains(&r) || r == rifle.inair_crouch_stand));
        }

        // Record inair standing & crouched phase increments once past JUMP_DUR (~tick 26 -> step 26..36 vs reset stand)
        if (26..36).contains(&step) {
            if let Some(&(_, ph)) = sample_res.iter().find(|&&(r, _)| rifle.inair_crouch_nesw.contains(&r)) {
                inair_t16_crouching.push(ph);
            }
        }

        // Jump additive weight curve
        for t in &dec.tasks {
            if t.type_id == TASK_BLEND {
                if let TaskPayload::Blend { weight_raw8, mask: None } = t.payload {
                    let dep_r = t.dependencies[1] as usize;
                    let has_start = matches!(
                        dec.tasks[dep_r].payload,
                        TaskPayload::Sample { resource_index, .. }
                            if resource_index == rifle.jump_add_start || resource_index == rifle.jump_add_crouch_start
                    ) || dec.tasks[dep_r].dependencies.iter().any(|&d| matches!(
                        dec.tasks[d as usize].payload,
                        TaskPayload::Sample { resource_index, .. }
                            if resource_index == rifle.jump_add_start || resource_index == rifle.jump_add_crouch_start
                    ));
                    let has_land = matches!(
                        dec.tasks[dep_r].payload,
                        TaskPayload::Sample { resource_index, .. }
                            if resource_index == rifle.jump_add_land || resource_index == rifle.jump_add_crouch_land
                    ) || dec.tasks[dep_r].dependencies.iter().any(|&d| matches!(
                        dec.tasks[d as usize].payload,
                        TaskPayload::Sample { resource_index, .. }
                            if resource_index == rifle.jump_add_land || resource_index == rifle.jump_add_crouch_land
                    ));
                    if has_start && !on_ground {
                        jump_add_weights.push(weight_raw8);
                    }
                    if has_land && on_ground {
                        land_add_weights.push(weight_raw8);
                    }
                }
            }
        }

        // Track landing tick 0 crossfade
        if step == 42 {
            assert!(
                sample_res.iter().any(|&(r, _)| r == rifle.inair_crouch_stand || rifle.inair_crouch_nesw.contains(&r) || rifle.inair_nesw.contains(&r)),
                "landing tick 0 must crossfade from airborne clips"
            );
            assert!(
                sample_res.iter().any(|&(r, _)| rifle.run.contains(&r) || rifle.walk.contains(&r)),
                "landing tick 0 must crossfade into ground clips"
            );
        }
    }

    // Verify standing inair phase delta in a fresh standing jump
    let mut st_stand = PawnSynthState::new(snap, &profiles, "weapon_ak47");
    for step in 0..40 {
        let yaw = st_stand.yaw_solver.step(step, 0.0, 225.0, 0.0, 250.0, false, 2);
        let (top, pay) = build_pawn_recipe(
            step,
            200 + step as u32,
            yaw,
            [225.0, 0.0, 0.0],
            false,
            step == 0,
            false,
            false,
            false,
            &mut st_stand,
            "weapon_ak47",
            &profiles,
        )
        .unwrap();
        let dec = decode_recipe(&top, &pay, &profiles.ctx).unwrap();
        if step >= 28 {
            if let Some(t) = dec.tasks.iter().find_map(|t| match t.payload {
                TaskPayload::Sample { resource_index, normalized_time_raw16 }
                    if rifle.inair_nesw.contains(&resource_index) => Some(normalized_time_raw16),
                _ => None,
            }) {
                inair_t16_standing.push(t);
            }
        }
    }

    assert!(desires_duck_no_blend_checked);
    assert!(jump_add_weights.len() > 15);
    assert!(jump_add_weights[0] < 30, "jump_additive_start must ramp up from ~0, got {}", jump_add_weights[0]);
    assert!(jump_add_weights.iter().any(|&w| w == 255), "jump_additive_start must reach full 255");
    assert!(land_add_weights.len() > 8);
    assert!(land_add_weights[0] < 50, "jump_additive_land must ramp up from low weight, got {}", land_add_weights[0]);
    assert!(land_add_weights.iter().any(|&w| w == 255));

    let stand_step = (inair_t16_standing[1] as i32 - inair_t16_standing[0] as i32).rem_euclid(65536);
    let crouch_step = (inair_t16_crouching[1] as i32 - inair_t16_crouching[0] as i32).rem_euclid(65536);
    // Standing inair is 2/3s -> ~1536 raw16/tick (NOT ~3072 from 0.3333s). Crouched is 4/5s -> ~1280 raw16/tick.
    assert!((1450..=1620).contains(&stand_step), "standing inair tick delta {stand_step}");
    assert!((1200..=1360).contains(&crouch_step), "crouched inair tick delta {crouch_step}");
}

#[test]
fn extended_gameplay_animations_grenade_defuse_silencer_flinch_turn_elite() {
    let pdir = Path::new("D:/demoparser/DemoWriter/tools/upgrader/profiles");
    if !pdir.exists() {
        return;
    }
    let profiles = SynthProfiles::load(pdir).unwrap();
    let knife = profiles.loco(LocomotionBank::Knife);
    let rifle = profiles.loco(LocomotionBank::Rifle);

    // Verify newly wired clips exist cleanly on grenades, dualies, silencer, knife, defuse, flinch, turn.
    let smoke = profiles.weapon_for("weapon_smokegrenade");
    assert!(smoke.pullpin.is_some() && smoke.shoot.is_some() && smoke.shoot_alt.is_some());
    let elite = profiles.weapon_for("weapon_elite");
    assert!(elite.shoot.is_some() && elite.shoot_alt.is_some() && elite.shoot != elite.shoot_alt);
    let m4s = profiles.weapon_for("weapon_m4a1_silencer");
    assert!(m4s.silencer_attach.is_some() && m4s.silencer_detach.is_some());
    let awp = profiles.weapon_for("weapon_awp");

    let snap = PawnSnapshot {
        eye_angles: [0.0, 0.0, 0.0],
        active_weapon_handle: 0x0040_0064,
        ..Default::default()
    };
    let mut st = PawnSynthState::new(snap, &profiles, "weapon_smokegrenade");

    let sample_clips = |dec: &RecipeStream| -> Vec<u16> {
        dec.tasks
            .iter()
            .filter_map(|t| match t.payload {
                TaskPayload::Sample { resource_index, .. } => Some(resource_index),
                _ => None,
            })
            .collect()
    };

    // 1) Tick 0 without equip_pulse must NOT spuriously draw, and hand IK starts ON (255).
    let (t0, p0) = build_pawn_recipe_with_actions(
        0,
        100,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st,
        "weapon_smokegrenade",
        &profiles,
    )
    .unwrap();
    let d0 = decode_recipe(&t0, &p0, &profiles.ctx).unwrap();
    assert!(!sample_clips(&d0).contains(&smoke.draw));
    let aim0 = d0
        .tasks
        .iter()
        .find_map(|t| match &t.payload {
            TaskPayload::AimCs(a) => Some(a),
            _ => None,
        })
        .unwrap();
    assert_eq!(aim0.member80_raw8, 255);
    assert!(aim0.member7c_raw8 > 128);

    // 2) Grenade pull pin -> overhand throw -> underhand throw
    let (t1, p1) = build_pawn_recipe_with_actions(
        1,
        101,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            pin_pull_start: true,
            ..Default::default()
        },
        &mut st,
        "weapon_smokegrenade",
        &profiles,
    )
    .unwrap();
    let d1 = decode_recipe(&t1, &p1, &profiles.ctx).unwrap();
    assert!(sample_clips(&d1).contains(&smoke.pullpin.unwrap()));

    let (t2, p2) = build_pawn_recipe_with_actions(
        2,
        102,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            fire_pulse: true,
            throw_strength: 0.2,
            ..Default::default()
        },
        &mut st,
        "weapon_smokegrenade",
        &profiles,
    )
    .unwrap();
    let d2 = decode_recipe(&t2, &p2, &profiles.ctx).unwrap();
    assert!(sample_clips(&d2).contains(&smoke.shoot_alt.unwrap()));

    // 3) Dualies alternate right -> left
    st.snap.active_weapon_handle = 0x0040_0065;
    let (t3, p3) = build_pawn_recipe_with_actions(
        3,
        103,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            fire_pulse: true,
            ..Default::default()
        },
        &mut st,
        "weapon_elite",
        &profiles,
    )
    .unwrap();
    let d3 = decode_recipe(&t3, &p3, &profiles.ctx).unwrap();
    let (t4, p4) = build_pawn_recipe_with_actions(
        10,
        110,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            fire_pulse: true,
            ..Default::default()
        },
        &mut st,
        "weapon_elite",
        &profiles,
    )
    .unwrap();
    let d4 = decode_recipe(&t4, &p4, &profiles.ctx).unwrap();
    let c3 = sample_clips(&d3);
    let c4 = sample_clips(&d4);
    assert!(c3.contains(&elite.shoot_alt.unwrap()) && c4.contains(&elite.shoot.unwrap()));

    // 4) Silencer detach + flinch additive + defuse + stationary turn
    st.snap.active_weapon_handle = 0x0040_0066;
    let _ = build_pawn_recipe_with_actions(
        15,
        115,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            equip_pulse: true,
            ..Default::default()
        },
        &mut st,
        "weapon_m4a1_silencer",
        &profiles,
    )
    .unwrap();
    let (t5, p5) = build_pawn_recipe_with_actions(
        20,
        120,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            silencer_detach: true,
            flinch_group: Some(1),
            ..Default::default()
        },
        &mut st,
        "weapon_m4a1_silencer",
        &profiles,
    )
    .unwrap();
    let d5 = decode_recipe(&t5, &p5, &profiles.ctx).unwrap();
    let c5 = sample_clips(&d5);
    assert!(c5.contains(&m4s.silencer_detach.unwrap()) && c5.contains(&rifle.flinch_head));

    // 5) Bomb defuse loop + stationary turn clip + reload early end
    st.snap.is_defusing = true;
    st.yaw_solver.step(100, 65.0, 0.0, 0.0, 250.0, true, 2);
    let mut st_def = PawnSynthState::new(st.snap.clone(), &profiles, "weapon_knife");
    st_def.yaw_solver.step(100, 65.0, 0.0, 0.0, 250.0, true, 2);
    let (td, pd) = build_pawn_recipe_with_actions(
        101,
        201,
        st_def.yaw_solver.yaw(),
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_def,
        "weapon_knife",
        &profiles,
    )
    .unwrap();
    let dd = decode_recipe(&td, &pd, &profiles.ctx).unwrap();
    let cd = sample_clips(&dd);
    assert!(cd.contains(&knife.defuse_enter));
    assert!(cd.contains(&knife.turn_left_45));

    // 6) AWP recoil overlay still full weight past phase 0.35 (e.g., at 0.8s / 1.6s = phase 0.5).
    let mut st_awp = PawnSynthState::new(
        PawnSnapshot {
            active_weapon_handle: 0x0040_0067,
            ..Default::default()
        },
        &profiles,
        "weapon_awp",
    );
    build_pawn_recipe_with_actions(
        200,
        300,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions { fire_pulse: true, ..Default::default() },
        &mut st_awp,
        "weapon_awp",
        &profiles,
    )
    .unwrap();
    let (ta, pa) = build_pawn_recipe_with_actions(
        251,
        351,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_awp,
        "weapon_awp",
        &profiles,
    )
    .unwrap();
    let da = decode_recipe(&ta, &pa, &profiles.ctx).unwrap();
    assert!(sample_clips(&da).contains(&awp.shoot.unwrap()));
}

#[test]
fn game_event_pawn_handle_subclass_and_shotgun_shell_reload() {
    assert_eq!(decode_game_event_pawn_handle(237_174_903), Some(119));
    assert_eq!(decode_game_event_pawn_handle(-1_246_363_489), Some(159));
    assert_eq!(decode_game_event_pawn_handle(0), None);
    assert_eq!(decode_game_event_pawn_handle(-1), None);
    assert_eq!(decode_game_event_pawn_handle(INVALID_EHANDLE as i64), None);

    assert_eq!(
        map_subclass_id_to_weapon_name(4152478990),
        Some("weapon_m4a1_silencer")
    );
    assert_eq!(
        map_subclass_id_to_weapon_name(2343690088),
        Some("weapon_usp_silencer")
    );
    assert_eq!(
        map_subclass_id_to_weapon_name(3464182751),
        Some("weapon_cz75a")
    );
    let wst = WeaponEntityState {
        class_name: "CWeaponM4A1".to_owned(),
        subclass_id: Some(4152478990),
        ..Default::default()
    };
    assert_eq!(wst.weapon_name(), "weapon_m4a1_silencer");

    let pdir = Path::new("D:/demoparser/DemoWriter/tools/upgrader/profiles");
    if !pdir.exists() {
        return;
    }
    let profiles = SynthProfiles::load(pdir).unwrap();
    let xm = profiles.weapon_for("weapon_xm1014");
    let xm_reload = xm.reload.unwrap();
    let mut st = PawnSynthState::new(
        PawnSnapshot {
            active_weapon_handle: 0x0040_0088,
            ..Default::default()
        },
        &profiles,
        "weapon_xm1014",
    );

    let sample_clips = |top: &[u8], pay: &[u8]| -> Vec<u16> {
        decode_recipe(top, pay, &profiles.ctx)
            .unwrap()
            .tasks
            .iter()
            .filter_map(|t| match t.payload {
                TaskPayload::Sample { resource_index, .. } => Some(resource_index),
                _ => None,
            })
            .collect()
    };

    // Start XM1014 shell reload at tick 0; reload_dur is ~1.733s (~111 ticks).
    let (t0, p0) = build_pawn_recipe_with_actions(
        0,
        100,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            reload_pulse: true,
            ..Default::default()
        },
        &mut st,
        "weapon_xm1014",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&t0, &p0).contains(&xm_reload));

    // Past 1.733s (e.g. tick 120 = 1.875s) while in_reload still active -> loops shell reload clip.
    let (t_loop, p_loop) = build_pawn_recipe_with_actions(
        120,
        220,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st,
        "weapon_xm1014",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&t_loop, &p_loop).contains(&xm_reload));

    // Once reload_end_pulse arrives, reload finishes and clears in_reload.
    let _ = build_pawn_recipe_with_actions(
        140,
        240,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            reload_end_pulse: true,
            ..Default::default()
        },
        &mut st,
        "weapon_xm1014",
        &profiles,
    )
    .unwrap();
    let (t_done, p_done) = build_pawn_recipe_with_actions(
        260,
        360,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st,
        "weapon_xm1014",
        &profiles,
    )
    .unwrap();
    assert!(!sample_clips(&t_done, &p_done).contains(&xm_reload));
}

#[test]
fn third_person_c4_planting_flashed_backstab_ladder_dir_and_respawn_reset() {
    let pdir = Path::new("D:/demoparser/DemoWriter/tools/upgrader/profiles");
    if !pdir.exists() {
        return;
    }
    let profiles = SynthProfiles::load(pdir).unwrap();
    let knife = profiles.loco(LocomotionBank::Knife);
    let backstab = profiles.weapon_for("weapon_knife").shoot_backstab.unwrap();

    let sample_clips = |top: &[u8], pay: &[u8]| -> Vec<u16> {
        decode_recipe(top, pay, &profiles.ctx)
            .unwrap()
            .tasks
            .iter()
            .filter_map(|t| match t.payload {
                TaskPayload::Sample { resource_index, .. } => Some(resource_index),
                _ => None,
            })
            .collect()
    };

    let mut st = PawnSynthState::new(
        PawnSnapshot {
            active_weapon_handle: 0x0040_0091,
            eye_angles: [0.0, 0.0, 0.0],
            ..Default::default()
        },
        &profiles,
        "weapon_c4",
    );

    // 1) C4 planting overlay (standing -> crouched)
    let (tp0, pp0) = build_pawn_recipe_with_actions(
        10,
        110,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            c4_plant_start: true,
            ..Default::default()
        },
        &mut st,
        "weapon_c4",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&tp0, &pp0).contains(&profiles.planting));

    st.snap.duck_amount = 1.0;
    let (tp1, pp1) = build_pawn_recipe_with_actions(
        20,
        120,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st,
        "weapon_c4",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&tp1, &pp1).contains(&profiles.planting_crouch));

    // 2) Flashed overlay once C4 planting ends
    st.snap.duck_amount = 0.0;
    st.snap.flash_duration = 2.5;
    let (tf, pf) = build_pawn_recipe_with_actions(
        30,
        130,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            c4_plant_end: true,
            ..Default::default()
        },
        &mut st,
        "weapon_c4",
        &profiles,
    )
    .unwrap();
    let cf = sample_clips(&tf, &pf);
    assert!(!cf.contains(&profiles.planting));
    assert!(cf.contains(&profiles.flashed));

    // 3) Knife backstab uses backstab_knife
    st.snap.flash_duration = 0.0;
    st.snap.active_weapon_handle = 0x0040_0092;
    let (tb, pb) = build_pawn_recipe_with_actions(
        40,
        140,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            fire_pulse: true,
            knife_backstab: true,
            ..Default::default()
        },
        &mut st,
        "weapon_knife",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&tb, &pb).contains(&backstab));

    // 4) Directional ladder: eye yaw 0 looking opposite ladder normal (-1, 0, 0) -> ladder_facing_fast;
    //    looking same direction as normal (+1, 0, 0) -> ladder_back_fast.
    st.snap.move_type = 9;
    st.snap.ladder_normal = [-1.0, 0.0, 0.0];
    let (tl_face, pl_face) = build_pawn_recipe_with_actions(
        50,
        150,
        0.0,
        [0.0, 0.0, 120.0],
        false,
        PawnTickActions::default(),
        &mut st,
        "weapon_knife",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&tl_face, &pl_face).contains(&knife.ladder_fast));

    st.snap.ladder_normal = [1.0, 0.0, 0.0];
    let (tl_back, pl_back) = build_pawn_recipe_with_actions(
        51,
        151,
        0.0,
        [0.0, 0.0, 120.0],
        false,
        PawnTickActions::default(),
        &mut st,
        "weapon_knife",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&tl_back, &pl_back).contains(&knife.ladder_back_fast));
}

#[test]
fn secondary_weapon_variants_and_planted_locomotion_transitions() {
    let pdir = Path::new("D:/demoparser/DemoWriter/tools/upgrader/profiles");
    if !pdir.exists() {
        return;
    }
    let profiles = SynthProfiles::load(pdir).unwrap();
    let rifle = profiles.loco(LocomotionBank::Rifle);
    let cz = profiles.weapon_for("weapon_cz75a");
    let ak = profiles.weapon_for("weapon_ak47");
    let bf = profiles.weapon_for("weapon_knife_butterfly");

    assert!(cz.draw2.is_some() && cz.reload2.is_some() && cz.reload2_empty.is_some());
    assert!(ak.reload_silent.is_some());
    assert!(bf.draw2.is_some());

    let sample_clips = |top: &[u8], pay: &[u8]| -> Vec<u16> {
        decode_recipe(top, pay, &profiles.ctx)
            .unwrap()
            .tasks
            .iter()
            .filter_map(|t| match t.payload {
                TaskPayload::Sample { resource_index, .. } => Some(resource_index),
                _ => None,
            })
            .collect()
    };

    // 1) CZ75-Auto: 1st draw -> draw_cz75a, 2nd draw -> draw2_cz75a;
    //    1st reload -> reload_cz75a, 2nd tactical reload -> reload2_cz75a, 2nd empty -> reload2_empty_cz75a.
    let mut st_cz = PawnSynthState::new(
        PawnSnapshot {
            active_weapon_handle: 0x0040_0098,
            ..Default::default()
        },
        &profiles,
        "weapon_knife",
    );
    st_cz.snap.active_weapon_handle = 0x0040_0099;
    let (d1t, d1p) = build_pawn_recipe_with_actions(
        10,
        110,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_cz,
        "weapon_cz75a",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&d1t, &d1p).contains(&cz.draw));

    st_cz.snap.active_weapon_handle = 0x0040_0098;
    let _ = build_pawn_recipe_with_actions(
        135,
        235,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_cz,
        "weapon_knife",
        &profiles,
    )
    .unwrap();
    st_cz.snap.active_weapon_handle = 0x0040_0099;
    let (d2t, d2p) = build_pawn_recipe_with_actions(
        145,
        245,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_cz,
        "weapon_cz75a",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&d2t, &d2p).contains(&cz.draw2.unwrap()));

    let (r1t, r1p) = build_pawn_recipe_with_actions(
        230,
        330,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            reload_pulse: true,
            ..Default::default()
        },
        &mut st_cz,
        "weapon_cz75a",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&r1t, &r1p).contains(&cz.reload.unwrap()));

    let (r2t, r2p) = build_pawn_recipe_with_actions(
        420,
        520,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            reload_pulse: true,
            reload_second_mag: true,
            reload_empty: false,
            ..Default::default()
        },
        &mut st_cz,
        "weapon_cz75a",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&r2t, &r2p).contains(&cz.reload2.unwrap()));

    let (r3t, r3p) = build_pawn_recipe_with_actions(
        620,
        720,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            reload_pulse: true,
            reload_second_mag: true,
            reload_empty: true,
            ..Default::default()
        },
        &mut st_cz,
        "weapon_cz75a",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&r3t, &r3p).contains(&cz.reload2_empty.unwrap()));

    // 2) Stealth reload clip + Butterfly rare draw2 roll coverage
    let (rst, rsp) = build_pawn_recipe_with_actions(
        820,
        920,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            reload_pulse: true,
            reload_stealth: true,
            ..Default::default()
        },
        &mut st_cz,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&rst, &rsp).contains(&ak.reload_silent.unwrap()));

    let mut saw_draw = false;
    let mut saw_draw2 = false;
    let bf_h = 0x0040_009A;
    let mut st_bf = PawnSynthState::new(
        PawnSnapshot {
            active_weapon_handle: bf_h,
            ..Default::default()
        },
        &profiles,
        "weapon_knife_butterfly",
    );
    for tk in 0..15 {
        let (bt, bp) = build_pawn_recipe_with_actions(
            tk,
            100 + tk as u32,
            0.0,
            [0.0, 0.0, 0.0],
            true,
            PawnTickActions {
                equip_pulse: true,
                ..Default::default()
            },
            &mut st_bf,
            "weapon_knife_butterfly",
            &profiles,
        )
        .unwrap();
        let clips = sample_clips(&bt, &bp);
        if clips.contains(&bf.draw) {
            saw_draw = true;
        }
        if clips.contains(&bf.draw2.unwrap()) {
            saw_draw2 = true;
        }
    }
    assert!(saw_draw && saw_draw2);

    // 3) Planted start -> run -> E-to-W counter-strafe -> fast-twitch ADAD jig
    let mut st_mv = PawnSynthState::new(
        PawnSnapshot {
            active_weapon_handle: 0x0040_00A0,
            eye_angles: [0.0, 0.0, 0.0],
            ..Default::default()
        },
        &profiles,
        "weapon_ak47",
    );
    // Idle at tick 0
    let _ = build_pawn_recipe_with_actions(
        0,
        100,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_mv,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();

    // Start running North -> triggers planted_start[0] (North)
    let (ts0, ps0) = build_pawn_recipe_with_actions(
        1,
        101,
        0.0,
        [180.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_mv,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    let cs0 = sample_clips(&ts0, &ps0);
    assert!(cs0.contains(&rifle.planted_start[0]) && cs0.contains(&rifle.idle));

    // Handoff at tick 10 (9 ticks = 0.14s into [0.11..0.31]) blends planted_start_n -> run/walk
    let (ts_ho, ps_ho) = build_pawn_recipe_with_actions(
        10,
        110,
        0.0,
        [215.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_mv,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    let cs_ho = sample_clips(&ts_ho, &ps_ho);
    assert!(
        cs_ho.contains(&rifle.planted_start[0])
            && (cs_ho.contains(&rifle.run[0]) || cs_ho.contains(&rifle.walk[0]))
    );

    // Establish steady run East (local_left = -215) at ticks 30..35, then reverse West (+215) at tick 36
    for t in 30..=35 {
        let _ = build_pawn_recipe_with_actions(
            t,
            100 + t as u32,
            0.0,
            [0.0, -215.0, 0.0],
            true,
            PawnTickActions::default(),
            &mut st_mv,
            "weapon_ak47",
            &profiles,
        )
        .unwrap();
    }
    let (trev, prev) = build_pawn_recipe_with_actions(
        36,
        136,
        0.0,
        [0.0, 215.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_mv,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    let crev = sample_clips(&trev, &prev);
    assert!(
        crev.contains(&rifle.planted_rev_run[0][0])
            || crev.contains(&rifle.planted_rev_run[0][1]),
        "expected E->W planted reversal clip, got {:?}",
        crev
    );

    // Continue moving West for ticks 37..44 then reverse East quickly at tick 45 -> triggers fast_twitch!
    for t in 37..=44 {
        let _ = build_pawn_recipe_with_actions(
            t,
            100 + t as u32,
            0.0,
            [0.0, 215.0, 0.0],
            true,
            PawnTickActions::default(),
            &mut st_mv,
            "weapon_ak47",
            &profiles,
        )
        .unwrap();
    }
    let (ttw, ptw) = build_pawn_recipe_with_actions(
        45,
        145,
        0.0,
        [0.0, -215.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_mv,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    let ctw = sample_clips(&ttw, &ptw);
    assert!(
        ctw.contains(&rifle.planted_rev_run[1][0])
            || ctw.contains(&rifle.planted_rev_run[1][1])
            || rifle.planted_fast_twitch.is_some_and(|c| ctw.contains(&c)),
        "expected W->E / twitch planted clip, got {:?}",
        ctw
    );
}

#[test]
fn review_fixes_reload_draw_and_planted_edge_cases() {
    let pdir = Path::new("D:/demoparser/DemoWriter/tools/upgrader/profiles");
    if !pdir.exists() {
        return;
    }
    let profiles = SynthProfiles::load(pdir).unwrap();
    let knife = profiles.loco(LocomotionBank::Knife);
    let rifle = profiles.loco(LocomotionBank::Rifle);
    let cz = profiles.weapon_for("weapon_cz75a");
    let ak = profiles.weapon_for("weapon_ak47");

    let sample_clips = |top: &[u8], pay: &[u8]| -> Vec<u16> {
        decode_recipe(top, pay, &profiles.ctx)
            .unwrap()
            .tasks
            .iter()
            .filter_map(|t| match t.payload {
                TaskPayload::Sample { resource_index, .. } => Some(resource_index),
                _ => None,
            })
            .collect()
    };

    // 1) Fresh spawn holding CZ75 + equip_pulse plays initial draw_cz75a (not draw2_cz75a)
    let cz_h = 0x0040_009B;
    let knife_h = 0x0040_009C;
    let mut st_spawn = PawnSynthState::new(
        PawnSnapshot {
            active_weapon_handle: cz_h,
            ..Default::default()
        },
        &profiles,
        "weapon_cz75a",
    );
    let (t0, p0) = build_pawn_recipe_with_actions(
        0,
        100,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            equip_pulse: true,
            ..Default::default()
        },
        &mut st_spawn,
        "weapon_cz75a",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&t0, &p0).contains(&cz.draw));

    // 2) Mid-round start holding CZ75 without equip_pulse, switch to knife then back -> draw2_cz75a
    let mut st_mid = PawnSynthState::new(
        PawnSnapshot {
            active_weapon_handle: cz_h,
            ..Default::default()
        },
        &profiles,
        "weapon_cz75a",
    );
    st_mid.snap.active_weapon_handle = knife_h;
    let _ = build_pawn_recipe_with_actions(
        10,
        110,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_mid,
        "weapon_knife",
        &profiles,
    )
    .unwrap();
    st_mid.snap.active_weapon_handle = cz_h;
    let (t2, p2) = build_pawn_recipe_with_actions(
        20,
        120,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_mid,
        "weapon_cz75a",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&t2, &p2).contains(&cz.draw2.unwrap()));

    // 3) Adjacent-tick duplicate reload_pulse without meta must not clobber reload2_empty_cz75a or reload_ak_silent,
    //    and reload_stealth_upgrade switches active reload clip while preserving start_tick
    let (rt1, rp1) = build_pawn_recipe_with_actions(
        100,
        200,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            reload_pulse: true,
            reload_second_mag: true,
            reload_empty: true,
            ..Default::default()
        },
        &mut st_mid,
        "weapon_cz75a",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&rt1, &rp1).contains(&cz.reload2_empty.unwrap()));
    let (rt2, rp2) = build_pawn_recipe_with_actions(
        101,
        201,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            reload_pulse: true,
            ..Default::default()
        },
        &mut st_mid,
        "weapon_cz75a",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&rt2, &rp2).contains(&cz.reload2_empty.unwrap()));
    assert_eq!(st_mid.upper_action.as_ref().unwrap().start_tick, 100);

    let mut st_ak = PawnSynthState::new(
        PawnSnapshot {
            active_weapon_handle: 0x0040_009D,
            ..Default::default()
        },
        &profiles,
        "weapon_ak47",
    );
    let _ = build_pawn_recipe_with_actions(
        10,
        110,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            reload_pulse: true,
            ..Default::default()
        },
        &mut st_ak,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    let (ak_t, ak_p) = build_pawn_recipe_with_actions(
        13,
        113,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions {
            reload_stealth_upgrade: true,
            ..Default::default()
        },
        &mut st_ak,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&ak_t, &ak_p).contains(&ak.reload_silent.unwrap()));
    assert_eq!(st_ak.upper_action.as_ref().unwrap().start_tick, 10);

    // 4) Weapon bank swap clears Knife ActivePlantedTrans instead of mixing with Rifle locomotion
    let mut st_bank = PawnSynthState::new(
        PawnSnapshot {
            active_weapon_handle: knife_h,
            ..Default::default()
        },
        &profiles,
        "weapon_knife",
    );
    let _ = build_pawn_recipe_with_actions(
        0,
        100,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_bank,
        "weapon_knife",
        &profiles,
    )
    .unwrap();
    let _ = build_pawn_recipe_with_actions(
        1,
        101,
        0.0,
        [180.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_bank,
        "weapon_knife",
        &profiles,
    )
    .unwrap();
    assert!(st_bank.planted_trans.is_some());
    st_bank.snap.active_weapon_handle = 0x0040_009E;
    let (bk_t, bk_p) = build_pawn_recipe_with_actions(
        2,
        102,
        0.0,
        [200.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_bank,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    assert!(st_bank.planted_trans.is_none());
    assert!(!sample_clips(&bk_t, &bk_p).contains(&knife.planted_start[0]));

    // 5) Slow start (h_speed=8 on tick 1 -> h_speed=60 on tick 2) still triggers planted_start,
    //    and final tick of handoff (w_out == 255) skips redundant planted_start blend
    let mut st_slow = PawnSynthState::new(
        PawnSnapshot {
            active_weapon_handle: 0x0040_009F,
            ..Default::default()
        },
        &profiles,
        "weapon_ak47",
    );
    let _ = build_pawn_recipe_with_actions(
        0,
        100,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_slow,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    let _ = build_pawn_recipe_with_actions(
        1,
        101,
        0.0,
        [8.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_slow,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    let (sl_t, sl_p) = build_pawn_recipe_with_actions(
        2,
        102,
        0.0,
        [60.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_slow,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&sl_t, &sl_p).contains(&rifle.planted_start[0]));
    // Tick 20 -> age = 18 * (1/64) = 0.28125, u = (0.28125 - 0.11 + 1/64)/0.20 = 0.9344 -> w_out=254
    // Tick 21 -> age = 19 * (1/64) = 0.296875, u = (0.296875 - 0.11 + 1/64)/0.20 >= 1.0 -> w_out=255 -> falls through!
    let (fn_t, fn_p) = build_pawn_recipe_with_actions(
        21,
        121,
        0.0,
        [215.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_slow,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    assert!(st_slow.planted_trans.is_none());
    assert!(!sample_clips(&fn_t, &fn_p).contains(&rifle.planted_start[0]));

    // 6) Counter-strafe passing through a zero-velocity tick triggers planted_rev_* (E->W) instead of planted_start_w
    let mut st_cs = PawnSynthState::new(
        PawnSnapshot {
            active_weapon_handle: 0x0040_00A1,
            ..Default::default()
        },
        &profiles,
        "weapon_ak47",
    );
    for t in 0..=4 {
        let _ = build_pawn_recipe_with_actions(
            t,
            100 + t as u32,
            0.0,
            [0.0, -215.0, 0.0],
            true,
            PawnTickActions::default(),
            &mut st_cs,
            "weapon_ak47",
            &profiles,
        )
        .unwrap();
    }
    // 1 tick at 0 velocity
    let _ = build_pawn_recipe_with_actions(
        5,
        105,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_cs,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    // Low opposing speed tick (20.0 -> West) must not start planted_start_w
    let (cs1_t, cs1_p) = build_pawn_recipe_with_actions(
        6,
        106,
        0.0,
        [0.0, 20.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_cs,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    assert!(!sample_clips(&cs1_t, &cs1_p).contains(&rifle.planted_start[6]));
    // Full opposing speed tick (120.0 -> West) must trigger planted_rev_run E->W
    let (cs2_t, cs2_p) = build_pawn_recipe_with_actions(
        7,
        107,
        0.0,
        [0.0, 120.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_cs,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    let cs2_clips = sample_clips(&cs2_t, &cs2_p);
    assert!(
        cs2_clips.contains(&rifle.planted_rev_run[0][0])
            || cs2_clips.contains(&rifle.planted_rev_run[0][1]),
        "expected E->W planted reversal after 0-vel tick, got {:?}",
        cs2_clips
    );

    // 7) Mid-round start holding CZ75, drop to INVALID_EHANDLE, then re-pickup same handle -> draw2_cz75a
    let mut st_drop = PawnSynthState::new(
        PawnSnapshot {
            active_weapon_handle: cz_h,
            ..Default::default()
        },
        &profiles,
        "weapon_cz75a",
    );
    st_drop.snap.active_weapon_handle = INVALID_EHANDLE;
    let _ = build_pawn_recipe_with_actions(
        10,
        110,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_drop,
        "weapon_knife",
        &profiles,
    )
    .unwrap();
    st_drop.snap.active_weapon_handle = cz_h;
    let (rep_t, rep_p) = build_pawn_recipe_with_actions(
        20,
        120,
        0.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st_drop,
        "weapon_cz75a",
        &profiles,
    )
    .unwrap();
    assert!(sample_clips(&rep_t, &rep_p).contains(&cz.draw2.unwrap()));
}

#[test]
fn compact_dynamic_recipe_roundtrip() {
    let pdir = Path::new("D:/demoparser/DemoWriter/tools/upgrader/profiles");
    if !pdir.exists() {
        return;
    }
    let profiles = SynthProfiles::load(pdir).unwrap();
    let mut st = PawnSynthState::new(PawnSnapshot::default(), &profiles, "weapon_ak47");
    let (top, pay) = build_pawn_recipe_with_actions(
        100,
        1000,
        45.0,
        [0.0, 0.0, 0.0],
        true,
        PawnTickActions::default(),
        &mut st,
        "weapon_ak47",
        &profiles,
    )
    .unwrap();
    assert!(
        (32..RECIPE_PAYLOAD_BYTES).contains(&pay.len()) && pay.len() % 4 == 0,
        "unexpected compact recipe length {}",
        pay.len()
    );
    let dec = decode_recipe(&top, &pay, &profiles.ctx).unwrap();
    assert_eq!(dec.header, 1000);
    assert!(dec.tasks.len() >= 4);
}

#[test]
fn agent_mesh_group_table_dual_key_and_profiles_serde_roundtrip() {
    let pdir = Path::new("D:/demoparser/DemoWriter/tools/upgrader/profiles");
    if !pdir.exists() {
        return;
    }
    let profiles = SynthProfiles::load(pdir).unwrap();
    assert_eq!(profiles.agent_mesh_groups.len(), 80);

    let sas_ag = crate::upgrader::wire::source2_resource_id("agents/models/ctm_sas/ctm_sas.vmdl");
    let sas_leg = crate::upgrader::wire::source2_resource_id("characters/models/ctm_sas/ctm_sas.vmdl");
    assert_eq!(profiles.agent_mesh_groups.resolve(sas_ag, false), Some((5u64, &[0, 0][..])));
    assert_eq!(profiles.agent_mesh_groups.resolve(sas_leg, true), Some((6u64, &[1, 0][..])));

    let diver_ag = crate::upgrader::wire::source2_resource_id(
        "agents/models/ctm_diver/ctm_diver_varianta.vmdl",
    );
    assert_eq!(profiles.agent_mesh_groups.resolve(diver_ag, false), Some((17u64, &[0, 0][..])));
    assert_eq!(profiles.agent_mesh_groups.resolve(diver_ag, true), Some((33u64, &[0, 1][..])));

    let rt: SynthProfiles =
        serde_json::from_slice(&serde_json::to_vec(&profiles).unwrap()).unwrap();
    assert_eq!(rt.agent_mesh_groups.len(), 80);
    assert_eq!(rt.agent_mesh_groups.resolve(sas_leg, true), Some((6u64, &[1, 0][..])));
}
