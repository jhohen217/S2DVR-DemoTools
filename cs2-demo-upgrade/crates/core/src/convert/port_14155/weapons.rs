use super::ag2_symbols::Ag2Symbols;
use super::is_weapon_class;
use crate::assets::ag2::SymbolId;
use crate::codec::{Bits, FieldValue, Path, Schema, Value};
use crate::convert::field_ops;
use crate::convert::schema_map::NamedSchema;
use anyhow::{Context, Result};

pub(super) const TICK_RATE_HZ: f32 = 64.0;

// `CUtlStringToken` (MurmurHash2, seed 0x31415926, bitcast to i32) of weapon magazine bone names
// in each weapon's 14155 skeleton, as sent in native `CS_UM_WeaponMagDrop`: "clip", "magazine", "elite", "ammobox", "mag".
const TOKEN_CLIP: i32 = -736_081_269;
const TOKEN_MAGAZINE: i32 = 1_401_616_356;
const TOKEN_ELITE: i32 = 1_070_956_809;
const TOKEN_AMMOBOX: i32 = -1_124_847_039;
const TOKEN_MAG: i32 = -1_564_838_844;

// CZ75 `reload2` / `reload2_empty` drop ticks, played once the front magazine is gone.
const CZ75_RELOAD2_MAG_DROP: (u32, u32) = (32, 36);

pub(super) fn cz75_full_reserve(source_patch: i32) -> i32 {
	if source_patch >= 14141 { 2 } else { 12 }
}

const WPN_STATE_DROPPED: u32 = 1;
const WPN_STATE_HOLSTERED: u32 = 10;
const WPN_STATE_DEPLOY: u32 = 11;
const WPN_STATE_IDLE: u32 = 50;
const WPN_STATE_SHOOT: u32 = 100;
const WPN_STATE_SHOOT_SECONDARY: u32 = 101;
const WPN_STATE_SHOOT_CHARGE: u32 = 103;
const WPN_STATE_PULL_PIN: u32 = 200;
const WPN_STATE_GRENADE_READY: u32 = 201;
const WPN_STATE_THROW: u32 = 202;
const WPN_STATE_C4_PLANT: u32 = 300;
const WPN_STATE_KNIFE_PRIMARY_HIT: u32 = 500;
const WPN_STATE_KNIFE_PRIMARY_MISS: u32 = 501;
const WPN_STATE_KNIFE_SECONDARY_HIT: u32 = 502;
const WPN_STATE_KNIFE_SECONDARY_MISS: u32 = 503;
const WPN_STATE_KNIFE_BACKSTAB: u32 = 505;
const WPN_STATE_SILENCER_ATTACH: u32 = 600;
const WPN_STATE_SILENCER_DETACH: u32 = 601;
const WPN_STATE_RELOAD: u32 = 800;
const WPN_STATE_RELOAD_OUTRO: u32 = 801;
const WPN_STATE_INSPECT: u32 = 1000;
const WPN_STATE_INSPECT_END: u32 = 1001;

#[derive(Clone, Copy)]
pub(super) struct WeaponMeta {
	pub(super) weapon_type: &'static str,
	weapon_category: &'static str,
	pub(super) ammo_max: u16,
	mag_drop: Option<(i32, u32, u32)>,
	pub(super) default_silenced: bool,
}

const fn meta(
	weapon_type: &'static str,
	weapon_category: &'static str,
	ammo_max: u16,
	mag_drop: Option<(i32, u32, u32)>,
) -> WeaponMeta {
	WeaponMeta {
		weapon_type,
		weapon_category,
		ammo_max,
		mag_drop,
		default_silenced: false,
	}
}

const fn meta_silenced(
	weapon_type: &'static str,
	weapon_category: &'static str,
	ammo_max: u16,
	mag_drop: Option<(i32, u32, u32)>,
) -> WeaponMeta {
	WeaponMeta {
		weapon_type,
		weapon_category,
		ammo_max,
		mag_drop,
		default_silenced: true,
	}
}

