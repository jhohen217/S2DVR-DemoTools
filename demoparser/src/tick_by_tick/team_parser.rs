//! Team parsing utilities for CS2 demo parsing
//!
//! This module provides functions to extract team information from CS2 demos,
//! handling the robust extraction of team data using multiple property fallbacks.

use ahash::AHashMap;
use log::debug;
use parser::second_pass::variants::{PropColumn, VarVec};
use std::collections::HashMap;

/// Extract a u64 value from VarVec at the specified index
fn get_u64_from_varvec(data: &Option<VarVec>, index: usize) -> Option<u64> {
    if let Some(VarVec::U64(vec)) = data {
        if let Some(Some(value)) = vec.get(index) {
            return Some(*value);
        }
    }
    None
}

/// Extract an i32 value from VarVec at the specified index
fn get_i32_from_varvec(data: &Option<VarVec>, index: usize) -> Option<i32> {
    if let Some(VarVec::I32(vec)) = data {
        if let Some(Some(value)) = vec.get(index) {
            return Some(*value);
        }
    }
    None
}

/// Extract a u32 value from VarVec at the specified index
fn get_u32_from_varvec(data: &Option<VarVec>, index: usize) -> Option<u32> {
    if let Some(VarVec::U32(vec)) = data {
        if let Some(Some(value)) = vec.get(index) {
            return Some(*value);
        }
    }
    None
}

/// Get data length from a VarVec
fn get_data_length(data: &Option<VarVec>) -> usize {
    match data {
        Some(VarVec::U64(vec)) => vec.len(),
        Some(VarVec::I32(vec)) => vec.len(),
        Some(VarVec::U32(vec)) => vec.len(),
        Some(VarVec::String(vec)) => vec.len(),
        Some(VarVec::F32(vec)) => vec.len(),
        Some(VarVec::Bool(vec)) => vec.len(),
        Some(VarVec::StringVec(vec)) => vec.len(),
        Some(VarVec::Binary(vec)) => vec.len(),
        Some(VarVec::U64Vec(vec)) => vec.len(),
        Some(VarVec::U32Vec(vec)) => vec.len(),
        Some(VarVec::XYVec(vec)) => vec.len(),
        Some(VarVec::XYZVec(vec)) => vec.len(),
        Some(VarVec::Stickers(vec)) => vec.len(),
        Some(VarVec::InputHistory(vec)) => vec.len(),
        Some(VarVec::UserCmdSubtickMoves(vec)) => vec.len(),
        Some(VarVec::List(vec)) => vec.len(),
        Some(VarVec::Bytes(vec)) => vec.len(),
        Some(VarVec::StrDict(d)) => d.codes.len(),
        None => 0,
    }
}

/// Convert team number to team name
pub fn team_number_to_name(team_num: i32) -> String {
    match team_num {
        2 => "T".to_string(),
        3 => "CT".to_string(),
        _ => format!("Team{}", team_num),
    }
}

/// Read the live side recorded for one dataframe row.
///
/// A match-level lookup is incorrect after halftime: the same SteamID is expected
/// to have two valid values during one demo. Callers should retain the last live
/// value for a player only when this particular row is sparse.
pub fn team_at_row(
    df: &AHashMap<u32, PropColumn>,
    names: &AHashMap<String, u32>,
    index: usize,
) -> Option<String> {
    TeamColumns::new(df, names)
        .at(index)
        .map(|side| side.as_str().to_owned())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub enum Side {
    T,
    CT,
    #[default]
    Unknown,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::T => "T",
            Self::CT => "CT",
            Self::Unknown => "Unknown",
        }
    }
}

pub(super) struct TeamColumns<'a>([super::data_extraction::Column<'a>; 6]);

impl<'a> TeamColumns<'a> {
    pub fn new(df: &'a AHashMap<u32, PropColumn>, names: &AHashMap<String, u32>) -> Self {
        Self(
            [
                "CCSPlayerPawn.m_iTeamNum",
                "CCSPlayerController.m_iTeamNum",
                "team_num",
                "m_iTeamNum",
                "team_number",
                "team",
            ]
            .map(|key| super::data_extraction::Column::named(df, names, key)),
        )
    }

