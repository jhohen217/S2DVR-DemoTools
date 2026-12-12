use super::recipe::PoseRecipe;
use crate::assets::ag2::{Ag2Bundle, ParticleEventType, SymbolId};
use crate::convert::schema_map::FastMap;
use anyhow::{Context, Result, ensure};

pub(super) const ROOT_CONTROL_PARAM_COUNT: usize = 47;

#[derive(Clone, Debug)]
pub(super) struct ControlParamIndices {
	pub(super) action: u8,
	pub(super) action_reset: u8,
	pub(super) attack_type: u8,
	pub(super) attack_variation: u8,
	pub(super) deploy_variation: u8,
	pub(super) idle_variation: u8,
	pub(super) attack_throw_strength: u8,
	pub(super) weapon_ammo: u8,
	pub(super) weapon_ammo_max: u8,
	pub(super) weapon_ammo_reserve: u8,
	pub(super) weapon_category: u8,
	pub(super) weapon_extra_info: u8,
	pub(super) weapon_ironsight_amount: u8,
	pub(super) weapon_is_silenced: u8,
	pub(super) weapon_type: u8,
	pub(super) reload_stage: u8,
	pub(super) move_speed_horizontal: u8,
	pub(super) move_crouch_amount: u8,
	pub(super) move_type: u8,
	pub(super) air_height_above_ground: u8,
	pub(super) flashed_amount: u8,
	pub(super) flinch_head_type: u8,
	pub(super) flinch_body_type: u8,
	pub(super) flinch_body_restart: u8,
	pub(super) flinch_head_restart: u8,
	pub(super) flinch_is_on_fire: u8,
	pub(super) aim_angle_pitch: u8,
	pub(super) aim_angle_yaw: u8,
	pub(super) ladder_angle_yaw: u8,
	pub(super) ladder_angle_yaw_backwards: u8,
	pub(super) ground_action_direction_id: u8,
	pub(super) move_direction_id: u8,
	pub(super) ground_action: u8,
	pub(super) weapon_is_legacy_model: u8,
	pub(super) move_speed_x: u8,
	pub(super) move_speed_y: u8,
	pub(super) ground_turn_angle_or_velocity: u8,
	pub(super) air_action: u8,
	pub(super) weapon_drop_amount: u8,
	pub(super) attack_is_final_bullets: u8,
	pub(super) is_defusing: u8,
	pub(super) ladder_cycle: u8,
	pub(super) move_is_walking: u8,
	pub(super) move_speed_horizontal_previous: u8,
	pub(super) move_is_stutter_step: u8,
	pub(super) ik_left_foot: u8,
	pub(super) ik_right_foot: u8,
}

