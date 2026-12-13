//! Data processing utilities for CS2 demo parsing
//!
//! This module handles the main processing logic for extracting
//! tick-by-tick data from parsed CS2 demos.

use ahash::AHashMap;
use parser::first_pass::prop_controller::*;
use parser::parse_demo::DemoOutput;
use parser::second_pass::variants::{PropColumn, VarVec};
use std::collections::HashSet;

use super::button_press::ButtonParser;
use super::cache::DataCache;
use super::data_extraction::*;
use super::data_types::{
    GloveCosmeticObservation, KeychainObservation, PlayerStateObservation, StickerObservation,
    TickRecord, WeaponCosmeticObservation,
};
use super::team_parser;
use super::velocity_processing::VelocityColumns;

/// Data processing configuration
#[derive(Debug, Clone)]
pub struct ProcessingConfig {
    // pub target_steamid: u64,
    pub debug_output: bool,
    pub data_offset: usize,
}

impl ProcessingConfig {
    pub fn new(_target_steamid: u64) -> Self {
        Self {
            // target_steamid,
            debug_output: false,
            data_offset: 0,
        }
    }

    pub fn with_debug(mut self, debug: bool) -> Self {
        self.debug_output = debug;
        self
    }

    pub fn with_data_offset(mut self, offset: usize) -> Self {
        self.data_offset = offset;
        self
    }
}

/// Data processor for CS2 demo tick data
pub struct TickDataProcessor {
    config: ProcessingConfig,
    cache: DataCache,
}

fn keychain_observation(
    df: &AHashMap<u32, PropColumn>,
    index: usize,
) -> Option<KeychainObservation> {
    let packed = df
        .get(&WEAPON_KEYCHAIN_ID)
        .and_then(|column| column.data.as_ref())
        .and_then(|data| match data {
            VarVec::U32Vec(values) => values.get(index),
            _ => None,
        })?;
    if packed.len() != 9 || packed[0] == 0 {
        return None;
    }
    let mask = packed[1];
    let raw = |bit: u32, index: usize| ((mask & (1 << bit)) != 0).then_some(packed[index]);
    let float = |bit, index| {
        raw(bit, index)
            .map(f32::from_bits)
            .filter(|value| value.is_finite())
    };
    Some(KeychainObservation {
        keychain_id: packed[0],
        offset_x: float(0, 2),
        offset_y: float(1, 3),
        offset_z: float(2, 4),
        seed: raw(3, 5),
        highlight: raw(4, 6),
        sticker_id: raw(5, 7),
        display_case_keychain_id: raw(6, 8),
    })
}

/// Count the same living frames and first-dead markers as the dense replay
/// extractor, without materializing any TickRecords on a validated cache hit.
pub(super) fn count_player_records(
    df: &AHashMap<u32, PropColumn>,
    tracked: &[u64],
) -> Option<usize> {
    let len = df.get(&TICK_ID)?.len();
    let VarVec::U64(ids) = df.get(&STEAMID_ID)?.data.as_ref()? else {
        return None;
    };
    if df.get(&IS_ALIVE_ID)?.len() != len || ids.len() != len {
        return None;
    }
    let mut dead = HashSet::new();
    let mut count = 0;
    for (i, id) in ids.iter().enumerate() {
        let Some(id) = *id else {
            continue;
        };
        if !tracked.contains(&id) {
            continue;
        }
        if get_bool_as_u32(df, &IS_ALIVE_ID, i) != 0 {
            dead.remove(&id);
        } else if !dead.insert(id) {
            continue;
        }
        count += 1;
    }
    Some(count)
}

impl TickDataProcessor {
    /// Create a new tick data processor
    pub fn new(config: ProcessingConfig) -> Self {
        Self {
            config,
            cache: DataCache::new(),
        }
    }

