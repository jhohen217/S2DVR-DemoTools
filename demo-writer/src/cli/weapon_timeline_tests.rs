use super::*;

#[test]
fn full_handle_uses_all_fourteen_entity_bits() {
    let handle = (975 << 14) | 0x801;
    assert_eq!(weapon_entity_index(handle), 0x801);
    assert_eq!(weapon_entity_index(15_974_487), 87);
}

#[test]
fn lifecycle_reuse_cannot_prove_a_stale_weapon_handle() {
    let old = (975 << 14) | 87;
    let new = (976 << 14) | 87;
    let history = [
        (1, Some((old, "CWeaponM4A1".to_owned()))),
        (5, None),
        (6, Some((new, "CWeaponAK47".to_owned()))),
    ];
    assert_eq!(
        weapon_handle_state(Some(&history), 4, old),
        WeaponHandleState::Current {
            created: 1,
            class: "CWeaponM4A1"
        }
    );
    assert_eq!(
        weapon_handle_state(Some(&history), 5, old),
        WeaponHandleState::NotCurrent
    );
    assert_eq!(
        weapon_handle_state(Some(&history), 7, old),
        WeaponHandleState::NotCurrent
    );
    assert_eq!(
        weapon_handle_state(Some(&history), 7, new),
        WeaponHandleState::Current {
            created: 6,
            class: "CWeaponAK47"
        }
    );
}

#[test]
fn same_tick_reuse_is_ambiguous_but_repeated_checkpoint_is_not() {
    let old = (975 << 14) | 87;
    let new = (976 << 14) | 87;
    let history = [
        (1, Some((old, "CWeaponM4A1".to_owned()))),
        (1, Some((old, "CWeaponM4A1".to_owned()))),
        (6, None),
        (6, Some((new, "CWeaponAK47".to_owned()))),
    ];
    assert_eq!(
        weapon_handle_state(Some(&history), 1, old),
        WeaponHandleState::Current {
            created: 1,
            class: "CWeaponM4A1"
        }
    );
    assert_eq!(
        weapon_handle_state(Some(&history), 6, old),
        WeaponHandleState::NotCurrent
    );
    assert_eq!(
        weapon_handle_state(Some(&history), 6, new),
        WeaponHandleState::NotCurrent
    );
    assert_eq!(
        weapon_handle_state(Some(&history), 7, new),
        WeaponHandleState::Current {
            created: 6,
            class: "CWeaponAK47"
        }
    );
}

#[test]
fn checkpoint_create_does_not_reset_weapon_metadata_lifetime() {
    let handle = (975 << 14) | 87;
    let history = [
        (1, Some((handle, "CWeaponM4A1".to_owned()))),
        (100, Some((handle, "CWeaponM4A1".to_owned()))),
    ];
    assert_eq!(
        weapon_handle_state(Some(&history), 101, handle),
        WeaponHandleState::Current {
            created: 1,
            class: "CWeaponM4A1"
        }
    );
}