#[derive(Clone, Debug)]
pub(super) struct Ag2Symbols {
	by_name: FastMap<String, SymbolId>,
	pub(super) ctrl: ControlParamIndices,
	pub(super) empty: SymbolId,
	pub(super) wpn_disable_hand_ik: SymbolId,
	pub(super) wpn_ik_action_ending: SymbolId,
	pub(super) muzzleflash_silenced: SymbolId,
	pub(super) muzzleflash_unsilenced: SymbolId,
	pub(super) weapon_category_knife: SymbolId,
	pub(super) weapon_category_pistol: SymbolId,
	pub(super) weapon_category_rifle: SymbolId,
	pub(super) weapon_category_smg: SymbolId,
	pub(super) weapon_category_shotgun: SymbolId,
	pub(super) weapon_category_sniper: SymbolId,
	pub(super) weapon_category_machinegun: SymbolId,
	pub(super) weapon_category_grenade: SymbolId,
	pub(super) weapon_category_equipment: SymbolId,
	pub(super) weapon_cz75_front_mag_removed: SymbolId,
	pub(super) weapon_knife: SymbolId,
	pub(super) weapon_mac10: SymbolId,
	pub(super) weapon_mp5sd: SymbolId,
	pub(super) weapon_mp7: SymbolId,
	pub(super) weapon_mp9: SymbolId,
	pub(super) weapon_ump45: SymbolId,
	pub(super) weapon_bizon: SymbolId,
	pub(super) weapon_p90: SymbolId,
	pub(super) weapon_mag7: SymbolId,
	pub(super) weapon_famas: SymbolId,
	pub(super) weapon_molotov: SymbolId,
	pub(super) weapon_c4: SymbolId,
	knife_types: Vec<u16>,
	pub(super) move_type_ground: SymbolId,
	pub(super) move_type_air: SymbolId,
	pub(super) move_type_jump: SymbolId,
	pub(super) move_type_ladder: SymbolId,
	pub(super) dir_n: SymbolId,
	pub(super) dir_ne: SymbolId,
	pub(super) dir_e: SymbolId,
	pub(super) dir_se: SymbolId,
	pub(super) dir_s: SymbolId,
	pub(super) dir_sw: SymbolId,
	pub(super) dir_w: SymbolId,
	pub(super) dir_nw: SymbolId,
	pub(super) reload_stage_outro: SymbolId,
	pub(super) action_idle: SymbolId,
	pub(super) action_attack: SymbolId,
	pub(super) action_c4_plant: SymbolId,
	pub(super) action_deploy: SymbolId,
	pub(super) action_healthshot_inject: SymbolId,
	pub(super) action_inspect: SymbolId,
	pub(super) action_reload: SymbolId,
	pub(super) action_silencer_attach: SymbolId,
	pub(super) action_silencer_detach: SymbolId,
	pub(super) attack_gun_primaryfire: SymbolId,
	pub(super) attack_gun_secondaryfire: SymbolId,
	pub(super) attack_gun_charge: SymbolId,
	pub(super) attack_grenade_charge: SymbolId,
	pub(super) attack_grenade_ready: SymbolId,
	pub(super) attack_grenade_throw: SymbolId,
	pub(super) attack_knife_lighthit: SymbolId,
	pub(super) attack_knife_lightmiss: SymbolId,
	pub(super) attack_knife_heavyhit: SymbolId,
	pub(super) attack_knife_heavymiss: SymbolId,
	pub(super) attack_knife_heavybackstab: SymbolId,
	pub(super) flinch_head_north: SymbolId,
	pub(super) flinch_head_south: SymbolId,
	pub(super) flinch_head_east: SymbolId,
	pub(super) flinch_head_west: SymbolId,
	pub(super) flinch_body_chest_north: SymbolId,
	pub(super) flinch_body_chest_south: SymbolId,
	pub(super) flinch_body_chest_east: SymbolId,
	pub(super) flinch_body_chest_west: SymbolId,
	pub(super) flinch_body_stomach_north: SymbolId,
	pub(super) flinch_body_stomach_south: SymbolId,
	pub(super) flinch_body_arm_left: SymbolId,
	pub(super) flinch_body_arm_right: SymbolId,
	pub(super) flinch_body_leg_left: SymbolId,
	pub(super) flinch_body_leg_right: SymbolId,
	pub(super) ground_action_idle: SymbolId,
	pub(super) ground_action_move: SymbolId,
	pub(super) ground_action_plant_and_turn: SymbolId,
	pub(super) ground_action_turn_on_spot: SymbolId,
	pub(super) ground_action_turn_on_spot_loop: SymbolId,
	pub(super) air_action_jump: SymbolId,
	pub(super) air_action_land: SymbolId,
	pub(super) air_action_start_fall: SymbolId,
	clip_kinds: Vec<ClipKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClipKind {
	Other,
	Draw,
	Reload,
	Shoot,
}

fn classify_clip_kind(path: &str) -> ClipKind {
	let base = path.rsplit('/').next().unwrap_or(path);
	if base.starts_with("draw") {
		ClipKind::Draw
	} else if base.starts_with("reload") {
		ClipKind::Reload
	} else if base.starts_with("shoot") {
		ClipKind::Shoot
	} else {
		ClipKind::Other
	}
}

impl Ag2Symbols {
	pub(super) fn from_bundle(bundle: &Ag2Bundle, resources: &[String]) -> Result<Self> {
		let clip_kinds = resources.iter().map(|r| classify_clip_kind(r)).collect();
		let mut by_name = FastMap::default();
		by_name.reserve(bundle.symbols.len());
		let mut knife_types = Vec::new();
		for (idx, sym) in bundle.symbols.iter().enumerate() {
			let raw_id = u16::try_from(idx).context("AG2 symbol table exceeds u16")?;
			by_name.insert(sym.clone(), SymbolId(raw_id));
			if sym.starts_with("weapon_knife") || sym == "weapon_bayonet" {
				knife_types.push(raw_id);
			}
		}
		knife_types.sort_unstable();

		ensure!(
			bundle.root_control_param_names.len() == ROOT_CONTROL_PARAM_COUNT,
			"expected {ROOT_CONTROL_PARAM_COUNT} AG2 root control params, found {}",
			bundle.root_control_param_names.len()
		);
		let mut param_map = FastMap::default();
		param_map.reserve(ROOT_CONTROL_PARAM_COUNT);
		for (idx, &sym_id) in bundle.root_control_param_names.iter().enumerate() {
			let name = bundle.symbol(sym_id)?;
			let prev = param_map.insert(name, idx as u8);
			ensure!(prev.is_none(), "duplicate AG2 root control param {name:?}");
		}

		let req_param = |name: &str| -> Result<u8> {
			param_map
				.get(name)
				.copied()
				.with_context(|| format!("missing AG2 root control param {name:?}"))
		};
		let req_sym = |name: &str| -> Result<SymbolId> {
			by_name
				.get(name)
				.copied()
				.with_context(|| format!("missing AG2 symbol {name:?}"))
		};

		let ctrl = ControlParamIndices {
			action: req_param("action")?,
			action_reset: req_param("action_reset")?,
			attack_type: req_param("attack_type")?,
			attack_variation: req_param("attack_variation")?,
			deploy_variation: req_param("deploy_variation")?,
			idle_variation: req_param("idle_variation")?,
			attack_throw_strength: req_param("attack_throw_strength")?,
			weapon_ammo: req_param("weapon_ammo")?,
			weapon_ammo_max: req_param("weapon_ammo_max")?,
			weapon_ammo_reserve: req_param("weapon_ammo_reserve")?,
			weapon_category: req_param("weapon_category")?,
			weapon_extra_info: req_param("weapon_extra_info")?,
			weapon_ironsight_amount: req_param("weapon_ironsight_amount")?,
			weapon_is_silenced: req_param("weapon_is_silenced")?,
			weapon_type: req_param("weapon_type")?,
			reload_stage: req_param("reload_stage")?,
			move_speed_horizontal: req_param("move_speed_horizontal")?,
			move_crouch_amount: req_param("move_crouch_amount")?,
			move_type: req_param("move_type")?,
			air_height_above_ground: req_param("air_height_above_ground")?,
			flashed_amount: req_param("flashed_amount")?,
			flinch_head_type: req_param("flinch_head_type")?,
			flinch_body_type: req_param("flinch_body_type")?,
			flinch_body_restart: req_param("flinch_body_restart")?,
			flinch_head_restart: req_param("flinch_head_restart")?,
			flinch_is_on_fire: req_param("flinch_is_on_fire")?,
			aim_angle_pitch: req_param("aim_angle_pitch")?,
			aim_angle_yaw: req_param("aim_angle_yaw")?,
			ladder_angle_yaw: req_param("ladder_angle_yaw")?,
			ladder_angle_yaw_backwards: req_param("ladder_angle_yaw_backwards")?,
			ground_action_direction_id: req_param("ground_action_direction_id")?,
			move_direction_id: req_param("move_direction_id")?,
			ground_action: req_param("ground_action")?,
			weapon_is_legacy_model: req_param("weapon_is_legacy_model")?,
			move_speed_x: req_param("move_speed_x")?,
			move_speed_y: req_param("move_speed_y")?,
			ground_turn_angle_or_velocity: req_param("ground_turn_angle_or_velocity")?,
			air_action: req_param("air_action")?,
			weapon_drop_amount: req_param("weapon_drop_amount")?,
			attack_is_final_bullets: req_param("attack_is_final_bullets")?,
			is_defusing: req_param("is_defusing")?,
			ladder_cycle: req_param("ladder_cycle")?,
			move_is_walking: req_param("move_is_walking")?,
			move_speed_horizontal_previous: req_param("move_speed_horizontal_previous")?,
			move_is_stutter_step: req_param("move_is_stutter_step")?,
			ik_left_foot: req_param("ik_left_foot")?,
			ik_right_foot: req_param("ik_right_foot")?,
		};

		for name in ["weapon_knife_t", "weapon_bayonet"] {
			req_sym(name)?;
		}

		Ok(Self {
			empty: req_sym("")?,
			wpn_disable_hand_ik: req_sym("WPN_DISABLE_HAND_IK")?,
			wpn_ik_action_ending: req_sym("WPN_IK_ACTION_ENDING")?,
			muzzleflash_silenced: req_sym("muzzleflash silenced")?,
			muzzleflash_unsilenced: req_sym("muzzleflash unsilenced")?,
			weapon_category_knife: req_sym("weapon_category_knife")?,
			weapon_category_pistol: req_sym("weapon_category_pistol")?,
			weapon_category_rifle: req_sym("weapon_category_rifle")?,
			weapon_category_smg: req_sym("weapon_category_smg")?,
			weapon_category_shotgun: req_sym("weapon_category_shotgun")?,
			weapon_category_sniper: req_sym("weapon_category_sniper")?,
			weapon_category_machinegun: req_sym("weapon_category_machinegun")?,
			weapon_category_grenade: req_sym("weapon_category_grenade")?,
			weapon_category_equipment: req_sym("weapon_category_equipment")?,
			weapon_cz75_front_mag_removed: req_sym("weapon_cz75_front_mag_removed")?,
			weapon_knife: req_sym("weapon_knife")?,
			weapon_mac10: req_sym("weapon_mac10")?,
			weapon_mp5sd: req_sym("weapon_mp5sd")?,
			weapon_mp7: req_sym("weapon_mp7")?,
			weapon_mp9: req_sym("weapon_mp9")?,
			weapon_ump45: req_sym("weapon_ump45")?,
			weapon_bizon: req_sym("weapon_bizon")?,
			weapon_p90: req_sym("weapon_p90")?,
			weapon_mag7: req_sym("weapon_mag7")?,
			weapon_famas: req_sym("weapon_famas")?,
			weapon_molotov: req_sym("weapon_molotov")?,
			weapon_c4: req_sym("weapon_c4")?,
			knife_types,
			move_type_ground: req_sym("move_type_ground")?,
			move_type_air: req_sym("move_type_air")?,
			move_type_jump: req_sym("move_type_jump")?,
			move_type_ladder: req_sym("move_type_ladder")?,
			dir_n: req_sym("N")?,
			dir_ne: req_sym("NE")?,
			dir_e: req_sym("E")?,
			dir_se: req_sym("SE")?,
			dir_s: req_sym("S")?,
			dir_sw: req_sym("SW")?,
			dir_w: req_sym("W")?,
			dir_nw: req_sym("NW")?,
			reload_stage_outro: req_sym("stage_outro")?,
			action_idle: req_sym("action_idle")?,
			action_attack: req_sym("action_attack")?,
			action_c4_plant: req_sym("action_c4_plant")?,
			action_deploy: req_sym("action_deploy")?,
			action_healthshot_inject: req_sym("action_healthshot_inject")?,
			action_inspect: req_sym("action_inspect")?,
			action_reload: req_sym("action_reload")?,
			action_silencer_attach: req_sym("action_silencer_attach")?,
			action_silencer_detach: req_sym("action_silencer_detach")?,
			attack_gun_primaryfire: req_sym("attack_gun_primaryfire")?,
			attack_gun_secondaryfire: req_sym("attack_gun_secondaryfire")?,
			attack_gun_charge: req_sym("attack_gun_charge")?,
			attack_grenade_charge: req_sym("attack_grenade_charge")?,
			attack_grenade_ready: req_sym("attack_grenade_ready")?,
			attack_grenade_throw: req_sym("attack_grenade_throw")?,
			attack_knife_lighthit: req_sym("attack_knife_lighthit")?,
			attack_knife_lightmiss: req_sym("attack_knife_lightmiss")?,
			attack_knife_heavyhit: req_sym("attack_knife_heavyhit")?,
			attack_knife_heavymiss: req_sym("attack_knife_heavymiss")?,
			attack_knife_heavybackstab: req_sym("attack_knife_heavybackstab")?,
			flinch_head_north: req_sym("flinch_head_north")?,
			flinch_head_south: req_sym("flinch_head_south")?,
			flinch_head_east: req_sym("flinch_head_east")?,
			flinch_head_west: req_sym("flinch_head_west")?,
			flinch_body_chest_north: req_sym("flinch_body_chest_north")?,
			flinch_body_chest_south: req_sym("flinch_body_chest_south")?,
			flinch_body_chest_east: req_sym("flinch_body_chest_east")?,
			flinch_body_chest_west: req_sym("flinch_body_chest_west")?,
			flinch_body_stomach_north: req_sym("flinch_body_stomach_north")?,
			flinch_body_stomach_south: req_sym("flinch_body_stomach_south")?,
			flinch_body_arm_left: req_sym("flinch_body_arm_left")?,
			flinch_body_arm_right: req_sym("flinch_body_arm_right")?,
			flinch_body_leg_left: req_sym("flinch_body_leg_left")?,
			flinch_body_leg_right: req_sym("flinch_body_leg_right")?,
			ground_action_idle: req_sym("ground_action_idle")?,
			ground_action_move: req_sym("ground_action_move")?,
			ground_action_plant_and_turn: req_sym("ground_action_plant_and_turn")?,
			ground_action_turn_on_spot: req_sym("ground_action_turn_on_spot")?,
			ground_action_turn_on_spot_loop: req_sym("ground_action_turn_on_spot_loop")?,
			air_action_jump: req_sym("air_action_jump")?,
			air_action_land: req_sym("air_action_land")?,
			air_action_start_fall: req_sym("air_action_start_fall")?,
			clip_kinds,
			by_name,
			ctrl,
		})
	}