fn meta_by_def(def: u32) -> Option<WeaponMeta> {
	Some(match def {
		1 => meta("weapon_deagle", "weapon_category_pistol", 7, Some((TOKEN_CLIP, 25, 32))),
		2 => meta(
			"weapon_elite",
			"weapon_category_pistol",
			30,
			Some((TOKEN_ELITE, 28, 28)),
		),
		3 => meta(
			"weapon_fiveseven",
			"weapon_category_pistol",
			20,
			Some((TOKEN_MAGAZINE, 39, 39)),
		),
		4 => meta(
			"weapon_glock",
			"weapon_category_pistol",
			20,
			Some((TOKEN_MAGAZINE, 35, 38)),
		),
		7 => meta("weapon_ak47", "weapon_category_rifle", 30, Some((TOKEN_CLIP, 38, 38))),
		8 => meta("weapon_aug", "weapon_category_rifle", 30, Some((TOKEN_CLIP, 43, 43))),
		9 => meta("weapon_awp", "weapon_category_sniper", 5, Some((TOKEN_CLIP, 43, 43))),
		10 => meta(
			"weapon_famas",
			"weapon_category_rifle",
			25,
			Some((TOKEN_MAGAZINE, 50, 50)),
		),
		11 => meta("weapon_g3sg1", "weapon_category_sniper", 20, Some((TOKEN_CLIP, 98, 98))),
		13 => meta(
			"weapon_galilar",
			"weapon_category_rifle",
			35,
			Some((TOKEN_MAGAZINE, 46, 46)),
		),
		14 => meta(
			"weapon_m249",
			"weapon_category_machinegun",
			100,
			Some((TOKEN_AMMOBOX, 116, 116)),
		),
		16 => meta("weapon_m4a1", "weapon_category_rifle", 30, Some((TOKEN_CLIP, 41, 41))),
		17 => meta("weapon_mac10", "weapon_category_smg", 30, Some((TOKEN_CLIP, 43, 43))),
		19 => meta("weapon_p90", "weapon_category_smg", 50, Some((TOKEN_CLIP, 49, 49))),
		23 => meta_silenced("weapon_mp5sd", "weapon_category_smg", 30, Some((TOKEN_MAG, 66, 66))),
		24 => meta("weapon_ump45", "weapon_category_smg", 25, Some((TOKEN_CLIP, 45, 45))),
		25 => meta("weapon_xm1014", "weapon_category_shotgun", 7, None),
		26 => meta("weapon_bizon", "weapon_category_smg", 64, Some((TOKEN_CLIP, 47, 47))),
		27 => meta(
			"weapon_mag7",
			"weapon_category_shotgun",
			5,
			Some((TOKEN_MAGAZINE, 41, 41)),
		),
		28 => meta(
			"weapon_negev",
			"weapon_category_machinegun",
			150,
			Some((TOKEN_AMMOBOX, 109, 109)),
		),
		29 => meta("weapon_sawedoff", "weapon_category_shotgun", 7, None),
		30 => meta("weapon_tec9", "weapon_category_pistol", 18, Some((TOKEN_CLIP, 41, 41))),
		31 => meta("weapon_taser", "weapon_category_pistol", 1, None),
		32 => meta(
			"weapon_hkp2000",
			"weapon_category_pistol",
			13,
			Some((TOKEN_CLIP, 36, 38)),
		),
		33 => meta("weapon_mp7", "weapon_category_smg", 30, Some((TOKEN_CLIP, 34, 34))),
		34 => meta("weapon_mp9", "weapon_category_smg", 30, Some((TOKEN_CLIP, 27, 27))),
		35 => meta("weapon_nova", "weapon_category_shotgun", 8, None),
		36 => meta(
			"weapon_p250",
			"weapon_category_pistol",
			13,
			Some((TOKEN_MAGAZINE, 37, 37)),
		),
		38 => meta(
			"weapon_scar20",
			"weapon_category_sniper",
			20,
			Some((TOKEN_CLIP, 36, 36)),
		),
		39 => meta("weapon_sg556", "weapon_category_rifle", 30, Some((TOKEN_CLIP, 39, 39))),
		40 => meta("weapon_ssg08", "weapon_category_sniper", 10, Some((TOKEN_CLIP, 39, 39))),
		42 => meta("weapon_knife", "weapon_category_knife", 0, None),
		43 => meta("weapon_flashbang", "weapon_category_grenade", 0, None),
		44 => meta("weapon_hegrenade", "weapon_category_grenade", 0, None),
		45 => meta("weapon_smokegrenade", "weapon_category_grenade", 0, None),
		46 => meta("weapon_molotov", "weapon_category_grenade", 0, None),
		47 => meta("weapon_decoy", "weapon_category_grenade", 0, None),
		48 => meta("weapon_incgrenade", "weapon_category_grenade", 0, None),
		49 => meta("weapon_c4", "weapon_category_equipment", 0, None),
		57 => meta("weapon_healthshot", "weapon_category_equipment", 0, None),
		59 => meta("weapon_knife_t", "weapon_category_knife", 0, None),
		60 => meta_silenced(
			"weapon_m4a1_silencer",
			"weapon_category_rifle",
			20,
			Some((TOKEN_CLIP, 41, 41)),
		),
		61 => meta_silenced(
			"weapon_usp_silencer",
			"weapon_category_pistol",
			12,
			Some((TOKEN_CLIP, 30, 30)),
		),
		63 => meta(
			"weapon_cz75a",
			"weapon_category_pistol",
			12,
			Some((TOKEN_MAGAZINE, 36, 43)),
		),
		64 => meta("weapon_revolver", "weapon_category_pistol", 8, None),
		500 => meta("weapon_bayonet", "weapon_category_knife", 0, None),
		503 => meta("weapon_knife_css", "weapon_category_knife", 0, None),
		505 => meta("weapon_knife_flip", "weapon_category_knife", 0, None),
		506 => meta("weapon_knife_gut", "weapon_category_knife", 0, None),
		507 => meta("weapon_knife_karambit", "weapon_category_knife", 0, None),
		508 => meta("weapon_knife_m9_bayonet", "weapon_category_knife", 0, None),
		509 => meta("weapon_knife_tactical", "weapon_category_knife", 0, None),
		512 => meta("weapon_knife_falchion", "weapon_category_knife", 0, None),
		514 => meta("weapon_knife_survival_bowie", "weapon_category_knife", 0, None),
		515 => meta("weapon_knife_butterfly", "weapon_category_knife", 0, None),
		516 => meta("weapon_knife_push", "weapon_category_knife", 0, None),
		517 => meta("weapon_knife_cord", "weapon_category_knife", 0, None),
		518 => meta("weapon_knife_canis", "weapon_category_knife", 0, None),
		519 => meta("weapon_knife_ursus", "weapon_category_knife", 0, None),
		520 => meta("weapon_knife_gypsy_jackknife", "weapon_category_knife", 0, None),
		521 => meta("weapon_knife_outdoor", "weapon_category_knife", 0, None),
		522 => meta("weapon_knife_stiletto", "weapon_category_knife", 0, None),
		523 => meta("weapon_knife_widowmaker", "weapon_category_knife", 0, None),
		525 => meta("weapon_knife_skeleton", "weapon_category_knife", 0, None),
		526 => meta("weapon_knife_kukri", "weapon_category_knife", 0, None),
		_ => return None,
	})
}

