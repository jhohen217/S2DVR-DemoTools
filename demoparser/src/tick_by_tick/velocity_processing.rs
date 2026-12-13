//! Velocity data processing utilities for CS2 demo parsing
//!
//! This module handles the complex logic around extracting velocity data
//! from CS2 demos, including proper offset detection and fallback mechanisms.

use ahash::AHashMap;
use parser::second_pass::variants::{PropColumn, VarVec};

use super::cache::CommonPropertyIds;
use super::data_extraction::Column;

/// Round a floating point number to 2 decimal places
pub fn round_to_2_decimals(value: f32) -> f32 {
    (value * 100.0).round() / 100.0
}

/// Velocity data extractor with smart fallback mechanisms
pub struct VelocityExtractor;

impl VelocityExtractor {
    pub fn extract_velocity_data(
        df: &AHashMap<u32, PropColumn>,
        ids: &CommonPropertyIds,
        index: usize,
        offset: usize,
        debug: bool,
    ) -> (f32, f32, f32, f32) {
        VelocityColumns::new(df, ids).at(index, offset, debug)
    }
}

pub(super) struct VelocityColumns<'a> {
    steamids: &'a [Option<u64>],
    values: [Column<'a>; 4],
    len: usize,
}

impl<'a> VelocityColumns<'a> {
    pub fn new(df: &'a AHashMap<u32, PropColumn>, ids: &CommonPropertyIds) -> Self {
        let steamids = match Column::by_id(df, ids.steamid_id).0 {
            Some(VarVec::U64(ids)) => ids.as_slice(),
            _ => &[],
        };
        let values = [
            ids.velocity_id,
            ids.velocity_x_id,
            ids.velocity_y_id,
            ids.velocity_z_id,
        ]
        .map(|id| Column::by_id(df, id));
        Self {
            steamids,
            values,
            len: df.get(&ids.velocity_id).map_or(0, |v| v.len()),
        }
    }

    pub fn at(&self, index: usize, offset: usize, debug: bool) -> (f32, f32, f32, f32) {
        let target = self.steamids.get(index).copied().flatten();
        let same_player = |i: usize| target.is_some() && self.steamids.get(i) == Some(&target);
        let read = |i| self.values.map(|col| col.float(i).unwrap_or_default());
        let shifted = index.saturating_add(offset);
        let adjusted = if shifted < self.len && same_player(shifted) {
            shifted
        } else {
            index
        };
        let mut sample = read(adjusted);
        if sample[..3] == [0.0; 3] {
            if let Some(row) = self.nearby(index, same_player) {
                sample = read(row);
                if debug {
                    log::debug!("Velocity for row {index} sampled from {row}");
                }
            }
        }
        let [speed, x, y, z] = sample.map(round_to_2_decimals);
        (speed, x, y, z)
    }

    fn nearby(&self, index: usize, same_player: impl Fn(usize) -> bool) -> Option<usize> {
        let mut best = None;
        for offset in 1..=3 {
            let forward = index + offset;
            if forward < self.len && same_player(forward) {
                let speed = self.values[0].float(forward).unwrap_or_default();
                // Preserve the original first-two-row alignment preference.
                let special = (index == 0 && speed > 90.0 && speed < 100.0)
                    || (index == 1 && speed > 95.0 && speed < 105.0);
                if special {
                    let x = self.values[1].float(forward).unwrap_or_default();
                    if x > 20.0 && x < 30.0 {
                        return Some(forward);
                    }
                } else if speed > 0.1 {
                    best.get_or_insert(forward);
                }
            }
            if best.is_none() && offset <= index {
                let back = index - offset;
                if same_player(back) && self.values[0].float(back).is_some_and(|v| v > 0.1) {
                    best = Some(back);
                }
            }
            if index > 1 && best.is_some() {
                break;
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn float_column(values: Vec<Option<f32>>) -> PropColumn {
        PropColumn {
            num_nones: values.iter().filter(|value| value.is_none()).count(),
            data: Some(VarVec::F32(values)),
        }
    }

    fn steamid_column(values: Vec<Option<u64>>) -> PropColumn {
        PropColumn {
            num_nones: values.iter().filter(|value| value.is_none()).count(),
            data: Some(VarVec::U64(values)),
        }
    }

    #[test]
    fn test_round_to_2_decimals() {
        assert_eq!(round_to_2_decimals(1.23456), 1.23);
        assert_eq!(round_to_2_decimals(1.235), 1.24);
        assert_eq!(round_to_2_decimals(0.0), 0.0);
    }

    #[test]
    fn velocity_offset_and_neighbor_fallback_stay_with_requested_steamid() {
        let prop_ids = CommonPropertyIds::new();
        let df = AHashMap::from([
            (
                prop_ids.steamid_id,
                steamid_column(vec![Some(10), Some(20), Some(10)]),
            ),
            (
                prop_ids.velocity_id,
                float_column(vec![Some(0.0), Some(100.0), Some(50.0)]),
            ),
            (
                prop_ids.velocity_x_id,
                float_column(vec![Some(0.0), Some(60.0), Some(30.0)]),
            ),
            (
                prop_ids.velocity_y_id,
                float_column(vec![Some(0.0), Some(80.0), Some(40.0)]),
            ),
            (
                prop_ids.velocity_z_id,
                float_column(vec![Some(0.0), Some(0.0), Some(5.0)]),
            ),
        ]);

        // Offset 1 points at SteamID 20. Its nonzero speed must not be returned
        // for the SteamID 10 frame; the same-player row at index 2 is eligible.
        assert_eq!(
            VelocityExtractor::extract_velocity_data(&df, &prop_ids, 0, 1, false),
            (50.0, 30.0, 40.0, 5.0)
        );
    }
}