	pub(super) fn clip_kind(&self, resource_idx: u16) -> ClipKind {
		self.clip_kinds
			.get(usize::from(resource_idx))
			.copied()
			.unwrap_or(ClipKind::Other)
	}

	pub(super) fn get(&self, name: &str) -> Option<SymbolId> {
		self.by_name.get(name).copied()
	}

	pub(super) fn is_knife_type(&self, weapon_type: SymbolId) -> bool {
		self.knife_types.binary_search(&weapon_type.0).is_ok()
	}

	pub(super) fn aim_cs_weapon_codes(&self, category: SymbolId, weapon_type: SymbolId) -> (u8, u8) {
		match weapon_type {
			w if w == self.weapon_c4 => (5, 9),
			w if category == self.weapon_category_knife || self.is_knife_type(w) => (1, 0),
			w if w == self.weapon_mp5sd => (2, 1),
			w if w == self.weapon_mac10
				|| w == self.weapon_mp7
				|| w == self.weapon_ump45
				|| w == self.weapon_bizon
				|| category == self.weapon_category_pistol
				|| category == self.weapon_category_equipment =>
			{
				(2, 0)
			}
			w if w == self.weapon_mp9 => (3, 2),
			w if w == self.weapon_p90 => (3, 3),
			w if w == self.weapon_mag7 => (3, 6),
			w if w == self.weapon_famas => (3, 7),
			_ if category == self.weapon_category_grenade => (4, 0),
			_ => (3, 0),
		}
	}
}

#[derive(Clone, Copy, Debug)]
pub(super) enum ParamValue {
	Bool(bool),
	Float(f32),
	Id(SymbolId),
	Unset,
}

#[derive(Clone, Debug)]
pub(super) struct Ag2Inputs {
	params: [ParamValue; ROOT_CONTROL_PARAM_COUNT],
}

impl Ag2Inputs {
	pub(super) fn new(syms: &Ag2Symbols) -> Self {
		let mut params = [ParamValue::Float(0.0); ROOT_CONTROL_PARAM_COUNT];
		let c = &syms.ctrl;
		params[usize::from(c.action)] = ParamValue::Id(syms.action_idle);
		params[usize::from(c.action_reset)] = ParamValue::Bool(false);
		params[usize::from(c.attack_type)] = ParamValue::Id(syms.empty);
		params[usize::from(c.weapon_category)] = ParamValue::Id(syms.weapon_category_knife);
		params[usize::from(c.weapon_extra_info)] = ParamValue::Id(syms.empty);
		params[usize::from(c.weapon_is_silenced)] = ParamValue::Bool(false);
		params[usize::from(c.weapon_type)] = ParamValue::Id(syms.weapon_knife);
		params[usize::from(c.reload_stage)] = ParamValue::Id(syms.empty);
		params[usize::from(c.move_type)] = ParamValue::Id(syms.move_type_ground);
		params[usize::from(c.flinch_head_type)] = ParamValue::Id(syms.empty);
		params[usize::from(c.flinch_body_type)] = ParamValue::Id(syms.empty);
		params[usize::from(c.flinch_body_restart)] = ParamValue::Bool(false);
		params[usize::from(c.flinch_head_restart)] = ParamValue::Bool(false);
		params[usize::from(c.flinch_is_on_fire)] = ParamValue::Bool(false);
		params[usize::from(c.ground_action_direction_id)] = ParamValue::Id(syms.dir_n);
		params[usize::from(c.move_direction_id)] = ParamValue::Id(syms.dir_n);
		params[usize::from(c.ground_action)] = ParamValue::Id(syms.ground_action_idle);
		params[usize::from(c.weapon_is_legacy_model)] = ParamValue::Bool(false);
		params[usize::from(c.air_action)] = ParamValue::Id(syms.empty);
		params[usize::from(c.attack_is_final_bullets)] = ParamValue::Bool(false);
		params[usize::from(c.is_defusing)] = ParamValue::Bool(false);
		params[usize::from(c.move_is_walking)] = ParamValue::Bool(false);
		params[usize::from(c.move_is_stutter_step)] = ParamValue::Bool(false);
		// Leave foot IK targets unset so FootIK evaluates as a passthrough.
		params[usize::from(c.ik_left_foot)] = ParamValue::Unset;
		params[usize::from(c.ik_right_foot)] = ParamValue::Unset;
		Self { params }
	}