fn meta_by_class(class_name: &str, silencer_on: Option<bool>) -> Option<WeaponMeta> {
	let def = match class_name {
		"CAK47" => 7,
		"CC4" => 49,
		"CDEagle" => 1,
		"CDecoyGrenade" => 47,
		"CFlashbang" => 43,
		"CHEGrenade" => 44,
		"CIncendiaryGrenade" => 48,
		"CItem_Healthshot" => 57,
		"CKnife" => 42,
		"CKnifeGG" => 59,
		"CMolotovGrenade" => 46,
		"CSmokeGrenade" => 45,
		"CWeaponAug" => 8,
		"CWeaponAWP" => 9,
		"CWeaponBizon" => 26,
		"CWeaponCZ75a" => 63,
		"CWeaponElite" => 2,
		"CWeaponFamas" => 10,
		"CWeaponFiveSeven" => 3,
		"CWeaponG3SG1" => 11,
		"CWeaponGalilAR" => 13,
		"CWeaponGlock" => 4,
		"CWeaponHKP2000" => {
			if silencer_on == Some(true) {
				61
			} else {
				32
			}
		}
		"CWeaponM249" => 14,
		"CWeaponM4A1" => {
			if silencer_on == Some(true) {
				60
			} else {
				16
			}
		}
		"CWeaponM4A1Silencer" => 60,
		"CWeaponMAC10" => 17,
		"CWeaponMag7" => 27,
		"CWeaponMP5SD" => 23,
		"CWeaponMP7" => 33,
		"CWeaponMP9" => 34,
		"CWeaponNegev" => 28,
		"CWeaponNOVA" => 35,
		"CWeaponP250" => 36,
		"CWeaponP90" => 19,
		"CWeaponRevolver" => 64,
		"CWeaponSawedoff" => 29,
		"CWeaponSCAR20" => 38,
		"CWeaponSG556" => 39,
		"CWeaponSSG08" => 40,
		"CWeaponTaser" => 31,
		"CWeaponTec9" => 30,
		"CWeaponUMP45" => 24,
		"CWeaponUSPSilencer" => 61,
		"CWeaponXM1014" => 25,
		_ => return None,
	};
	meta_by_def(def)
}