    /// Process demo output for multiple players and return grouped records
    ///
    /// This is the high-performance version that processes all players in a single pass
    /// and groups the results by SteamID, avoiding the need for multiple demo parses.
    ///
    /// # Arguments
    /// * `output` - The parsed demo output containing all player data
    /// * `tracked_steamids` - Vector of SteamIDs to extract data for
    ///
    /// # Returns
    /// * HashMap mapping SteamID to vector of TickRecords for that player
    pub fn process_demo_output_multi_player(
        &mut self,
        output: &DemoOutput,
        tracked_steamids: &[u64],
    ) -> Result<std::collections::HashMap<u64, Vec<TickRecord>>, Box<dyn std::error::Error>> {
        let data_len = self.get_data_length(&output.df)?;

        if self.config.debug_output {
            println!(
                "Processing {} data points for {} players...",
                data_len,
                tracked_steamids.len()
            );
        }

        // Initialize cache with demo data
        self.cache.initialize(output, self.config.debug_output);

        let mut players: AHashMap<u64, (team_parser::Side, Vec<TickRecord>)> = tracked_steamids
            .iter()
            .map(|&id| (id, Default::default()))
            .collect();

        // Calculate velocity offset using the first tracked SteamID as reference
        let reference_steamid = tracked_steamids.get(0).copied().unwrap_or(0);
        let velocity_offset = self.cache.get_velocity_offset(
            &output.df,
            data_len,
            reference_steamid,
            self.config.debug_output,
        );

        if self.config.debug_output {
            println!(
                "Using cached velocity offset: {} (reference SteamID: {})",
                velocity_offset, reference_steamid
            );
        }

        let cols = FrameColumns::new(&output.df, &self.cache);
        let mut stickers = Vec::new();
        let ids = match cols.steamid.0 {
            Some(VarVec::U64(ids)) => ids.as_slice(),
            _ => &[],
        };
        for (i, id) in ids.iter().take(data_len).enumerate() {
            let Some(&steamid) = id.as_ref() else {
                continue;
            };
            let Some((side, records)) = players.get_mut(&steamid) else {
                continue;
            };
            let previous = records.last();
            // A new window starts without team history. A direct sample always
            // wins, including while dead or when switching sides at halftime.
            if let Some(observed) = cols.teams.at(i) {
                *side = observed;
            }
            let team = *side;
            if cols.alive.flag(i) == 0 {
                if previous.is_none_or(|row| row.alive != 0) {
                    records
                        .push(self.create_dead_record_for_steamid(&output.df, i, steamid, team)?);
                }
                continue;
            }
            let record = self.extract_tick_record_for_steamid(
                &output.df,
                i,
                velocity_offset,
                steamid,
                team,
                &cols,
                previous.and_then(|row| row.weapon_cosmetic.as_ref()),
                &mut stickers,
            )?;
            records.push(record);
        }

        if self.config.debug_output {
            for (&steamid, (_, records)) in &players {
                println!("SteamID {}: {} records", steamid, records.len());
            }
        }

        Ok(players
            .into_iter()
            .map(|(id, (_, rows))| (id, rows))
            .collect())
    }

    /// Get the data length from the tick column
    fn get_data_length(
        &self,
        df: &AHashMap<u32, PropColumn>,
    ) -> Result<usize, Box<dyn std::error::Error>> {
        if let Some(tick_data) = df.get(&TICK_ID) {
            Ok(tick_data.len())
        } else {
            Err("No tick data found".into())
        }
    }

    fn extract_cached_i32_property(
        &self,
        df: &AHashMap<u32, PropColumn>,
        index: usize,
        property_name: &str,
    ) -> Option<i32> {
        self.cache
            .name_to_id
            .get(property_name)
            .and_then(|prop_id| get_i32_value(df, prop_id, index))
    }

    fn extract_cached_xyz_property(
        &self,
        df: &AHashMap<u32, PropColumn>,
        index: usize,
        property_name: &str,
    ) -> Option<[f32; 3]> {
        self.cache
            .name_to_id
            .get(property_name)
            .and_then(|prop_id| get_xyz_value(df, prop_id, index))
    }