    pub fn at(&self, index: usize) -> Option<Side> {
        self.0.iter().find_map(|col| {
            let team = match col.0? {
                VarVec::I32(v) => (*v.get(index)?)?,
                VarVec::U32(v) => (*v.get(index)?)? as i32,
                _ => return None,
            };
            match team {
                2 => Some(Side::T),
                3 => Some(Side::CT),
                _ => None,
            }
        })
    }
}

pub fn build_team_lookup_map(
    df: &AHashMap<u32, PropColumn>,
    prop_controller: &parser::first_pass::prop_controller::PropController,
) -> HashMap<u64, String> {
    let mut team_map = HashMap::new();

    // Find property IDs for steamid and team data
    let mut steamid_prop_id = None;
    let mut team_prop_id = None;

    for (prop_id, column) in df {
        if let Some(prop_name) = prop_controller.id_to_name.get(prop_id) {
            match prop_name.as_str() {
                "CCSPlayerController.m_steamID" => {
                    steamid_prop_id = Some(*prop_id);
                    debug!(
                        "Found mapped steamid property for team lookup: {}",
                        prop_name
                    );
                }
                "steamid" => {
                    if steamid_prop_id.is_none() {
                        steamid_prop_id = Some(*prop_id);
                        debug!("Found explicit steamid property for team lookup");
                    }
                }
                "CCSPlayerController.m_iTeamNum" | "CCSPlayerPawn.m_iTeamNum" => {
                    team_prop_id = Some(*prop_id);
                    debug!(
                        "Found tick-specific team property for lookup: {}",
                        prop_name
                    );
                }
                "m_iTeamNum" | "team_number" | "team" => {
                    if team_prop_id.is_none() {
                        team_prop_id = Some(*prop_id);
                    }
                }
                _ => {
                    // Check for unknown properties that might contain steamid data
                    if prop_name == "Unknown" && steamid_prop_id.is_none() {
                        if let Some(VarVec::U64(vec)) = &column.data {
                            if let Some(Some(first_val)) = vec.first() {
                                if *first_val > 76500000000000000 {
                                    steamid_prop_id = Some(*prop_id);
                                    debug!(
                                        "Found steamid data in unknown property for lookup: {}",
                                        prop_id
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Build the lookup map if we have the required properties
    if let (Some(steamid_id), Some(team_id)) = (steamid_prop_id, team_prop_id) {
        let steamid_column = &df[&steamid_id];
        let team_column = &df[&team_id];

        let steamid_len = get_data_length(&steamid_column.data);
        let team_len = get_data_length(&team_column.data);
        let data_len = steamid_len.min(team_len);

        debug!("Building team lookup map from {} data points", data_len);

        for i in 0..data_len {
            if let Some(steamid) = get_u64_from_varvec(&steamid_column.data, i) {
                // Skip if we already have this steamid (avoid duplicates)
                if team_map.contains_key(&steamid) {
                    continue;
                }

                let team_name = if let Some(team_num) = get_i32_from_varvec(&team_column.data, i) {
                    team_number_to_name(team_num)
                } else if let Some(team_num) = get_u32_from_varvec(&team_column.data, i) {
                    team_number_to_name(team_num as i32)
                } else {
                    "Unknown".to_string()
                };

                team_map.insert(steamid, team_name);
            }
        }

        debug!("Built team lookup map with {} entries", team_map.len());
    } else {
        debug!("Could not build team lookup map - missing required properties");
    }

    team_map
}

/// Get the list of team-related properties that should be requested during parsing
pub fn get_team_properties() -> Vec<String> {
    vec![
        // Team information properties from the working parser
        "CCSPlayerController.m_iTeamNum".to_string(),
        "CCSPlayerPawn.m_iTeamNum".to_string(),
        "m_iTeamNum".to_string(),
        "team_number".to_string(),
        "team".to_string(),
        // Player identification properties
        "CCSPlayerController.m_steamID".to_string(),
        "player_name".to_string(),
        "CCSPlayerController.m_iszPlayerName".to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_side_from_the_current_dataframe_row() {
        let mut df = AHashMap::new();
        df.insert(
            42,
            PropColumn {
                data: Some(VarVec::I32(vec![Some(2), Some(3)])),
                num_nones: 0,
            },
        );
        let mut names = AHashMap::new();
        names.insert("CCSPlayerPawn.m_iTeamNum".to_string(), 42);

        assert_eq!(team_at_row(&df, &names, 0).as_deref(), Some("T"));
        assert_eq!(team_at_row(&df, &names, 1).as_deref(), Some("CT"));
    }
}
