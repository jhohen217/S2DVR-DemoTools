use super::ag2_symbols::FiredParticle;
use crate::assets::ag2::{Ag2Bundle, ParticleEventType};
use crate::convert::field_ops;
use crate::demo::packet::msg;
use crate::demo::{NetMessage, pb};
use anyhow::Result;

const PATTACH_POINT: u64 = 4;

// CMsgSource1LegacyGameEventList
const GE_LIST_DESCRIPTORS: u32 = 1;
const GE_DESC_EVENTID: u32 = 1;
const GE_DESC_NAME: u32 = 2;
const GE_DESC_KEYS: u32 = 3;
const GE_KEY_NAME: u32 = 2;

// CMsgSource1LegacyGameEvent
const GE_EVENT_ID: u32 = 2;
const GE_EVENT_KEYS: u32 = 3;
const GE_VAL_STRING: u32 = 2;
const GE_VAL_LONG: u32 = 4;
const GE_VAL_SHORT: u32 = 5;
const GE_VAL_BYTE: u32 = 6;

// CUserMsg_ParticleManager
const PM_TYPE: u32 = 1;
const PM_INDEX: u32 = 2;
const PM_CREATE: u32 = 4;
const PM_UPDATE_ENT: u32 = 12;
const PM_OP_CREATE: u64 = 0;
const PM_OP_SET_ENT: u64 = 5;

// CUserMsg_ParticleManager.CreateParticle
const PM_CREATE_NAME_INDEX: u32 = 1;
const PM_CREATE_ATTACH_TYPE: u32 = 2;
const PM_CREATE_ENTITY_HANDLE: u32 = 3;
const PM_CREATE_CONFIG_NAME: u32 = 7;
const PM_CREATE_SKIP_LOCAL_PLAYER: u32 = 8;

// CUserMsg_ParticleManager.UpdateParticleEnt
const PM_ENT_CONTROL_POINT: u32 = 1;
const PM_ENT_HANDLE: u32 = 2;
const PM_ENT_ATTACH_TYPE: u32 = 3;
const PM_ENT_ATTACHMENT: u32 = 4;
const PM_ENT_INCLUDE_WEARABLES: u32 = 6;

// CCSUsrMsg_WeaponMagDrop
const MAG_DROP_ENTITY_INDEX: u32 = 1;
const MAG_DROP_BONE_TOKEN: u32 = 2;
const MAG_DROP_COUNT: u32 = 3;

#[derive(Clone, Debug)]
pub(super) struct PlayerHurtEvent {
	pub(super) victim_entity: i32,
	pub(super) attacker_entity: Option<i32>,
	pub(super) hitgroup: i32,
	pub(super) weapon: String,
}

#[derive(Default)]
pub(super) struct GameEventTracker {
	player_hurt_id: Option<i32>,
	userid_pawn_idx: Option<usize>,
	attacker_pawn_idx: Option<usize>,
	weapon_idx: Option<usize>,
	hitgroup_idx: Option<usize>,
}

fn parse_pawn_handle(raw: u64) -> Option<i32> {
	field_ops::parse_entity_handle(raw).map(|(_, idx)| idx)
}

impl GameEventTracker {
	pub(super) fn observe(&mut self, msg: &NetMessage) -> Result<Option<PlayerHurtEvent>> {
		match msg.msg_type {
			msg::GE_SOURCE1_LEGACY_GAME_EVENT_LIST => {
				self.player_hurt_id = None;
				self.userid_pawn_idx = None;
				self.attacker_pawn_idx = None;
				self.weapon_idx = None;
				self.hitgroup_idx = None;

				for desc in pb::get_repeated(&msg.payload, GE_LIST_DESCRIPTORS)? {
					if pb::get_str(desc, GE_DESC_NAME)? == Some("player_hurt") {
						self.player_hurt_id = pb::get_varint(desc, GE_DESC_EVENTID)?.map(pb::int32);
						for (idx, key) in pb::get_repeated(desc, GE_DESC_KEYS)?.into_iter().enumerate() {
							match pb::get_str(key, GE_KEY_NAME)? {
								Some("userid_pawn") => self.userid_pawn_idx = Some(idx),
								Some("attacker_pawn") => self.attacker_pawn_idx = Some(idx),
								Some("weapon") => self.weapon_idx = Some(idx),
								Some("hitgroup") => self.hitgroup_idx = Some(idx),
								_ => {}
							}
						}
						break;
					}
				}
				Ok(None)
			}
			msg::GE_SOURCE1_LEGACY_GAME_EVENT => {
				let Some(hurt_id) = self.player_hurt_id else {
					return Ok(None);
				};
				if pb::get_varint(&msg.payload, GE_EVENT_ID)?.map(pb::int32) != Some(hurt_id) {
					return Ok(None);
				}

				let keys = pb::get_repeated(&msg.payload, GE_EVENT_KEYS)?;
				let Some(victim_entity) = self
					.userid_pawn_idx
					.and_then(|i| keys.get(i))
					.and_then(|k| pb::get_varint(k, GE_VAL_LONG).transpose())
					.transpose()?
					.and_then(parse_pawn_handle)
				else {
					return Ok(None);
				};

				let attacker_entity = self
					.attacker_pawn_idx
					.and_then(|i| keys.get(i))
					.and_then(|k| pb::get_varint(k, GE_VAL_LONG).transpose())
					.transpose()?
					.and_then(parse_pawn_handle);

				let weapon = self
					.weapon_idx
					.and_then(|i| keys.get(i))
					.and_then(|k| pb::get_str(k, GE_VAL_STRING).transpose())
					.transpose()?
					.unwrap_or_default()
					.to_string();

				let hitgroup = match self.hitgroup_idx.and_then(|i| keys.get(i)) {
					Some(k) => if let Some(v) = pb::get_varint(k, GE_VAL_BYTE)? {
						Some(v)
					} else if let Some(v) = pb::get_varint(k, GE_VAL_SHORT)? {
						Some(v)
					} else {
						pb::get_varint(k, GE_VAL_LONG)?
					}
					.map_or(0, pb::int32),
					None => 0,
				};

				Ok(Some(PlayerHurtEvent {
					victim_entity,
					attacker_entity,
					hitgroup,
					weapon,
				}))
			}
			_ => Ok(None),
		}
	}
}