    /// Create a DEAD record for a specific SteamID (multi-player version)
    fn create_dead_record_for_steamid(
        &self,
        df: &AHashMap<u32, PropColumn>,
        index: usize,
        steamid: u64,
        team: team_parser::Side,
    ) -> Result<TickRecord, Box<dyn std::error::Error>> {
        // Get tick and player information
        let tick = get_i32_value(df, &self.cache.common_prop_ids.tick_id, index).unwrap_or(0);

        Ok(TickRecord {
            button_observation: None,
            state: PlayerStateObservation::default(),
            tick,
            pawn_entity_id: Column::named(df, &self.cache.name_to_id, "entity_id").unsigned(index),
            agent_definition_index: Column::named(
                df,
                &self.cache.name_to_id,
                "CCSPlayerController.m_nPawnCharacterDefIndex",
            )
            .unsigned(index),
            weapon: "DEAD".to_string(),
            weapon_id: "nan".to_string(),
            pos_x: f32::NAN, // Changed from 0.0 to NAN to prevent rendering at origin
            pos_y: f32::NAN, // Changed from 0.0 to NAN to prevent rendering at origin
            pos_z: f32::NAN, // Changed from 0.0 to NAN to prevent rendering at origin
            view_pitch: 0.0,
            view_yaw: 0.0,
            steamid,
            team,
            ammo: 0,
            in_reload: 0,
            scoped: 0,
            inspecting: 0,
            airborne: 0,
            velocity: 0.00,
            velocity_x: 0.00,
            velocity_y: 0.00,
            velocity_z: 0.00,
            mouse_velocity: 0.0,
            walking: 0,
            defusing: 0,
            fw: 0,
            lf: 0,
            rt: 0,
            bk: 0,
            fire: 0,
            right_click: 0,
            alive: 0,
            health: 0,
            armor: 0,
            crouching: 0,
            weapon_cosmetic: None,
            glove_cosmetic: None,
            ragdoll_damage_bone: self.extract_cached_i32_property(
                df,
                index,
                "CCSPlayerPawn.m_nRagdollDamageBone",
            ),
            ragdoll_damage_position: self.extract_cached_xyz_property(
                df,
                index,
                "CCSPlayerPawn.m_vRagdollDamagePosition",
            ),
            ragdoll_damage_force: self.extract_cached_xyz_property(
                df,
                index,
                "CCSPlayerPawn.m_vRagdollDamageForce",
            ),
            ragdoll_server_origin: self.extract_cached_xyz_property(
                df,
                index,
                "CCSPlayerPawn.m_vRagdollServerOrigin",
            ),
        })
    }

