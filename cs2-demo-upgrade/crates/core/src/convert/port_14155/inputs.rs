use super::FL_ONGROUND;
use super::ag2_symbols::{Ag2Inputs, Ag2Symbols};
use super::tracker::{MOVETYPE_LADDER, PawnState};
use super::weapons::{TICK_RATE_HZ, WeaponState};
use crate::assets::ag2::SymbolId;

#[derive(Clone, Copy)]
pub(super) enum CardinalDir {
	North,
	South,
	East,
	West,
}

fn normalize_angle_180(mut deg: f32) -> f32 {
	deg = libm::fmodf(deg + 180.0, 360.0);
	if deg < 0.0 {
		deg += 360.0;
	}
	deg - 180.0
}

pub(super) fn hit_direction(
	victim_origin: [f32; 3],
	victim_yaw: f32,
	attacker_origin: Option<[f32; 3]>,
) -> CardinalDir {
	let Some(att) = attacker_origin else {
		return CardinalDir::North;
	};
	let dx = att[0] - victim_origin[0];
	let dy = att[1] - victim_origin[1];
	if dx * dx + dy * dy <= 1e-4 {
		return CardinalDir::North;
	}
	let world_deg = libm::atan2f(dy, dx) * (180.0 / core::f32::consts::PI);
	match normalize_angle_180(world_deg - victim_yaw) {
		-45.0..=45.0 => CardinalDir::North,
		-135.0..-45.0 => CardinalDir::East,
		45.0..=135.0 => CardinalDir::West,
		_ => CardinalDir::South,
	}
}

fn compass_4_dir(fwd: f32, left: f32, syms: &Ag2Symbols) -> SymbolId {
	match libm::atan2f(left, fwd) * (180.0 / core::f32::consts::PI) {
		-45.0..45.0 => syms.dir_n,
		45.0..135.0 => syms.dir_w,
		-135.0..-45.0 => syms.dir_e,
		_ => syms.dir_s,
	}
}

fn compass_8_dir(fwd: f32, left: f32, syms: &Ag2Symbols) -> SymbolId {
	match libm::atan2f(-left, fwd) * (180.0 / core::f32::consts::PI) {
		-22.5..22.5 => syms.dir_n,
		22.5..67.5 => syms.dir_ne,
		67.5..112.5 => syms.dir_e,
		112.5..157.5 => syms.dir_se,
		-157.5..-112.5 => syms.dir_sw,
		-112.5..-67.5 => syms.dir_w,
		-67.5..-22.5 => syms.dir_nw,
		_ => syms.dir_s,
	}
}

const TEAM_CT: u8 = 3;
const DROP_SMOOTH_SECS: f32 = 0.08;
const DROP_NEUTRAL: f32 = 128.0;
const DROP_CROUCH_SLOPE: f32 = -79.0;

fn lerp(a: f32, b: f32, t: f32) -> f32 {
	a + (b - a) * t
}

fn weapon_max_speed(item: u32) -> f32 {
	match item {
		1 | 19 | 24 | 30 | 40 => 230.0,
		7 | 11 | 13 | 25 | 38 => 215.0,
		8 | 10 | 31 | 33 | 35 | 64 => 220.0,
		9 => 200.0,
		14 => 195.0,
		16 | 27 | 60 => 225.0,
		23 => 235.0,
		28 => 150.0,
		29 | 39 => 210.0,
		43..=48 => 245.0,
		49 | 57 => 250.0,
		_ => 240.0,
	}
}

// Critically damped spring (Game Programming Gems 4); seeds at `target` on first tick.
fn smooth_damp(state: &mut Option<(f32, f32)>, target: f32, smooth_time: f32, dt: f32) -> f32 {
	let (value, vel) = state.unwrap_or((target, 0.0));
	let omega = 2.0 / smooth_time;
	let x = omega * dt;
	let decay = 1.0 / (1.0 + x + 0.48 * x * x + 0.235 * x * x * x);
	let delta = value - target;
	let temp = (vel + omega * delta) * dt;
	let next_vel = (vel - omega * temp) * decay;
	let next_val = target + (delta + temp) * decay;
	*state = Some((next_val, next_vel));
	next_val
}