fn resolve_weapon_meta(class_name: &str, item_def: Option<u32>, silencer_on: Option<bool>) -> WeaponMeta {
	if let Some(def) = item_def.filter(|&d| d != 0)
		&& let Some(m) = meta_by_def(def)
	{
		return m;
	}
	if let Some(m) = meta_by_class(class_name, silencer_on) {
		return m;
	}
	meta("weapon_knife", "weapon_category_knife", 0, None)
}

fn category_symbol(cat: &str, syms: &Ag2Symbols) -> SymbolId {
	match cat {
		"weapon_category_knife" => syms.weapon_category_knife,
		"weapon_category_pistol" => syms.weapon_category_pistol,
		"weapon_category_rifle" => syms.weapon_category_rifle,
		"weapon_category_smg" => syms.weapon_category_smg,
		"weapon_category_shotgun" => syms.weapon_category_shotgun,
		"weapon_category_sniper" => syms.weapon_category_sniper,
		"weapon_category_machinegun" => syms.weapon_category_machinegun,
		"weapon_category_grenade" => syms.weapon_category_grenade,
		"weapon_category_equipment" => syms.weapon_category_equipment,
		_ => syms.weapon_category_knife,
	}
}

#[derive(Clone)]
pub(super) struct WeaponPaths {
	pub(super) class_name: String,
	pub(super) sec_master_count: Path,
	pub(super) anim_alg: Path,
	pub(super) deploy_tick: Path,
	pub(super) h_sequence: Path,
	pub(super) seq_start_time: Path,
	pub(super) anim_time: Option<Path>,
	pub(super) clip1: Path,
	pub(super) reserve_ammo_0: Option<Path>,
	in_reload: Option<Path>,
	pub(super) silencer_on: Option<Path>,
	pub(super) item_def: Option<Path>,
	gameplay_anim_state: Option<Path>,
	pin_pulled: Option<Path>,
	throw_time: Option<Path>,
	started_arming: Option<Path>,
	last_shot_time: Option<Path>,
}

impl WeaponPaths {
	pub(super) fn resolve_opt(schema: &Schema, named: &NamedSchema, class_id: u32) -> Result<Option<Self>> {
		if !is_weapon_class(schema, named, class_id) {
			return Ok(None);
		}
		let class_name = schema.class_name(class_id).to_string();

		let req = |parts: &[&str]| {
			named
				.find_path(class_id, parts)
				.with_context(|| format!("14155 target weapon {class_name} lacks {}", parts.join(".")))
		};

		let sec_master_count = req(&[
			"CBodyComponent",
			"m_animationController/m_nSecondarySkeletonMasterCount",
		])?;
		let clip1 = req(&["m_iClip1"])?;
		let anim_alg = req(&["CBodyComponent", "m_animationController/m_nAnimationAlgorithm"])?;
		let deploy_tick = req(&["m_nDeployTick"])?;
		let h_sequence = req(&["CBodyComponent", "m_animationController/m_hSequence"])?;
		let seq_start_time = req(&["CBodyComponent", "m_animationController/m_flSeqStartTime"])?;

		field_ops::check_fixed(schema, class_id, &sec_master_count, &Bits::zigzag(1), Value::I32(1))?;
		field_ops::check_fixed(schema, class_id, &anim_alg, &Bits::varint(6), Value::U32(6))?;
		field_ops::check_fixed(schema, class_id, &deploy_tick, &Bits::varint(2), Value::U32(2))?;

		let reserve_ammo_0 = named.find_path(class_id, &["m_pReserveAmmo"]).map(|ra| {
			let mut s = ra.as_slice().to_vec();
			s.push(0);
			Path::from_slice(&s)
		});

		Ok(Some(Self {
			class_name,
			sec_master_count,
			anim_alg,
			deploy_tick,
			h_sequence,
			seq_start_time,
			anim_time: named.find_path(class_id, &["m_flAnimTime"]),
			clip1,
			reserve_ammo_0,
			in_reload: named.find_path(class_id, &["m_bInReload"]),
			silencer_on: named.find_path(class_id, &["m_bSilencerOn"]),
			item_def: named.find_path(class_id, &["m_AttributeManager.m_Item/m_iItemDefinitionIndex"]),
			gameplay_anim_state: named.find_path(class_id, &["m_iWeaponGameplayAnimState"]),
			pin_pulled: named.find_path(class_id, &["m_bPinPulled"]),
			throw_time: named.find_path(class_id, &["m_fThrowTime"]),
			started_arming: named.find_path(class_id, &["m_bStartedArming"]),
			last_shot_time: named.find_path(class_id, &["m_fLastShotTime"]),
		}))
	}
}