    /// Extract a complete tick record for a specific SteamID (multi-player version)
    fn extract_tick_record_for_steamid(
        &mut self,
        df: &AHashMap<u32, PropColumn>,
        index: usize,
        velocity_offset: usize,
        steamid: u64,
        team: team_parser::Side,
        cols: &FrameColumns<'_>,
        previous: Option<&std::sync::Arc<WeaponCosmeticObservation>>,
        stickers: &mut Vec<StickerObservation>,
    ) -> Result<TickRecord, Box<dyn std::error::Error>> {
        let debug_first_tick = self.config.debug_output && index == 0;

        let tick = cols.tick.signed(index).unwrap_or_default();
        let weapon_name = cols.name.text(index).unwrap_or_default().to_owned();
        let weapon_id = cols.weapon.at(index);
        let pos_x = cols.x.float(index).unwrap_or_default();
        let pos_y = cols.y.float(index).unwrap_or_default();
        let pos_z = cols.z.float(index).unwrap_or_default();
        let pitch = cols.pitch.float(index).unwrap_or_default();
        let yaw = cols.yaw.float(index).unwrap_or_default();
        let button_observation = cols.buttons.at(index);
        let button_mask = button_observation.map_or(0, |observation| observation.mask);
        let button_states = ButtonParser::extract_button_states(button_mask);

        if debug_first_tick {
            ButtonParser::debug_print_buttons(button_mask, &button_states);
        }
        let ammo = cols.ammo.unsigned(index).unwrap_or_default();
        let in_reload = cols.reload.flag(index);
        let scoped = cols.scoped.flag(index);
        let inspecting = button_states.inspect;

        // Extract velocity data using the dedicated velocity processor
        let (velocity, velocity_x, velocity_y, velocity_z) =
            cols.velocity.at(index, velocity_offset, debug_first_tick);

        let airborne = cols.airborne.flag(index);
        let mouse_velocity =
            super::velocity_processing::round_to_2_decimals(mouse_velocity(cols.yaw, index, yaw));
        let walking = cols.walking.flag(index);
        let defusing = cols.defusing.flag(index);
        let health = cols.health.unsigned(index).unwrap_or(100).min(255) as u8;
        let armor = cols.armor.unsigned(index).unwrap_or_default().min(255) as u8;
        let crouching = cols.crouching.flag(index);
        let weapon_cosmetic = cols.weapon_cosmetic(df, index, previous, stickers);
        let glove_cosmetic = cols.glove_cosmetic(index);

        Ok(TickRecord {
            button_observation,
            state: cols.player_state(index),
            tick,
            pawn_entity_id: cols.entity.unsigned(index),
            agent_definition_index: cols.agent.unsigned(index),
            weapon: weapon_name,
            weapon_id,
            pos_x,
            pos_y,
            pos_z,
            view_pitch: pitch,
            view_yaw: yaw,
            steamid,
            team,
            ammo,
            in_reload,
            scoped,
            inspecting,
            airborne,
            velocity,
            velocity_x,
            velocity_y,
            velocity_z,
            mouse_velocity,
            walking,
            defusing,
            fw: button_states.forward,
            lf: button_states.left,
            rt: button_states.right,
            bk: button_states.back,
            fire: button_states.fire,
            right_click: button_states.right_click,
            alive: 1,
            health,
            armor,
            crouching,
            weapon_cosmetic,
            glove_cosmetic,
            ragdoll_damage_bone: None,
            ragdoll_damage_position: None,
            ragdoll_damage_force: None,
            ragdoll_server_origin: None,
        })
    }
}

/// Resolve the property names once per dataframe, including fallback columns.
struct FrameColumns<'a> {
    buttons: super::button_press::ButtonColumns<'a>,
    weapon: WeaponColumns<'a>,
    velocity: VelocityColumns<'a>,
    teams: team_parser::TeamColumns<'a>,
    steamid: Column<'a>,
    name: Column<'a>,
    tick: Column<'a>,
    x: Column<'a>,
    y: Column<'a>,
    z: Column<'a>,
    pitch: Column<'a>,
    yaw: Column<'a>,
    alive: Column<'a>,
    airborne: Column<'a>,
    ammo: Column<'a>,
    reload: Column<'a>,
    scoped: Column<'a>,
    walking: Column<'a>,
    defusing: Column<'a>,
    health: Column<'a>,
    armor: Column<'a>,
    crouching: Column<'a>,
    entity: Column<'a>,
    agent: Column<'a>,
    game_time: Column<'a>,
    flash: Column<'a>,
    alpha: Column<'a>,
    duck: Column<'a>,
    offset_x: Column<'a>,
    offset_y: Column<'a>,
    offset_z: Column<'a>,
    high: Column<'a>,
    low: Column<'a>,
    item: Column<'a>,
    quality: Column<'a>,
    custom: Column<'a>,
    glove: Column<'a>,
    state_airborne: Column<'a>,
    skin: Column<'a>,
    seed: Column<'a>,
    wear: Column<'a>,
    glove_paint: Column<'a>,
    glove_seed: Column<'a>,
    glove_wear: Column<'a>,
    stickers: Column<'a>,
}