// Steady-state AimCS weapon_drop bytes measured from native 1.41.5.5 demos (128 = level):
// CT rests at 128 (+76 at full speed); T rests at 128 (+31) except AK-47/Galil/SG 553 at 210 (+32);
// crouched weapons rest at 128 and rise while moving (-79); knives stay at 128.
fn step_weapon_drop(pawn: &mut PawnState, weapon: Option<&WeaponState>, syms: &Ag2Symbols, speed: f32, dt: f32) -> f32 {
	let byte = match weapon {
		None => {
			pawn.drop_state = None;
			DROP_NEUTRAL
		}
		Some(w) => {
			let item = w.item_def.unwrap_or(0);
			let speed_ratio = smooth_damp(
				&mut pawn.drop_state,
				speed / weapon_max_speed(item),
				DROP_SMOOTH_SECS,
				dt,
			);
			if w.weapon_cat_sym == syms.weapon_category_knife {
				DROP_NEUTRAL
			} else {
				let (stand_rest, stand_slope) = match (pawn.team, item) {
					(TEAM_CT, _) => (DROP_NEUTRAL, 76.0),
					(_, 7 | 13 | 39) => (210.0, 32.0), // AK-47, Galil AR, SG 553
					_ => (DROP_NEUTRAL, 31.0),
				};
				let stand_drop = stand_rest + stand_slope * speed_ratio;
				let crouch_drop = DROP_NEUTRAL + DROP_CROUCH_SLOPE * speed_ratio;
				lerp(stand_drop, crouch_drop, pawn.duck_amount.clamp(0.0, 1.0))
			}
		}
	};
	// Map 0..=255 AimCS byte into the [-1, 1] `weapon_drop_amount` control parameter range.
	(byte.clamp(0.0, 255.0) / 255.0) * 2.0 - 1.0
}