#[derive(Clone, Default)]
pub(super) struct WeaponBaseline {
	pub(super) item_def: Option<u32>,
	pub(super) silencer_on: Option<bool>,
	pub(super) clip1: Option<i32>,
	pub(super) reserve_ammo: Option<i32>,
}

#[derive(Clone)]
pub(super) struct WeaponAction {
	pub(super) action: SymbolId,
	pub(super) attack_type: SymbolId,
	pub(super) reload_stage: SymbolId,
	pub(super) reset_this_tick: bool,
	timeout: f32,
	pub(super) pending_mag_drop: Option<(f32, i32)>,
	pub(super) mag_dropped_this_reload: bool,
}

impl WeaponAction {
	pub(super) fn idle(syms: &Ag2Symbols) -> Self {
		Self {
			action: syms.action_idle,
			attack_type: syms.empty,
			reload_stage: syms.empty,
			reset_this_tick: false,
			timeout: 0.0,
			pending_mag_drop: None,
			mag_dropped_this_reload: false,
		}
	}

	fn trigger(&mut self, action: SymbolId, attack_type: SymbolId, reload_stage: SymbolId, timeout: f32) {
		if self.action != action {
			self.pending_mag_drop = None;
			self.mag_dropped_this_reload = false;
		}
		self.action = action;
		self.attack_type = attack_type;
		self.reload_stage = reload_stage;
		self.reset_this_tick = true;
		self.timeout = timeout;
	}
}

#[derive(Clone)]
pub(super) struct WeaponState {
	pub(super) class_id: u32,
	pub(super) meta: WeaponMeta,
	pub(super) weapon_type_sym: SymbolId,
	pub(super) weapon_cat_sym: SymbolId,
	pub(super) item_def: Option<u32>,
	pub(super) clip1: i32,
	pub(super) reserve_ammo: i32,
	cz75_full_reserve: i32,
	pub(super) in_reload: bool,
	pub(super) silencer_on: Option<bool>,
	pub(super) started_arming: bool,
	pin_pulled: bool,
	throw_time: f32,
	last_shot_time: f32,
	anim_state_this_tick: Option<u32>,
	pub(super) deploy_state_this_tick: bool,
	pub(super) deploy_end_this_tick: bool,
	pub(super) reports_anim_state: bool,
	pub(super) action: WeaponAction,
	pub(super) deploy_tick: Option<u32>,
	pub(super) is_active: bool,
	pub(super) sent_alg: Option<u32>,
	pub(super) sent_master: Option<i32>,
	pub(super) sent_deploy_tick: Option<u32>,
}