	pub(super) fn set_bool(&mut self, index: u8, value: bool) {
		if let Some(slot) = self.params.get_mut(usize::from(index)) {
			*slot = ParamValue::Bool(value);
		}
	}

	pub(super) fn set_float(&mut self, index: u8, value: f32) {
		if let Some(slot) = self.params.get_mut(usize::from(index)) {
			*slot = ParamValue::Float(if value.is_finite() { value } else { 0.0 });
		}
	}

	pub(super) fn set_id(&mut self, index: u8, value: SymbolId) {
		if let Some(slot) = self.params.get_mut(usize::from(index)) {
			*slot = ParamValue::Id(value);
		}
	}

	pub(super) fn get(&self, index: u8) -> ParamValue {
		self.params
			.get(usize::from(index))
			.copied()
			.unwrap_or(ParamValue::Unset)
	}

	pub(super) fn get_bool(&self, index: u8) -> bool {
		matches!(self.get(index), ParamValue::Bool(true))
	}

	pub(super) fn get_float(&self, index: u8) -> f32 {
		match self.get(index) {
			ParamValue::Float(v) => v,
			_ => 0.0,
		}
	}

	pub(super) fn get_id(&self, index: u8, default_id: SymbolId) -> SymbolId {
		match self.get(index) {
			ParamValue::Id(id) => id,
			_ => default_id,
		}
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FiredParticle {
	pub(super) particle_system_id: u64,
	pub(super) event_type: ParticleEventType,
	pub(super) config: SymbolId,
	pub(super) attachment_point_0: SymbolId,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Ag2Output {
	pub(super) recipe: Option<PoseRecipe>,
	pub(super) particles: Vec<FiredParticle>,
}