pub(super) fn build_ag2_inputs(
	pawn: &mut PawnState,
	weapon: Option<&WeaponState>,
	syms: &Ag2Symbols,
	dt: f32,
) -> (Ag2Inputs, SymbolId, bool, SymbolId, SymbolId, bool) {
	let mut inputs = Ag2Inputs::new(syms);
	let c = &syms.ctrl;

	let speed_horiz = libm::hypotf(pawn.vel[0], pawn.vel[1]);
	let body_yaw = if pawn.rotation_init {
		pawn.rotation_yaw
	} else {
		pawn.eye_yaw
	};
	let yaw_rate = if pawn.loco_ticks > 0 && pawn.rotation_init && dt > 1e-6 {
		normalize_angle_180(body_yaw - pawn.prev_rotation_yaw) / dt
	} else {
		0.0
	};
	pawn.prev_rotation_yaw = body_yaw;

	let aim_yaw = normalize_angle_180(pawn.eye_yaw - body_yaw).clamp(-90.0, 90.0);
	let aim_pitch = normalize_angle_180(pawn.eye_pitch).clamp(-89.0, 89.0);
	inputs.set_float(c.aim_angle_yaw, aim_yaw);
	inputs.set_float(c.aim_angle_pitch, aim_pitch);

	let rad = body_yaw * (core::f32::consts::PI / 180.0);
	let cos_y = libm::cosf(rad);
	let sin_y = libm::sinf(rad);
	let move_x = pawn.vel[0] * cos_y + pawn.vel[1] * sin_y;
	let move_y = -pawn.vel[0] * sin_y + pawn.vel[1] * cos_y;

	// Locomotion thresholds empirically fitted to native 14155 demo transitions:
	// - Plant-and-turn triggers when decelerating from >100 u/s (6-tick peak) to <35 u/s and holds for 10 ticks.
	// - Standing (<15 u/s) enters turn-on-spot at >=1 deg/s and looping turn at >=60 deg/s.
	const PLANT_SPEED: f32 = 35.0;
	const STOP_FROM: f32 = 100.0;
	const PLANT_HOLD_TICKS: u64 = 10;
	const IDLE_SPEED: f32 = 15.0;
	const TURN_RATE: f32 = 1.0;
	const LOOP_RATE: f32 = 60.0;

	let on_ground = (pawn.flags & FL_ONGROUND) != 0;
	let on_ladder = pawn.move_type == MOVETYPE_LADDER;

	let mut peak_speed = speed_horiz;
	let mut peak_xy = [move_x, move_y];
	let mut standing_all = true;
	let hist_count = pawn.loco_hist_len.min(6);
	for back in 0..hist_count {
		let idx = (pawn.loco_hist_pos + 8 - 1 - back) % 8;
		let (hxy, hspd) = pawn.loco_history[idx];
		if hspd > peak_speed {
			peak_speed = hspd;
			peak_xy = hxy;
		}
		if hspd >= IDLE_SPEED {
			standing_all = false;
		}
	}
	if pawn.loco_hist_len < 6 {
		standing_all = false;
	}
	pawn.loco_history[pawn.loco_hist_pos] = ([move_x, move_y], speed_horiz);
	pawn.loco_hist_pos = (pawn.loco_hist_pos + 1) % 8;
	pawn.loco_hist_len = (pawn.loco_hist_len + 1).min(8);

	if speed_horiz > STOP_FROM {
		pawn.loco_armed = true;
	}
	let standing = speed_horiz < IDLE_SPEED;
	let held = pawn.loco_action == syms.ground_action_plant_and_turn
		&& pawn.loco_ticks.saturating_sub(pawn.loco_since) < PLANT_HOLD_TICKS;

	let ground_action = if !on_ground || on_ladder {
		syms.ground_action_idle
	} else if held {
		syms.ground_action_plant_and_turn
	} else if pawn.loco_armed && speed_horiz < PLANT_SPEED && peak_speed > STOP_FROM && !standing_all {
		pawn.loco_armed = false;
		pawn.plant_dir = compass_4_dir(-peak_xy[0], -peak_xy[1], syms);
		pawn.plant_from = peak_speed;
		syms.ground_action_plant_and_turn
	} else if standing {
		if libm::fabsf(yaw_rate) >= LOOP_RATE {
			syms.ground_action_turn_on_spot_loop
		} else if libm::fabsf(yaw_rate) >= TURN_RATE {
			syms.ground_action_turn_on_spot
		} else {
			syms.ground_action_idle
		}
	} else {
		if pawn.loco_action == syms.empty || pawn.loco_action == syms.ground_action_idle {
			pawn.plant_dir = compass_4_dir(move_x, move_y, syms);
			pawn.plant_from = speed_horiz;
		}
		syms.ground_action_move
	};
	if ground_action != pawn.loco_action {
		pawn.loco_action = ground_action;
		pawn.loco_since = pawn.loco_ticks;
	}
	pawn.loco_ticks += 1;

	inputs.set_float(c.move_speed_horizontal, speed_horiz);
	inputs.set_float(c.move_speed_horizontal_previous, pawn.plant_from);
	inputs.set_float(c.move_speed_x, move_x);
	inputs.set_float(c.move_speed_y, move_y);

	let dir_sym = if speed_horiz > 1.0 {
		let d = compass_8_dir(move_x, move_y, syms);
		pawn.prev_move_dir = d;
		d
	} else {
		pawn.prev_move_dir
	};
	inputs.set_id(c.move_direction_id, dir_sym);
	inputs.set_id(c.ground_action_direction_id, pawn.plant_dir);
	inputs.set_id(c.ground_action, ground_action);

	let turn_value = if ground_action == syms.ground_action_turn_on_spot_loop {
		yaw_rate
	} else {
		(yaw_rate * 1.3).clamp(-45.0, 45.0)
	};
	inputs.set_float(c.ground_turn_angle_or_velocity, turn_value);

	let origin_z = pawn.world_origin()[2];
	if !pawn.ground_z_init {
		pawn.last_ground_z = origin_z;
		pawn.ground_z_init = true;
	}

	let (move_type_sym, air_action_sym, air_height) = if on_ladder {
		pawn.ladder_cycle = libm::fmodf(pawn.ladder_cycle + (pawn.vel[2] / 200.0) * dt, 1.0);
		if pawn.ladder_cycle < 0.0 {
			pawn.ladder_cycle += 1.0;
		}
		(syms.move_type_ladder, syms.empty, 0.0)
	} else if on_ground {
		pawn.last_ground_z = origin_z;
		let was_air =
			pawn.prev_move_type_id == Some(syms.move_type_air) || pawn.prev_move_type_id == Some(syms.move_type_jump);
		if was_air {
			pawn.land_timer = 12.0 / TICK_RATE_HZ;
		}
		let air_act = if pawn.land_timer > 0.0 {
			syms.air_action_land
		} else {
			syms.empty
		};
		(syms.move_type_ground, air_act, 0.0)
	} else {
		let h = (origin_z - pawn.last_ground_z).max(40.0);
		if pawn.vel[2] > 0.0 {
			(syms.move_type_air, syms.air_action_jump, h)
		} else {
			(syms.move_type_air, syms.air_action_start_fall, h)
		}
	};
	pawn.prev_move_type_id = Some(move_type_sym);

	inputs.set_id(c.move_type, move_type_sym);
	inputs.set_id(c.air_action, air_action_sym);
	inputs.set_float(c.air_height_above_ground, air_height);
	inputs.set_float(c.ladder_cycle, pawn.ladder_cycle);
	inputs.set_float(c.ladder_angle_yaw, 0.0);
	inputs.set_float(c.ladder_angle_yaw_backwards, 0.0);

	inputs.set_float(c.move_crouch_amount, pawn.duck_amount.clamp(0.0, 1.0));
	inputs.set_bool(c.move_is_walking, pawn.is_walking);
	inputs.set_bool(c.move_is_stutter_step, false);
	inputs.set_bool(c.is_defusing, pawn.is_defusing);

	let flashed_amount = if pawn.flash_remaining > 0.0 {
		let left = (pawn.flash_remaining / 3.0).clamp(0.0, 1.0);
		(pawn.flash_max_alpha / 255.0).clamp(0.0, 1.0) * left * left
	} else {
		0.0
	};
	inputs.set_float(c.flashed_amount, flashed_amount);

	inputs.set_id(c.flinch_head_type, pawn.flinch_head_type);
	inputs.set_bool(c.flinch_head_restart, pawn.flinch_head_restart);
	inputs.set_id(c.flinch_body_type, pawn.flinch_body_type);
	inputs.set_bool(c.flinch_body_restart, pawn.flinch_body_restart);
	inputs.set_bool(c.flinch_is_on_fire, pawn.flinch_fire_timer > 0.0);

	inputs.set_float(
		c.weapon_drop_amount,
		step_weapon_drop(pawn, weapon, syms, speed_horiz, dt),
	);

	let (action_sym, action_started, weapon_type_sym, weapon_cat_sym, in_place_fire) = if let Some(w) = weapon {
		inputs.set_id(c.weapon_type, w.weapon_type_sym);
		inputs.set_id(c.weapon_category, w.weapon_cat_sym);
		inputs.set_float(
			c.weapon_ammo,
			if w.meta.ammo_max > 0 {
				w.clip1.max(0) as f32
			} else {
				0.0
			},
		);
		inputs.set_float(c.weapon_ammo_max, f32::from(w.meta.ammo_max));
		inputs.set_float(c.weapon_ammo_reserve, w.reserve_ammo.max(0) as f32);
		inputs.set_bool(c.weapon_is_silenced, w.silencer_on.unwrap_or(w.meta.default_silenced));
		inputs.set_float(c.weapon_ironsight_amount, if pawn.is_scoped { 1.0 } else { 0.0 });
		let extra_info = if w.cz75_front_mag_removed() {
			syms.weapon_cz75_front_mag_removed
		} else {
			syms.empty
		};
		inputs.set_id(c.weapon_extra_info, extra_info);
		inputs.set_bool(c.weapon_is_legacy_model, false);
		inputs.set_bool(c.attack_is_final_bullets, w.meta.ammo_max > 0 && w.clip1 <= 2);

		let wpn_has_other_action =
			w.action.action != syms.action_idle && !(pawn.deploying && w.action.action == syms.action_inspect);
		if wpn_has_other_action {
			pawn.deploying = false;
			pawn.deploy_just_started = false;
		}

		let (act, atk, rstage, started) = if wpn_has_other_action {
			(
				w.action.action,
				w.action.attack_type,
				w.action.reload_stage,
				w.action.reset_this_tick,
			)
		} else if pawn.deploying {
			(syms.action_deploy, syms.empty, syms.empty, pawn.deploy_just_started)
		} else {
			(syms.action_idle, syms.empty, syms.empty, false)
		};

		inputs.set_id(c.action, act);
		inputs.set_bool(c.action_reset, started);
		inputs.set_id(c.attack_type, atk);
		inputs.set_id(c.reload_stage, rstage);
		inputs.set_float(c.attack_throw_strength, 1.0);
		inputs.set_float(c.attack_variation, 0.5);
		inputs.set_float(c.deploy_variation, 0.5);
		inputs.set_float(c.idle_variation, 0.5);

		let in_place = act == syms.action_attack
			&& (w.meta.weapon_type == "weapon_elite"
				|| (w.meta.weapon_type == "weapon_revolver"
					&& (atk == syms.attack_gun_primaryfire || atk == syms.attack_gun_secondaryfire)));
		(act, started, w.weapon_type_sym, w.weapon_cat_sym, in_place)
	} else {
		inputs.set_id(c.weapon_type, syms.weapon_knife);
		inputs.set_id(c.weapon_category, syms.weapon_category_knife);
		(
			syms.action_idle,
			false,
			syms.weapon_knife,
			syms.weapon_category_knife,
			false,
		)
	};

	(
		inputs,
		action_sym,
		action_started,
		weapon_type_sym,
		weapon_cat_sym,
		in_place_fire,
	)
}
