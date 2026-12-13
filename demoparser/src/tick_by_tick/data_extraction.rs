//! Data extraction utilities for CS2 demo parsing
//!
//! This module provides helper functions to extract various data types
//! from the CS2 demo parser's dataframe structures.

use super::weapon_mapper::get_weapon_id_with_fallback;
use ahash::AHashMap;
use parser::first_pass::prop_controller::*;
use parser::second_pass::variants::{PropColumn, VarVec};

/// A column borrowed for the duration of one player pass. Absent columns
/// and missing cells stay distinct from observed zeroes.
#[derive(Clone, Copy)]
pub(super) struct Column<'a>(pub Option<&'a VarVec>);

impl<'a> Column<'a> {
    pub fn by_id(df: &'a AHashMap<u32, PropColumn>, id: u32) -> Self {
        Self(df.get(&id).and_then(|col| col.data.as_ref()))
    }

    pub fn named(
        df: &'a AHashMap<u32, PropColumn>,
        ids: &AHashMap<String, u32>,
        name: &str,
    ) -> Self {
        ids.get(name).map_or(Self(None), |&id| Self::by_id(df, id))
    }

    pub fn unsigned(self, i: usize) -> Option<u32> {
        match self.0? {
            VarVec::U32(v) => *v.get(i)?,
            VarVec::I32(v) => (*v.get(i)?).and_then(|n| n.try_into().ok()),
            VarVec::F32(v) => v.get(i)?.map(|n| n as u32),
            _ => None,
        }
    }

    pub fn float(self, i: usize) -> Option<f32> {
        match self.0? {
            VarVec::F32(v) => *v.get(i)?,
            VarVec::I32(v) => v.get(i)?.map(|n| n as f32),
            VarVec::U32(v) => v.get(i)?.map(|n| n as f32),
            _ => None,
        }
    }

    pub fn text(self, i: usize) -> Option<&'a str> {
        let VarVec::String(v) = self.0? else {
            return None;
        };
        v.get(i)?.as_deref()
    }

    pub fn boolean(self, i: usize) -> Option<bool> {
        let VarVec::Bool(v) = self.0? else {
            return None;
        };
        *v.get(i)?
    }

    pub fn flag(self, i: usize) -> u32 {
        let value = match self.0 {
            Some(VarVec::I32(v)) => v.get(i).copied().flatten().map(|n| n > 0),
            Some(VarVec::U32(v)) => v.get(i).copied().flatten().map(|n| n > 0),
            _ => self.boolean(i),
        };
        u32::from(value.unwrap_or(false))
    }

    pub fn signed(self, i: usize) -> Option<i32> {
        let VarVec::I32(v) = self.0? else { return None };
        *v.get(i)?
    }
}

pub fn get_xyz_value(df: &AHashMap<u32, PropColumn>, id: &u32, i: usize) -> Option<[f32; 3]> {
    let VarVec::XYZVec(v) = Column::by_id(df, *id).0? else {
        return None;
    };
    *v.get(i)?
}

pub fn get_i32_value(df: &AHashMap<u32, PropColumn>, id: &u32, i: usize) -> Option<i32> {
    Column::by_id(df, *id).signed(i)
}

pub fn get_u32_value(df: &AHashMap<u32, PropColumn>, id: &u32, i: usize) -> Option<u32> {
    Column::by_id(df, *id).unsigned(i)
}

pub fn get_f32_value(df: &AHashMap<u32, PropColumn>, id: &u32, i: usize) -> Option<f32> {
    Column::by_id(df, *id).float(i)
}

pub fn get_bool_as_u32(df: &AHashMap<u32, PropColumn>, id: &u32, i: usize) -> u32 {
    Column::by_id(df, *id).flag(i)
}

pub fn get_string_value(df: &AHashMap<u32, PropColumn>, id: &u32, i: usize) -> Option<String> {
    Column::by_id(df, *id).text(i).map(str::to_owned)
}

pub(super) struct WeaponColumns<'a> {
    ids: [Column<'a>; 3],
    name: Column<'a>,
}

impl<'a> WeaponColumns<'a> {
    pub fn new(df: &'a AHashMap<u32, PropColumn>, names: &AHashMap<String, u32>) -> Self {
        let ids = [
            "unItemDefIdx",
            "CCSPlayerController.CCSPlayerController_InventoryServices.ServerAuthoritativeWeaponSlot_t.unItemDefIdx",
            "m_iItemDefinitionIndex",
        ].map(|key| Column::named(df, names, key));
        Self {
            ids,
            name: Column::by_id(df, WEAPON_NAME_ID),
        }
    }

    pub fn at(&self, index: usize) -> String {
        let id = self
            .ids
            .iter()
            .find_map(|col| col.unsigned(index).filter(|&id| id > 0));
        get_weapon_id_with_fallback(id, self.name.text(index)).to_string()
    }
}

pub fn extract_weapon_id(
    df: &AHashMap<u32, PropColumn>,
    names: &AHashMap<String, u32>,
    index: usize,
    _debug: bool,
) -> String {
    WeaponColumns::new(df, names).at(index)
}

pub fn calculate_mouse_velocity(
    df: &AHashMap<u32, PropColumn>,
    id: &u32,
    i: usize,
    yaw: f32,
) -> f32 {
    mouse_velocity(Column::by_id(df, *id), i, yaw)
}

pub(super) fn mouse_velocity(yaws: Column<'_>, i: usize, yaw: f32) -> f32 {
    if i == 0 {
        return 0.0;
    }
    let delta = yaw - yaws.float(i - 1).unwrap_or_default();
    if delta > 180.0 {
        (delta - 360.0).abs()
    } else if delta < -180.0 {
        (delta + 360.0).abs()
    } else {
        delta.abs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tick_by_tick::weapon_mapper::weapon_ids;

    fn column(data: VarVec) -> PropColumn {
        PropColumn {
            data: Some(data),
            num_nones: 0,
        }
    }

    #[test]
    fn weapon_id_never_treats_the_pawn_glove_definition_as_the_active_weapon() {
        let pawn_glove_item_id = 1;
        let active_weapon_item_id = 2;
        let mut name_to_id = AHashMap::new();
        name_to_id.insert(
            "CCSPlayerPawn.m_iItemDefinitionIndex".to_string(),
            pawn_glove_item_id,
        );
        name_to_id.insert("m_iItemDefinitionIndex".to_string(), active_weapon_item_id);

        let mut df = AHashMap::new();
        df.insert(pawn_glove_item_id, column(VarVec::U32(vec![Some(5030)])));
        df.insert(
            active_weapon_item_id,
            column(VarVec::U32(vec![Some(weapon_ids::MP9)])),
        );
        df.insert(
            WEAPON_NAME_ID,
            column(VarVec::String(vec![Some("MP9".to_string())])),
        );

        assert_eq!(extract_weapon_id(&df, &name_to_id, 0, false), "34");
    }
}