impl WeaponState {
	pub(super) fn new(
		class_id: u32,
		class_name: &str,
		base: &WeaponBaseline,
		cz75_full_reserve: i32,
		syms: &Ag2Symbols,
	) -> Self {
		let meta = resolve_weapon_meta(class_name, base.item_def, base.silencer_on);
		let weapon_type_sym = syms.get(meta.weapon_type).unwrap_or(syms.weapon_knife);
		let weapon_cat_sym = category_symbol(meta.weapon_category, syms);
		Self {
			class_id,
			meta,
			weapon_type_sym,
			weapon_cat_sym,
			item_def: base.item_def,
			clip1: base.clip1.unwrap_or(0),
			reserve_ammo: base.reserve_ammo.unwrap_or(0),
			cz75_full_reserve,
			in_reload: false,
			silencer_on: base.silencer_on,
			started_arming: false,
			pin_pulled: false,
			throw_time: 0.0,
			last_shot_time: 0.0,
			anim_state_this_tick: None,
			deploy_state_this_tick: false,
			deploy_end_this_tick: false,
			reports_anim_state: false,
			action: WeaponAction::idle(syms),
			deploy_tick: None,
			is_active: false,
			sent_alg: None,
			sent_master: None,
			sent_deploy_tick: None,
		}
	}

	fn refresh_meta(&mut self, class_name: &str, syms: &Ag2Symbols) {
		self.meta = resolve_weapon_meta(class_name, self.item_def, self.silencer_on);
		self.weapon_type_sym = syms.get(self.meta.weapon_type).unwrap_or(syms.weapon_knife);
		self.weapon_cat_sym = category_symbol(self.meta.weapon_category, syms);
	}

	pub(super) fn decode_fields(
		&mut self,
		schema: &Schema,
		wp: &WeaponPaths,
		fields: &[FieldValue],
		is_create: bool,
		syms: &Ag2Symbols,
	) -> Result<()> {
		self.anim_state_this_tick = None;
		self.deploy_state_this_tick = false;
		self.deploy_end_this_tick = false;
		let prev_clip = self.clip1;
		let prev_reload = self.in_reload;
		let prev_def = self.item_def;
		let prev_silencer = self.silencer_on;
		let prev_arming = self.started_arming;
		let prev_pin = self.pin_pulled;
		let prev_throw = self.throw_time;
		let prev_shot = self.last_shot_time;

		for f in fields {
			match f.path {
				p if p == wp.clip1 => self.clip1 = field_ops::decode_u32(schema, self.class_id, &p, &f.value)? as i32,
				p if wp.reserve_ammo_0 == Some(p) => self.reserve_ammo = field_ops::read_zigzag32(&f.value)?,
				p if wp.in_reload == Some(p) => {
					self.in_reload = field_ops::decode_u32(schema, self.class_id, &p, &f.value)? != 0;
				}
				p if wp.silencer_on == Some(p) => {
					self.silencer_on = Some(field_ops::decode_u32(schema, self.class_id, &p, &f.value)? != 0);
				}
				p if wp.item_def == Some(p) => {
					self.item_def = Some(field_ops::decode_u32(schema, self.class_id, &p, &f.value)?);
				}
				p if wp.gameplay_anim_state == Some(p) => {
					self.anim_state_this_tick = Some(field_ops::decode_u32(schema, self.class_id, &p, &f.value)?);
				}
				p if wp.pin_pulled == Some(p) => {
					self.pin_pulled = field_ops::decode_u32(schema, self.class_id, &p, &f.value)? != 0;
				}
				p if wp.throw_time == Some(p) => {
					self.throw_time = field_ops::decode_f32(schema, self.class_id, &p, &f.value)?;
				}
				p if wp.started_arming == Some(p) => {
					self.started_arming = field_ops::decode_u32(schema, self.class_id, &p, &f.value)? != 0;
				}
				p if wp.last_shot_time == Some(p) => {
					self.last_shot_time = field_ops::decode_f32(schema, self.class_id, &p, &f.value)?;
				}
				_ => {}
			}
		}
		if self.item_def != prev_def || self.silencer_on != prev_silencer {
			self.refresh_meta(&wp.class_name, syms);
		}
		self.reports_anim_state |= self.anim_state_this_tick.is_some();
		self.deploy_end_this_tick =
			matches!(self.anim_state_this_tick, Some(s) if s != WPN_STATE_DEPLOY && s != WPN_STATE_INSPECT);
		if let Some(state_code) = self.anim_state_this_tick
			&& !(is_create
				&& matches!(
					state_code,
					WPN_STATE_DEPLOY | WPN_STATE_SHOOT | WPN_STATE_SHOOT_SECONDARY | WPN_STATE_SHOOT_CHARGE
				))
			&& self.apply_anim_state(state_code, prev_silencer, syms)
		{
			return Ok(());
		}

		if is_create {
			return Ok(());
		}

		if self.started_arming && !prev_arming {
			self.action.trigger(syms.action_c4_plant, syms.empty, syms.empty, 4.0);
			return Ok(());
		} else if !self.started_arming && prev_arming {
			self.action = WeaponAction::idle(syms);
			return Ok(());
		}

		if let (Some(was), Some(now)) = (prev_silencer, self.silencer_on)
			&& was != now
		{
			let act = if now {
				syms.action_silencer_attach
			} else {
				syms.action_silencer_detach
			};
			self.action.trigger(act, syms.empty, syms.empty, 2.0);
			return Ok(());
		}

		if self.throw_time > 0.0 && prev_throw == 0.0 {
			self.action
				.trigger(syms.action_attack, syms.attack_grenade_throw, syms.empty, 0.7);
			return Ok(());
		} else if self.pin_pulled && !prev_pin {
			self.action
				.trigger(syms.action_attack, syms.attack_grenade_charge, syms.empty, 0.8);
			return Ok(());
		} else if !self.pin_pulled && prev_pin && self.throw_time == 0.0 {
			self.action = WeaponAction::idle(syms);
			return Ok(());
		}

		if self.in_reload && !prev_reload {
			let already_reloading = self.action.action == syms.action_reload && self.action.reload_stage == syms.empty;
			if !already_reloading {
				self.action.trigger(syms.action_reload, syms.empty, syms.empty, 5.0);
				self.arm_mag_drop();
			}
		} else if self.is_active
			&& ((self.meta.ammo_max > 0 && self.clip1 < prev_clip)
				|| (self.last_shot_time > prev_shot && !self.in_reload))
		{
			self.action
				.trigger(syms.action_attack, syms.attack_gun_primaryfire, syms.empty, 2.0);
		}
		Ok(())
	}

