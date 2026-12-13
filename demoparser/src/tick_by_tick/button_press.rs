//! Button parsing logic for CS2 demo files
//!
//! This module handles the extraction and interpretation of button presses
//! from CS2 demo data, including the button mask parsing and individual
//! button state extraction.

use ahash::AHashMap;
use parser::second_pass::variants::{PropColumn, VarVec};

/// The decoded state sampled for a row, without command-time or freshness authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonSource {
    MovementPrevious,
    UserCommandState1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonObservation {
    pub mask: u64,
    pub source: ButtonSource,
}

/// CS2 Button bit positions in the button mask
/// These correspond to the bit positions used in CS2's button encoding
/// Note: CS2 uses 64-bit button masks for some buttons like INSPECT
pub struct ButtonBits;

impl ButtonBits {
    pub const FIRE: u64 = 1; // Bit 0 (value 1)
    pub const FORWARD: u64 = 8; // Bit 3 (value 8)
    pub const BACK: u64 = 16; // Bit 4 (value 16)
    pub const LEFT: u64 = 512; // Bit 9 (value 512)
    pub const RIGHT: u64 = 1024; // Bit 10 (value 1024)
    pub const RIGHT_CLICK: u64 = 2048; // Bit 11 (value 2048)
    pub const JUMP: u64 = 2; // Bit 1 (value 2)
    pub const DUCK: u64 = 4; // Bit 2 (value 4)
    pub const RELOAD: u64 = 8192; // Bit 13 (value 8192)
    pub const USE: u64 = 32; // Bit 5 (value 32)
    pub const WALK: u64 = 256; // Bit 8 (value 256)
    pub const INSPECT: u64 = 34359738368; // Bit 35 (value 34359738368) - Corrected!
}

/// Individual button states extracted from the button mask
#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct ButtonStates {
    pub forward: u32,
    pub back: u32,
    pub left: u32,
    pub right: u32,
    pub fire: u32,
    pub right_click: u32,
    pub jump: u32,
    pub duck: u32,
    pub reload: u32,
    pub use_key: u32,
    pub walk: u32,
    pub inspect: u32,
}

/// Button parser for extracting button data from demo output
pub struct ButtonParser;

impl ButtonParser {
    /// Get the list of button-related property names to request during parsing
    pub fn get_button_property_names() -> Vec<String> {
        vec![
            // Primary button mask source
            "CCSPlayerPawn.CCSPlayer_MovementServices.m_nButtonDownMaskPrev".to_string(),
            // Fallback button sources
            "CCSPlayer_MovementServices.m_nButtonDownMaskPrev".to_string(),
            "m_nButtonDownMaskPrev".to_string(),
            "usercmd_buttonstate_1".to_string(),
            "usercmd_buttonstate_2".to_string(),
            "usercmd_buttonstate_3".to_string(),
        ]
    }

    /// Extract the button mask from the dataframe for a given index
    pub fn find_button_mask(
        df: &AHashMap<u32, PropColumn>,
        ids: &AHashMap<String, u32>,
        index: usize,
        _debug: bool,
    ) -> Option<ButtonObservation> {
        ButtonColumns::new(df, ids).at(index)
    }

    pub fn extract_button_states(button_mask: u64) -> ButtonStates {
        ButtonStates {
            forward: if (button_mask & ButtonBits::FORWARD) != 0 {
                1
            } else {
                0
            },
            back: if (button_mask & ButtonBits::BACK) != 0 {
                1
            } else {
                0
            },
            left: if (button_mask & ButtonBits::LEFT) != 0 {
                1
            } else {
                0
            },
            right: if (button_mask & ButtonBits::RIGHT) != 0 {
                1
            } else {
                0
            },
            fire: if (button_mask & ButtonBits::FIRE) != 0 {
                1
            } else {
                0
            },
            right_click: if (button_mask & ButtonBits::RIGHT_CLICK) != 0 {
                1
            } else {
                0
            },
            jump: if (button_mask & ButtonBits::JUMP) != 0 {
                1
            } else {
                0
            },
            duck: if (button_mask & ButtonBits::DUCK) != 0 {
                1
            } else {
                0
            },
            reload: if (button_mask & ButtonBits::RELOAD) != 0 {
                1
            } else {
                0
            },
            use_key: if (button_mask & ButtonBits::USE) != 0 {
                1
            } else {
                0
            },
            walk: if (button_mask & ButtonBits::WALK) != 0 {
                1
            } else {
                0
            },
            inspect: if (button_mask & ButtonBits::INSPECT) != 0 {
                1
            } else {
                0
            },
        }
    }