pub(super) struct EffectEmitter {
	next_particle_index: i32,
}

impl Default for EffectEmitter {
	fn default() -> Self {
		Self { next_particle_index: 1 }
	}
}

impl EffectEmitter {
	pub(super) fn emit_particle(
		&mut self,
		ev: &FiredParticle,
		bundle: &Ag2Bundle,
		weapon_handle: u32,
		out: &mut Vec<NetMessage>,
	) -> Result<bool> {
		match ev.event_type {
			ParticleEventType::CreateCfg => {
				// Configured events without a configuration name (e.g. AWP ground smoke) are never sent.
				let cfg = bundle.symbol(ev.config)?;
				if cfg.is_empty() {
					return Ok(false);
				}
				let idx = self.next_particle_index;
				self.next_particle_index = self.next_particle_index.wrapping_add(1).max(1);

				let mut sub = Vec::with_capacity(48);
				pb::write_fixed64_field(&mut sub, PM_CREATE_NAME_INDEX, ev.particle_system_id);
				pb::write_int32_field(&mut sub, PM_CREATE_ATTACH_TYPE, -1);
				pb::write_varint_field(&mut sub, PM_CREATE_ENTITY_HANDLE, u64::from(weapon_handle));
				pb::write_bytes_field(&mut sub, PM_CREATE_CONFIG_NAME, cfg.as_bytes());
				pb::write_varint_field(&mut sub, PM_CREATE_SKIP_LOCAL_PLAYER, 0);

				let mut payload = Vec::with_capacity(sub.len() + 12);
				pb::write_varint_field(&mut payload, PM_TYPE, PM_OP_CREATE);
				pb::write_int32_field(&mut payload, PM_INDEX, idx);
				pb::write_bytes_field(&mut payload, PM_CREATE, &sub);
				out.push(NetMessage::new(msg::UM_PARTICLE_MANAGER, payload));
			}
			ParticleEventType::Create => {
				if bundle.symbol(ev.attachment_point_0)? != "muzzle_flash2" {
					return Ok(false);
				}
				let idx = self.next_particle_index;
				self.next_particle_index = self.next_particle_index.wrapping_add(1).max(1);

				let mut sub1 = Vec::with_capacity(24);
				pb::write_fixed64_field(&mut sub1, PM_CREATE_NAME_INDEX, ev.particle_system_id);
				pb::write_varint_field(&mut sub1, PM_CREATE_ATTACH_TYPE, 0);
				pb::write_varint_field(&mut sub1, PM_CREATE_ENTITY_HANDLE, u64::from(weapon_handle));
				pb::write_varint_field(&mut sub1, PM_CREATE_SKIP_LOCAL_PLAYER, 0);

				let mut payload1 = Vec::with_capacity(sub1.len() + 12);
				pb::write_varint_field(&mut payload1, PM_TYPE, PM_OP_CREATE);
				pb::write_int32_field(&mut payload1, PM_INDEX, idx);
				pb::write_bytes_field(&mut payload1, PM_CREATE, &sub1);
				out.push(NetMessage::new(msg::UM_PARTICLE_MANAGER, payload1));

				let mut sub2 = Vec::with_capacity(16);
				pb::write_varint_field(&mut sub2, PM_ENT_CONTROL_POINT, 0);
				pb::write_varint_field(&mut sub2, PM_ENT_HANDLE, u64::from(weapon_handle));
				pb::write_varint_field(&mut sub2, PM_ENT_ATTACH_TYPE, PATTACH_POINT);
				pb::write_varint_field(&mut sub2, PM_ENT_ATTACHMENT, 2);
				pb::write_varint_field(&mut sub2, PM_ENT_INCLUDE_WEARABLES, 1);

				let mut payload2 = Vec::with_capacity(sub2.len() + 12);
				pb::write_varint_field(&mut payload2, PM_TYPE, PM_OP_SET_ENT);
				pb::write_int32_field(&mut payload2, PM_INDEX, idx);
				pb::write_bytes_field(&mut payload2, PM_UPDATE_ENT, &sub2);
				out.push(NetMessage::new(msg::UM_PARTICLE_MANAGER, payload2));
			}
		}

		Ok(true)
	}

	pub(super) fn emit_mag_drop(&mut self, pawn_index: i32, bone_token: i32, out: &mut Vec<NetMessage>) {
		let mut payload = Vec::with_capacity(18);
		pb::write_varint_field(&mut payload, MAG_DROP_ENTITY_INDEX, pawn_index as u64);
		pb::write_int32_field(&mut payload, MAG_DROP_BONE_TOKEN, bone_token);
		pb::write_varint_field(&mut payload, MAG_DROP_COUNT, 1);
		out.push(NetMessage::new(msg::CS_UM_WEAPON_MAG_DROP, payload));
	}
}

pub(super) fn splice_before_net_tick(messages: &mut Vec<NetMessage>, extra: Vec<NetMessage>) {
	if extra.is_empty() {
		return;
	}
	let pos = messages
		.iter()
		.position(|m| m.msg_type == msg::NET_TICK)
		.unwrap_or(messages.len());
	messages.splice(pos..pos, extra);
}