	fn apply_anim_state(&mut self, state: u32, prev_silencer: Option<bool>, syms: &Ag2Symbols) -> bool {
		match state {
			WPN_STATE_DROPPED | WPN_STATE_HOLSTERED | WPN_STATE_IDLE | WPN_STATE_INSPECT_END => {
				self.action = WeaponAction::idle(syms);
			}
			WPN_STATE_DEPLOY => {
				// Honored only when the pawn is not already deploying (standalone re-deploy without handle change).
				self.deploy_state_this_tick = true;
			}
			WPN_STATE_SHOOT => {
				self.action
					.trigger(syms.action_attack, syms.attack_gun_primaryfire, syms.empty, 2.0);
			}
			WPN_STATE_SHOOT_SECONDARY => {
				self.action
					.trigger(syms.action_attack, syms.attack_gun_secondaryfire, syms.empty, 2.0);
			}
			WPN_STATE_SHOOT_CHARGE => {
				let atk = if self.meta.weapon_type == "weapon_revolver" {
					syms.attack_gun_charge
				} else {
					syms.attack_gun_primaryfire
				};
				self.action.trigger(syms.action_attack, atk, syms.empty, 2.0);
			}
			WPN_STATE_PULL_PIN => {
				self.action
					.trigger(syms.action_attack, syms.attack_grenade_charge, syms.empty, 0.8);
			}
			WPN_STATE_GRENADE_READY => {
				self.action.action = syms.action_attack;
				self.action.attack_type = syms.attack_grenade_ready;
				self.action.reload_stage = syms.empty;
				self.action.timeout = 0.0;
			}
			WPN_STATE_THROW => {
				self.action
					.trigger(syms.action_attack, syms.attack_grenade_throw, syms.empty, 0.7);
			}
			WPN_STATE_C4_PLANT => {
				if self.meta.weapon_type == "weapon_healthshot" {
					self.action
						.trigger(syms.action_healthshot_inject, syms.empty, syms.empty, 2.0);
				} else {
					self.action.trigger(syms.action_c4_plant, syms.empty, syms.empty, 4.0);
				}
			}
			WPN_STATE_KNIFE_PRIMARY_HIT => {
				self.action
					.trigger(syms.action_attack, syms.attack_knife_lighthit, syms.empty, 0.95);
			}
			WPN_STATE_KNIFE_PRIMARY_MISS => {
				self.action
					.trigger(syms.action_attack, syms.attack_knife_lightmiss, syms.empty, 0.95);
			}
			WPN_STATE_KNIFE_SECONDARY_HIT => {
				self.action
					.trigger(syms.action_attack, syms.attack_knife_heavyhit, syms.empty, 0.95);
			}
			WPN_STATE_KNIFE_SECONDARY_MISS => {
				self.action
					.trigger(syms.action_attack, syms.attack_knife_heavymiss, syms.empty, 0.95);
			}
			WPN_STATE_KNIFE_BACKSTAB => {
				self.action
					.trigger(syms.action_attack, syms.attack_knife_heavybackstab, syms.empty, 0.95);
			}
			WPN_STATE_SILENCER_ATTACH | WPN_STATE_SILENCER_DETACH => {
				let act = match (prev_silencer != self.silencer_on, self.silencer_on) {
					(true, Some(true)) => syms.action_silencer_attach,
					(true, Some(false)) => syms.action_silencer_detach,
					_ if state == WPN_STATE_SILENCER_ATTACH => syms.action_silencer_attach,
					_ => syms.action_silencer_detach,
				};
				self.action.trigger(act, syms.empty, syms.empty, 2.0);
			}
			WPN_STATE_RELOAD => {
				let already_reloading =
					self.action.action == syms.action_reload && self.action.reload_stage == syms.empty;
				self.action.trigger(syms.action_reload, syms.empty, syms.empty, 5.0);
				if !already_reloading {
					self.arm_mag_drop();
				}
			}
			WPN_STATE_RELOAD_OUTRO => {
				self.action.action = syms.action_reload;
				self.action.reload_stage = syms.reload_stage_outro;
				self.action.timeout = 5.0;
				self.action.pending_mag_drop = None;
				self.action.mag_dropped_this_reload = false;
			}
			WPN_STATE_INSPECT => {
				self.action.trigger(syms.action_inspect, syms.empty, syms.empty, 4.0);
			}
			_ => return false,
		}
		true
	}

