pub use parser::second_pass::usercmd_delta::decode_recorded_usercmd;

#[cfg(test)] mod tests {
    use super::*;
    use csgoproto::CsgoUserCmdPb;
    use prost::Message;
    #[test] fn ordered_lifecycle_command_golden_full_and_delta_bytes() {
        let full=[0x48,0x00]; let delta=[0x48,0x01];
        let decoded=decode_recorded_usercmd(None,Some(&full),None).unwrap();
        assert_eq!(decoded.left_hand_desired,Some(false));
        let changed=decode_recorded_usercmd(Some(&decoded),None,Some(&delta)).unwrap();
        assert_eq!(changed.left_hand_desired,Some(true));assert_eq!(changed.encode_to_vec(),delta);
        assert_eq!(decoded.left_hand_desired,Some(false));
    }
    #[test] fn ordered_lifecycle_command_golden_missing_and_malformed_preserve_baseline() {
        let baseline=CsgoUserCmdPb{left_hand_desired:Some(true),..Default::default()};
        let before=baseline.encode_to_vec();
        assert!(decode_recorded_usercmd(None,None,Some(&[0x48,0x01])).is_none());
        assert!(decode_recorded_usercmd(Some(&baseline),Some(&[0xff]),None).is_none());
        assert!(decode_recorded_usercmd(Some(&baseline),None,Some(&[0xff])).is_none());
        assert!(decode_recorded_usercmd(Some(&baseline),None,None).is_none());
        assert_eq!(before,baseline.encode_to_vec());
    }
}