    pub fn debug_print_buttons(mask: u64, states: &ButtonStates) {
        log::debug!("Buttons {mask:#018x}: {states:?}");
    }
}

use super::data_extraction::Column;

pub(super) struct ButtonColumns<'a>([Column<'a>; 4]);

impl<'a> ButtonColumns<'a> {
    pub fn new(df: &'a AHashMap<u32, PropColumn>, ids: &AHashMap<String, u32>) -> Self {
        Self(
            [
                "CCSPlayer_MovementServices.m_nButtonDownMaskPrev",
                "CCSPlayerPawn.CCSPlayer_MovementServices.m_nButtonDownMaskPrev",
                "m_nButtonDownMaskPrev",
                "usercmd_buttonstate_1",
            ]
            .map(|key| Column::named(df, ids, key)),
        )
    }

    pub fn at(&self, i: usize) -> Option<ButtonObservation> {
        self.0.iter().enumerate().find_map(|(n, col)| {
            let mask = match col.0? {
                VarVec::U64(v) => (*v.get(i)?)?,
                VarVec::U32(v) => u64::from((*v.get(i)?)?),
                VarVec::I32(v) => u64::try_from((*v.get(i)?)?).ok()?,
                _ => return None,
            };
            let source = if n == 3 {
                ButtonSource::UserCommandState1
            } else {
                ButtonSource::MovementPrevious
            };
            Some(ButtonObservation { mask, source })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(
        primary: Option<VarVec>,
        fallback: Option<VarVec>,
        index: usize,
    ) -> Option<ButtonObservation> {
        let df = AHashMap::from([
            (
                1,
                PropColumn {
                    data: primary,
                    num_nones: 0,
                },
            ),
            (
                2,
                PropColumn {
                    data: fallback,
                    num_nones: 0,
                },
            ),
        ]);
        let names = AHashMap::from([
            ("m_nButtonDownMaskPrev".into(), 1),
            ("usercmd_buttonstate_1".into(), 2),
        ]);
        ButtonParser::find_button_mask(&df, &names, index, false)
    }

    #[test]
    fn input_observation_zero_wins_over_positive_fallback() {
        assert_eq!(
            find(
                Some(VarVec::U64(vec![Some(0)])),
                Some(VarVec::U64(vec![Some(1)])),
                0
            ),
            Some(ButtonObservation {
                mask: 0,
                source: ButtonSource::MovementPrevious
            })
        );
        assert_eq!(
            find(
                Some(VarVec::U64(vec![None])),
                Some(VarVec::U64(vec![Some(0)])),
                0
            ),
            Some(ButtonObservation {
                mask: 0,
                source: ButtonSource::UserCommandState1
            })
        );
    }

    #[test]
    fn input_observation_missing_invalid_and_out_of_range_are_unknown() {
        assert_eq!(find(None, None, 0), None);
        assert_eq!(find(Some(VarVec::U64(vec![Some(1)])), None, 1), None);
        assert_eq!(find(Some(VarVec::I32(vec![Some(-1)])), None, 0), None);
        for value in [0.0, 1.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(find(Some(VarVec::F32(vec![Some(value)])), None, 0), None);
        }
        assert_eq!(
            ButtonParser::find_button_mask(&AHashMap::new(), &AHashMap::new(), 0, false),
            None
        );
        assert_eq!(
            find(Some(VarVec::U64(vec![Some(1 << 35)])), None, 0)
                .unwrap()
                .mask,
            1 << 35
        );
    }

    #[test]
    fn test_button_extraction() {
        // Test with a known button mask
        let button_mask = 8 | 512 | 1 | 2048; // FORWARD + LEFT + FIRE + RIGHT CLICK
        let states = ButtonParser::extract_button_states(button_mask);

        assert_eq!(states.forward, 1);
        assert_eq!(states.left, 1);
        assert_eq!(states.fire, 1);
        assert_eq!(states.right_click, 1);
        assert_eq!(states.back, 0);
        assert_eq!(states.right, 0);
    }

    #[test]
    fn test_empty_button_mask() {
        let button_mask = 0;
        let states = ButtonParser::extract_button_states(button_mask);

        assert_eq!(states.forward, 0);
        assert_eq!(states.back, 0);
        assert_eq!(states.left, 0);
        assert_eq!(states.right, 0);
        assert_eq!(states.fire, 0);
        assert_eq!(states.right_click, 0);
    }
}