impl<'a> FrameColumns<'a> {
    fn new(df: &'a AHashMap<u32, PropColumn>, cache: &DataCache) -> Self {
        let ids = &cache.common_prop_ids;
        let by_id = |id| Column::by_id(df, id);
        let named = |name: &str| Column::named(df, &cache.name_to_id, name);
        Self {
            buttons: super::button_press::ButtonColumns::new(df, &cache.name_to_id),
            velocity: VelocityColumns::new(df, ids),
            weapon: WeaponColumns::new(df, &cache.name_to_id),
            teams: team_parser::TeamColumns::new(df, &cache.name_to_id),
            steamid: by_id(ids.steamid_id),
            name: by_id(ids.weapon_name_id),
            tick: by_id(ids.tick_id),
            x: by_id(ids.player_x_id),
            y: by_id(ids.player_y_id),
            z: by_id(ids.player_z_id),
            pitch: by_id(ids.pitch_id),
            yaw: by_id(ids.yaw_id),
            alive: by_id(ids.is_alive_id),
            airborne: by_id(ids.is_airborne_id),
            ammo: named("m_iClip1"),
            reload: named("m_bInReload"),
            scoped: named("CCSPlayerPawn.m_bIsScoped"),
            walking: named("CCSPlayerPawn.m_bIsWalking"),
            defusing: named("CCSPlayerPawn.m_bIsDefusing"),
            health: named("CCSPlayerPawn.m_iHealth"),
            armor: named("CCSPlayerPawn.m_ArmorValue"),
            crouching: named("CCSPlayerPawn.CCSPlayer_MovementServices.m_bDucked"),
            entity: named("entity_id"),
            agent: named("CCSPlayerController.m_nPawnCharacterDefIndex"),
            game_time: named("game_time"),
            flash: named("CCSPlayerPawn.m_flFlashDuration"),
            alpha: named("CCSPlayerPawn.m_flFlashMaxAlpha"),
            duck: named("CCSPlayerPawn.CCSPlayer_MovementServices.m_flDuckAmount"),
            offset_x: named("CCSPlayerPawn.m_vecX"),
            offset_y: named("CCSPlayerPawn.m_vecY"),
            offset_z: named("CCSPlayerPawn.m_vecZ"),
            high: named("item_id_high"),
            low: named("item_id_low"),
            item: named("m_iItemDefinitionIndex"),
            quality: named("m_iEntityQuality"),
            custom: named("m_szCustomName"),
            glove: named("CCSPlayerPawn.m_iItemDefinitionIndex"),
            state_airborne: by_id(IS_AIRBORNE_ID),
            skin: by_id(WEAPON_SKIN_ID),
            seed: by_id(WEAPON_PAINT_SEED),
            wear: by_id(WEAPON_FLOAT),
            glove_paint: by_id(GLOVE_PAINT_ID),
            glove_seed: by_id(GLOVE_PAINT_SEED),
            glove_wear: by_id(GLOVE_PAINT_FLOAT),
            stickers: by_id(WEAPON_STICKERS_ID),
        }
    }

    fn player_state(&self, index: usize) -> PlayerStateObservation {
        let float = |col: Column<'_>| col.float(index).filter(|v| v.is_finite());
        PlayerStateObservation {
            game_time: float(self.game_time),
            airborne: self.state_airborne.boolean(index),
            scoped: self.scoped.boolean(index),
            flash_duration: float(self.flash),
            flash_max_alpha: float(self.alpha),
            duck_amount: float(self.duck),
            view_offset: (|| {
                Some([
                    float(self.offset_x)?,
                    float(self.offset_y)?,
                    float(self.offset_z)?,
                ])
            })(),
        }
    }