	pub(super) fn cz75_front_mag_removed(&self) -> bool {
		self.meta.weapon_type == "weapon_cz75a" && self.reserve_ammo < self.cz75_full_reserve
	}

	fn arm_mag_drop(&mut self) {
		if !self.action.mag_dropped_this_reload
			&& self.action.pending_mag_drop.is_none()
			&& let Some((token, full, empty)) = self.meta.mag_drop
		{
			let (full, empty) = if self.cz75_front_mag_removed() {
				CZ75_RELOAD2_MAG_DROP
			} else {
				(full, empty)
			};
			// The clip refills only near the reload's end, so it still reads 0 when an empty reload starts.
			let delay = if self.clip1 == 0 { empty } else { full };
			self.action.pending_mag_drop = Some((delay as f32 / TICK_RATE_HZ, token));
		}
	}

	pub(super) fn advance_timers(&mut self, dt: f32, syms: &Ag2Symbols) {
		self.anim_state_this_tick = None;
		self.deploy_end_this_tick = false;
		self.action.reset_this_tick = false;
		if let Some((rem, _)) = &mut self.action.pending_mag_drop {
			*rem -= dt;
		}
		if self.action.timeout > 0.0 {
			self.action.timeout -= dt;
			if self.action.timeout <= 0.0 {
				if self.action.action == syms.action_attack && self.action.attack_type == syms.attack_grenade_charge {
					self.action.attack_type = syms.attack_grenade_ready;
					self.action.timeout = 0.0;
				} else {
					self.action = WeaponAction::idle(syms);
				}
			}
		}
	}
}

#[allow(clippy::option_option)]
pub(super) fn weapon_paths_for<'m>(
	cache: &'m mut Vec<Option<Option<WeaponPaths>>>,
	schema: &Schema,
	named: &NamedSchema,
	class_id: u32,
) -> Result<Option<&'m WeaponPaths>> {
	let idx = class_id as usize;
	if idx >= cache.len() {
		cache.resize(idx + 1, None);
	}
	if cache[idx].is_none() {
		cache[idx] = Some(WeaponPaths::resolve_opt(schema, named, class_id)?);
	}
	Ok(cache[idx].as_ref().and_then(Option::as_ref))
}