    fn weapon_cosmetic(
        &self,
        df: &AHashMap<u32, PropColumn>,
        index: usize,
        previous: Option<&std::sync::Arc<WeaponCosmeticObservation>>,
        scratch: &mut Vec<StickerObservation>,
    ) -> Option<std::sync::Arc<WeaponCosmeticObservation>> {
        let paint_kit_id = self.skin.unsigned(index)?;
        let high = self.high.unsigned(index);
        let low = self.low.unsigned(index);
        scratch.clear();
        scratch.extend(
            self.stickers
                .0
                .and_then(|data| match data {
                    VarVec::Stickers(values) => values.get(index),
                    _ => None,
                })
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .map(|sticker| StickerObservation {
                    sticker_id: sticker.id,
                    wear: sticker.wear,
                    slot: Some(sticker.slot),
                    scale: sticker.scale,
                    rotation: sticker.rotation,
                    offset_x: sticker.offset_x,
                    offset_y: sticker.offset_y,
                    schema: sticker.schema,
                }),
        );
        let keychain = keychain_observation(df, index);
        let mut current = WeaponCosmeticObservation {
            item_definition_index: self
                .item
                .unsigned(index)
                .and_then(|v| u16::try_from(v).ok()),
            item_id: match (high, low) {
                (Some(high), Some(low)) => Some(((high as u64) << 32) | low as u64),
                _ => None,
            },
            paint_kit_id: Some(paint_kit_id),
            paint_seed: self.seed.unsigned(index),
            wear: self.wear.float(index),
            quality: self
                .quality
                .unsigned(index)
                .and_then(|v| u16::try_from(v).ok()),
            stattrak: None,
            custom_name: None,
            stickers: std::mem::take(scratch),
            keychain,
        };
        let name = self.custom.text(index);
        if let Some(last) = previous {
            if last.custom_name.as_deref() == name
                && super::s2r_output::same_weapon_details(last, &current)
            {
                *scratch = current.stickers;
                return Some(std::sync::Arc::clone(last));
            }
        }
        current.custom_name = name.map(str::to_owned);
        Some(std::sync::Arc::new(current))
    }

    fn glove_cosmetic(&self, index: usize) -> Option<GloveCosmeticObservation> {
        let paint_kit_id = self.glove_paint.unsigned(index)?;
        Some(GloveCosmeticObservation {
            item_definition_index: self
                .glove
                .unsigned(index)
                .and_then(|v| u16::try_from(v).ok()),
            item_id: None,
            paint_kit_id: Some(paint_kit_id),
            paint_seed: self.glove_seed.unsigned(index),
            wear: self.glove_wear.float(index),
            quality: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_count_preserves_death_markers_and_respawns_per_player() {
        let column = |data| PropColumn {
            data: Some(data),
            num_nones: 0,
        };
        let mut df = AHashMap::from([
            (TICK_ID, column(VarVec::I32((0..8).map(Some).collect()))),
            (
                STEAMID_ID,
                column(VarVec::U64(vec![
                    Some(1),
                    Some(1),
                    Some(2),
                    Some(1),
                    Some(1),
                    Some(1),
                    None,
                    Some(3),
                ])),
            ),
            (
                IS_ALIVE_ID,
                column(VarVec::Bool(vec![
                    Some(true),
                    Some(false),
                    None,
                    Some(false),
                    Some(true),
                    Some(false),
                    None,
                    Some(true),
                ])),
            ),
        ]);
        assert_eq!(count_player_records(&df, &[1, 2]), Some(5));
        assert_eq!(count_player_records(&df, &[1]), Some(4));
        df.remove(&IS_ALIVE_ID);
        assert_eq!(count_player_records(&df, &[1]), None);
    }

    #[test]
    fn entity_id_accepts_nonnegative_i32_and_legacy_u32_but_rejects_negative() {
        let prop_id = ENTITY_ID_ID;
        let i32_df = AHashMap::from([(
            prop_id,
            PropColumn {
                data: Some(VarVec::I32(vec![Some(206), Some(-1)])),
                num_nones: 0,
            },
        )]);
        assert_eq!(Column::by_id(&i32_df, prop_id).unsigned(0), Some(206));
        assert_eq!(Column::by_id(&i32_df, prop_id).unsigned(1), None);

        let u32_df = AHashMap::from([(
            prop_id,
            PropColumn {
                data: Some(VarVec::U32(vec![Some(441)])),
                num_nones: 0,
            },
        )]);
        assert_eq!(Column::by_id(&u32_df, prop_id).unsigned(0), Some(441));
    }

    #[test]
    fn packed_keychain_column_decodes_optional_fields_without_numeric_float_conversion() {
        let mut df = AHashMap::new();
        df.insert(
            WEAPON_KEYCHAIN_ID,
            PropColumn {
                data: Some(VarVec::U32Vec(vec![vec![
                    8,
                    0b000_1111,
                    19.084707f32.to_bits(),
                    0.53239834f32.to_bits(),
                    3.5288072f32.to_bits(),
                    63_941,
                    0,
                    0,
                    0,
                ]])),
                num_nones: 0,
            },
        );

        let keychain = keychain_observation(&df, 0).expect("keychain");
        assert_eq!(keychain.keychain_id, 8);
        assert_eq!(keychain.offset_x, Some(19.084707));
        assert_eq!(keychain.offset_y, Some(0.53239834));
        assert_eq!(keychain.offset_z, Some(3.5288072));
        assert_eq!(keychain.seed, Some(63_941));
        assert_eq!(keychain.highlight, None);
    }

    // ProcessingConfig no longer carries a target_steamid: the processor handles every
    // tracked player in one pass (process_demo_output_multi_player), so a single target
    // is meaningless. The constructor still accepts and ignores the argument.
    #[test]
    fn test_processing_config_creation() {
        let config = ProcessingConfig::new(12345)
            .with_debug(true)
            .with_data_offset(2);

        assert_eq!(config.debug_output, true);
        assert_eq!(config.data_offset, 2);
    }

    #[test]
    fn cosmetic_reuse_preserves_name_and_signed_zero_changes() {
        let mut cache = DataCache::new();
        cache.name_to_id.insert("m_szCustomName".into(), 42);
        let column = |data| PropColumn {
            data: Some(data),
            num_nones: 0,
        };
        let df = AHashMap::from([
            (WEAPON_SKIN_ID, column(VarVec::U32(vec![Some(12); 4]))),
            (
                WEAPON_FLOAT,
                column(VarVec::F32(vec![
                    Some(0.0),
                    Some(0.0),
                    Some(-0.0),
                    Some(-0.0),
                ])),
            ),
            (
                42,
                column(VarVec::String(vec![
                    Some("A".into()),
                    Some("A".into()),
                    Some("A".into()),
                    None,
                ])),
            ),
        ]);
        let cols = FrameColumns::new(&df, &cache);
        let mut scratch = Vec::new();
        let mut at = |index, previous| {
            cols.weapon_cosmetic(&df, index, previous, &mut scratch)
                .unwrap()
        };
        let first = at(0, None);
        let same = at(1, Some(&first));
        let changed = at(2, Some(&same));
        let unnamed = at(3, Some(&changed));
        assert!(std::sync::Arc::ptr_eq(&first, &same));
        assert_eq!(changed.wear.unwrap().to_bits(), (-0.0_f32).to_bits());
        assert_eq!(changed.custom_name.as_deref(), Some("A"));
        assert_eq!(unnamed.custom_name, None);
    }

    #[test]
    fn test_processor_creation() {
        let config = ProcessingConfig::new(12345);
        let processor = TickDataProcessor::new(config);

        assert_eq!(processor.config.debug_output, false);
        assert_eq!(processor.config.data_offset, 0);
    }
}
