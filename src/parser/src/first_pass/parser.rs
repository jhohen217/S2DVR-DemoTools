use crate::first_pass::parser_settings::FirstPassParser;
use crate::first_pass::parser_settings::ParserInputs;
use crate::first_pass::prop_controller::PropController;
use crate::first_pass::read_bits::read_varint;
use crate::first_pass::read_bits::Bitreader;
use crate::first_pass::read_bits::DemoParserError;
use crate::first_pass::sendtables::Serializer;
use crate::first_pass::stringtables::parse_userinfo;
use crate::first_pass::stringtables::StringTable;
use crate::first_pass::stringtables::UserInfo;
use crate::maps::demo_cmd_type_from_int;

use crate::second_pass::decoder::QfMapper;
use crate::second_pass::other_netmessages::Class;
use ahash::AHashMap;
use ahash::AHashSet;
use csgoproto::csvc_msg_game_event_list::DescriptorT;
use csgoproto::message_type::NetMessageType::{self, *};
use csgoproto::CDemoClassInfo;
use csgoproto::CDemoFileHeader;
use csgoproto::CDemoFullPacket;
use csgoproto::CDemoPacket;
use csgoproto::CDemoSendTables;
use csgoproto::CDemoStringTables;
use csgoproto::CsvcMsgGameEventList;
use csgoproto::EDemoCommands;
use prost::Message;
use snap::raw::decompress_len;
use snap::raw::Decoder as SnapDecoder;
use std::collections::BTreeMap;
use std::sync::Arc;

pub const HEADER_ENDS_AT_BYTE: usize = 16;

fn header_end(bytes: &[u8]) -> Result<usize, DemoParserError> {
    if bytes.len() < HEADER_ENDS_AT_BYTE {
        return Err(DemoParserError::OutOfBytesError);
    }
    match &bytes[..8] {
        b"PBDEMS2\0" => Ok(HEADER_ENDS_AT_BYTE),
        b"HL2DEMO\0" => Err(DemoParserError::Source1DemoError),
        _ => Err(DemoParserError::UnknownFile),
    }
}

#[test]
fn header_checks_length_and_raw_magic_before_parsing_frames() {
    let mut bytes = [0xff; HEADER_ENDS_AT_BYTE];
    assert!(matches!(header_end(&bytes), Err(DemoParserError::UnknownFile)));
    bytes[..8].copy_from_slice(b"HL2DEMO\0");
    assert!(matches!(header_end(&bytes), Err(DemoParserError::Source1DemoError)));
    bytes[..8].copy_from_slice(b"PBDEMS2\0");
    for n in 0..HEADER_ENDS_AT_BYTE {
        assert!(matches!(header_end(&bytes[..n]), Err(DemoParserError::OutOfBytesError)));
    }
    assert_eq!(header_end(&bytes).unwrap(), HEADER_ENDS_AT_BYTE);
}

pub struct ParserThreadInput<'a> {
    pub offset: usize,
    pub settings: &'a ParserInputs<'a>,
    pub baselines: AHashMap<u32, Vec<u8>>,
    pub prop_controller: &'a PropController,
    pub cls_by_id: &'a Vec<Class>,
    pub qfmap: &'a QfMapper,
    pub ge_list: &'a AHashMap<i32, DescriptorT>,
    pub parse_all_packets: bool,
    pub wanted_ticks: AHashSet<i32>,
    pub string_tables: Vec<StringTable>,
    pub stringtable_players: BTreeMap<u64, UserInfo>,
}

pub struct ClassInfoThreadResult {
    pub cls_by_id: AHashMap<u32, Class>,
    pub qf_mapper: QfMapper,
    pub prop_controller: PropController,
}
#[derive(Debug, Clone)]
pub struct FirstPassOutput<'a> {
    pub capture_animation_recipes: bool,
    pub fullpacket_offsets: Vec<usize>,
    pub settings: &'a ParserInputs<'a>,
    pub baselines: AHashMap<u32, Vec<u8>>,
    pub prop_controller: &'a PropController,
    pub cls_by_id: &'a Vec<Class>,
    pub qfmap: &'a QfMapper,
    pub ge_list: &'a AHashMap<i32, DescriptorT>,
    pub wanted_ticks: AHashSet<i32>,
    pub string_tables: Vec<StringTable>,
    pub anim_context_snapshots: Vec<super::anim_context::AnimContextSnapshot>,
    pub stringtable_players: BTreeMap<i32, UserInfo>,
    pub added_temp_props: Vec<String>,
    pub wanted_players: AHashSet<u64>,
    pub header: AHashMap<String, String>,
    pub order_by_steamid: bool,
    pub list_props: bool,
}
#[derive(Debug)]
pub struct Frame {
    pub tick: i32,
    pub size: usize,
    pub frame_starts_at: usize,
    pub is_compressed: bool,
    pub demo_cmd: EDemoCommands,
}

impl Frame {
    #[inline]
    pub(crate) fn read(bytes: &[u8], ptr: &mut usize) -> Result<Self, DemoParserError> {
        let frame_starts_at = *ptr;
        let cmd = read_varint(bytes, ptr)?;
        let tick = read_varint(bytes, ptr)? as i32;
        let size = read_varint(bytes, ptr)? as usize;
        let compressed = EDemoCommands::DemIsCompressed as u32;
        Ok(Self {
            frame_starts_at,
            tick,
            size,
            is_compressed: cmd & compressed != 0,
            demo_cmd: demo_cmd_type_from_int((cmd & !compressed) as i32)?,
        })
    }

    // Both animation record types are opaque to the parser. Tick transitions
    // still run, and the writer copies the original wire bytes independently.
    #[inline]
    pub(crate) fn is_animation(&self) -> bool {
        matches!(self.demo_cmd, EDemoCommands::DemAnimationData | EDemoCommands::DemAnimationHeader)
    }

    #[inline]
    pub(crate) fn payload<'b>(&self, bytes: &'b [u8], start: usize) -> Option<&'b [u8]> {
        bytes.get(start..start.checked_add(self.size)?)
    }

    #[inline]
    pub(crate) fn decode<'b>(&self, bytes: &'b [u8], buf: &'b mut Vec<u8>) -> Result<&'b [u8], DemoParserError> {
        if !self.is_compressed {
            return Ok(bytes);
        }
        FirstPassParser::resize_if_needed(buf, decompress_len(bytes))?;
        let len = SnapDecoder::new().decompress(bytes, buf)
            .map_err(|e| DemoParserError::DecompressionFailure(e.to_string()))?;
        Ok(&buf[..len])
    }
}

#[test]
fn frame_payload_can_end_at_eof_and_borrows_uncompressed_bytes() {
    let bytes = [7, 0xff, 0xff, 0xff, 0xff, 0x0f, 2, 11, 12];
    let mut ptr = 0;
    let frame = Frame::read(&bytes, &mut ptr).unwrap();
    assert_eq!(frame.tick, -1);
    assert_eq!(frame.demo_cmd, EDemoCommands::DemPacket);
    assert!(!frame.is_animation());
    let payload = frame.payload(&bytes, ptr).unwrap();
    assert_eq!(payload, &[11, 12]);
    assert_eq!(frame.decode(payload, &mut vec![]).unwrap().as_ptr(), payload.as_ptr());
    assert!(frame.payload(&bytes[..8], ptr).is_none());
    assert!(frame.payload(&bytes, usize::MAX).is_none());
}

#[test]
fn compressed_animation_frames_leave_next_packet_aligned() {
    let packed = snap::raw::Encoder::new().compress_vec(b"packet").unwrap();
    let mut bytes = vec![80, 1, 2, 0, 0, 81, 2, 1, 0, 71, 3, packed.len() as u8];
    bytes.extend(packed);
    let mut ptr = 0;
    for tick in 1..=2 {
        let frame = Frame::read(&bytes, &mut ptr).unwrap();
        assert!(frame.is_compressed && frame.is_animation());
        assert_eq!(frame.tick, tick);
        ptr += frame.size;
    }
    let packet = Frame::read(&bytes, &mut ptr).unwrap();
    assert!(!packet.is_animation());
    assert_eq!(packet.tick, 3);
    let payload = packet.payload(&bytes, ptr).unwrap();
    let mut buf = Vec::new();
    assert_eq!(packet.decode(payload, &mut buf).unwrap(), b"packet");
    assert!(packet.decode(&[0x80], &mut buf).is_err());
}

impl<'a> FirstPassParser<'a> {
    pub fn parse_header_only(&mut self, demo_bytes: &'a [u8]) -> Result<AHashMap<String, String>, DemoParserError> {
        self.ptr = header_end(demo_bytes)?;
        let frame = self.read_frame(demo_bytes)?;
        let bytes = frame.payload(demo_bytes, self.ptr).ok_or(DemoParserError::MalformedMessage)?;
        if frame.demo_cmd != EDemoCommands::DemFileHeader {
            return Err(DemoParserError::MalformedMessage);
        }
        self.parse_header(frame.decode(bytes, &mut Vec::new())?)?;
        Ok(self.header.clone())
    }
    pub fn parse_demo(&mut self, demo_bytes: &'a [u8], exit_early: bool) -> Result<FirstPassOutput<'_>, DemoParserError> {
        self.ptr = header_end(demo_bytes)?;
        let mut reuseable_buffer = vec![0_u8; 100_000];
        // Loop that goes trough the entire file
        loop {
            // Need at least a few bytes to read frame header (3 varints, minimum 1 byte each)
            if self.ptr + 3 > demo_bytes.len() {
                break;
            }
            if exit_early && self.cls_by_id.is_some() && !self.ge_list.is_empty() {
                self.anim_context.mark_unavailable(self.tick);
                break;
            }
            let frame = match self.read_frame(demo_bytes) {
                Ok(f) => f,
                Err(DemoParserError::OutOfBytesError) => break,
                Err(e) => return Err(e),
            };
            if frame.is_animation()
                || (frame.demo_cmd == EDemoCommands::DemPacket && !self.anim_context.is_enabled()) {
                self.ptr += frame.size;
                continue;
            }
            let bytes = match frame.payload(demo_bytes, self.ptr) {
                Some(b) => b,
                None => {
                    if matches!(frame.demo_cmd, EDemoCommands::DemPacket | EDemoCommands::DemSignonPacket
                        | EDemoCommands::DemFullPacket | EDemoCommands::DemStringTables) {
                        self.anim_context.mark_unavailable(frame.tick);
                    }
                    self.ptr += frame.size;
                    continue;
                }
            };
            let bytes = frame.decode(bytes, &mut reuseable_buffer)?;
            self.ptr += frame.size;
            if frame.demo_cmd == EDemoCommands::DemPacket {
                // The first pass normally skips packet entity work. The AG2 context
                // tracker still needs every string-table create/update/reset in order.
                self.capture_stringtable_messages(bytes);
                continue;
            }
            match frame.demo_cmd {
                EDemoCommands::DemSendTables => self.parse_sendtable_bytes(bytes)?,
                EDemoCommands::DemFileHeader => self.parse_header(bytes)?,
                EDemoCommands::DemClassInfo => self.parse_class_info(bytes)?,
                EDemoCommands::DemSignonPacket => self.parse_packet(bytes)?,
                EDemoCommands::DemFullPacket => self.parse_full_packet(bytes, &frame)?,
                EDemoCommands::DemStringTables => {
                    let tables = CDemoStringTables::decode(bytes).map_err(|_| DemoParserError::MalformedMessage)?;
                    self.apply_demo_stringtables(&tables);
                    let source_order = self.next_stringtable_order();
                    self.anim_context.overlay_checkpoint(&tables, frame.tick, source_order);
                }
                EDemoCommands::DemStop => break,
                _ => {}
            };
        }
        self.fallback_if_first_pass_missing_data()?;
        self.create_first_pass_output()
    }

    fn parse_sendtable_bytes(&mut self, bytes: &[u8]) -> Result<(), DemoParserError> {
        self.sendtable_message = match CDemoSendTables::decode(bytes) {
            Ok(m) => Some(m),
            Err(_e) => return Err(DemoParserError::MalformedMessage),
        };
        Ok(())
    }
    fn read_frame(&mut self, demo_bytes: &[u8]) -> Result<Frame, DemoParserError> {
        let frame = Frame::read(demo_bytes, &mut self.ptr)?;
        self.tick = frame.tick;
        Ok(frame)
    }

    pub fn resize_if_needed(buf: &mut Vec<u8>, needed_len: Result<usize, snap::Error>) -> Result<(), DemoParserError> {
        match needed_len {
            Ok(len) => {
                if buf.len() < len {
                    buf.resize(len, 0)
                }
            }
            Err(e) => return Err(DemoParserError::DecompressionFailure(e.to_string())),
        };
        Ok(())
    }
    pub fn parse_fallback_event_list(&mut self) -> Result<(), DemoParserError> {
        let bytes = match self.fallback_bytes {
            Some(b) => b,
            None => crate::first_pass::fallbackbytes::GAME_EVENT_LIST_FALLBACK_BYTES,
        };
        let event_list = match CsvcMsgGameEventList::decode(bytes) {
            Ok(list) => list,
            Err(_) => return Err(DemoParserError::MalformedMessage),
        };
        for event_desc in event_list.descriptors {
            self.ge_list.insert(event_desc.eventid(), event_desc);
        }
        Ok(())
    }
    pub fn create_first_pass_output(&self) -> Result<FirstPassOutput<'_>, DemoParserError> {
        let cls_by_id = match &self.cls_by_id {
            Some(c) => c,
            None => return Err(DemoParserError::ClassMapperNotFoundFirstPass),
        };
        Ok(FirstPassOutput {
            capture_animation_recipes: true,
            order_by_steamid: self.order_by_steamid,
            header: self.header.clone(),
            fullpacket_offsets: self.fullpacket_offsets.clone(),
            settings: &self.settings,
            baselines: self.baselines.clone(),
            prop_controller: &self.prop_controller,
            cls_by_id: &cls_by_id,
            qfmap: &self.qf_mapper,
            ge_list: &self.ge_list,
            // arc?
            wanted_players: self.wanted_players.clone(),
            wanted_ticks: self.wanted_ticks.clone(),
            string_tables: self.string_tables.clone(),
            anim_context_snapshots: self.anim_context.clone().finish(),
            stringtable_players: self.stringtable_players.clone(),
            added_temp_props: self.added_temp_props.clone(),
            list_props: self.list_props,
        })
    }
    fn fallback_if_first_pass_missing_data(&mut self) -> Result<(), DemoParserError> {
        if !self.fullpacket_offsets.contains(&HEADER_ENDS_AT_BYTE) {
            self.fullpacket_offsets.push(HEADER_ENDS_AT_BYTE);
        }
        if self.ge_list.is_empty() {
            self.parse_fallback_event_list()?;
        }
        Ok(())
    }
    // Message that should come before first game event
    pub fn parse_game_event_list(&mut self, bytes: &[u8]) -> Result<(), DemoParserError> {
        let event_list = match CsvcMsgGameEventList::decode(bytes) {
            Ok(list) => list,
            Err(_) => return Err(DemoParserError::MalformedMessage),
        };
        let mut hm: AHashMap<i32, DescriptorT> = AHashMap::default();
        for event_desc in event_list.descriptors {
            hm.insert(event_desc.eventid(), event_desc);
        }
        self.ge_list = hm;
        Ok(())
    }
    pub fn parse_full_packet(&mut self, bytes: &[u8], frame: &Frame) -> Result<(), DemoParserError> {
        self.fullpacket_offsets.push(frame.frame_starts_at);

        let full_packet = match CDemoFullPacket::decode(bytes) {
            Ok(list) => list,
            Err(_) => return Err(DemoParserError::MalformedMessage),
        };
        if let Some(string_table) = full_packet.string_table {
            self.apply_demo_stringtables(&string_table);
            let source_order = self.next_stringtable_order();
            self.anim_context.overlay_checkpoint(&string_table, frame.tick, source_order);
        }
        if let Some(packet) = full_packet.packet {
            self.capture_net_message_stream(packet.data());
        }
        Ok(())
    }

    /// Standalone tables carry the same baseline/user-info state as a full packet.
    /// Round clips emit them explicitly when the chosen checkpoint has no table snapshot.
    fn apply_demo_stringtables(&mut self, string_table: &CDemoStringTables) {
            for item in &string_table.tables {
                if item.table_name() == "instancebaseline" {
                    for i in &item.items {
                        let k = i.str().parse::<u32>().unwrap_or(u32::MAX);
                        self.baselines.insert(k, i.data().to_vec());
                    }
                }
                if item.table_name() == "userinfo" {
                    for i in &item.items {
                        if let Ok(player) = parse_userinfo(&i.data()) {
                            if player.steamid != 0 {
                                self.stringtable_players.insert(player.userid, player);
                            }
                        }
                    }
                }
            }
    }

    fn next_stringtable_order(&mut self) -> u64 {
        self.source_order = self.source_order.saturating_add(1);
        self.source_order
    }

    fn capture_stringtable_messages(&mut self, bytes: &[u8]) {
        let Ok(data) = demo_packet_data(bytes) else {
            self.anim_context.mark_unavailable(self.tick);
            return;
        };
        self.capture_net_message_stream(&data);
    }

    fn capture_net_message_stream(&mut self, data: &[u8]) {
        if !self.anim_context.is_enabled() { return; }
        let mut bitreader = Bitreader::new(data);
        while bitreader.bits_remaining().unwrap_or(0) > 8 {
            let Ok(msg_type) = bitreader.read_u_bit_var() else { self.anim_context.mark_unavailable(self.tick); break; };
            let Ok(size) = bitreader.read_varint() else { self.anim_context.mark_unavailable(self.tick); break; };
            if size as usize > 32 * 1024 * 1024 { self.anim_context.mark_unavailable(self.tick); break; }
            let kind = NetMessageType::from(msg_type as i32);
            if !matches!(kind, svc_CreateStringTable | svc_UpdateStringTable | svc_ClearAllStringTables) {
                if bitreader.skip_bytes(size).is_err() {
                    self.anim_context.mark_unavailable(self.tick);
                    break;
                }
                self.next_stringtable_order();
                continue;
            }
            let Ok(msg_bytes) = bitreader.read_n_bytes(size as usize) else { self.anim_context.mark_unavailable(self.tick); break; };
            let source_order = self.next_stringtable_order();
            match kind {
                svc_CreateStringTable => self.anim_context.create(&msg_bytes, self.tick, source_order),
                svc_UpdateStringTable => self.anim_context.update(&msg_bytes, self.tick, source_order),
                svc_ClearAllStringTables => self.anim_context.clear_all(self.tick, source_order),
                _ => {}
            }
        }
    }
}

/// Borrow the common single-field CDemoPacket envelope. Extra or repeated
/// fields still go through Prost, including its last-value-wins semantics.
pub fn demo_packet_data(bytes: &[u8]) -> Result<std::borrow::Cow<'_, [u8]>, prost::DecodeError> {
    use std::borrow::Cow;
    if let Some(mut payload) = bytes.strip_prefix(&[0x1a]) {
        if prost::encoding::decode_varint(&mut payload)? == payload.len() as u64 {
            return Ok(Cow::Borrowed(payload));
        }
    }
    let packet = CDemoPacket::decode(bytes)?;
    Ok(Cow::Owned(packet.data.unwrap_or_default().into()))
}

#[test]
fn packet_envelope_preserves_protobuf_semantics() {
    let mut wire = vec![0x1a, 0x80, 1];
    wire.extend(0..128);
    assert!(matches!(demo_packet_data(&wire).unwrap(), std::borrow::Cow::Borrowed(b) if b == &wire[3..]));
    wire.extend([0x08, 1, 0x1a, 1, 42]);
    assert_eq!(demo_packet_data(&wire).unwrap().as_ref(), &[42]);
    assert!(demo_packet_data(&[0x1a, 2, 1]).is_err());
    assert!(demo_packet_data(&[0x1a, 0x80]).is_err());
}

impl<'a> FirstPassParser<'a> {
    pub fn parse_packet(&mut self, bytes: &[u8]) -> Result<(), DemoParserError> {
        let data = demo_packet_data(bytes).map_err(|_| DemoParserError::MalformedMessage)?;
        let mut bitreader = Bitreader::new(&data);

        let mut scratch = Vec::new();
        while bitreader.bits_remaining().unwrap_or(0) > 8 {
            let msg_type = bitreader.read_u_bit_var()?;
            let size = bitreader.read_varint()?;
            let source_order = self.next_stringtable_order();
            match NetMessageType::from(msg_type as i32) {
                svc_CreateStringTable => {
                    let payload = bitreader.read_payload(size as usize, &mut scratch)?;
                    self.anim_context.create(payload, self.tick, source_order);
                    self.parse_create_stringtable(payload)?;
                }
                svc_UpdateStringTable => {
                    let payload = bitreader.read_payload(size as usize, &mut scratch)?;
                    self.anim_context.update(payload, self.tick, source_order);
                    self.update_string_table(payload)?;
                }
                svc_ClearAllStringTables => {
                    bitreader.skip_bytes(size)?;
                    self.anim_context.clear_all(self.tick, source_order);
                    self.clear_stringtables()?;
                }
                GE_Source1LegacyGameEventList => self.parse_game_event_list(bitreader.read_payload(size as usize, &mut scratch)?)?,
                _ => bitreader.skip_bytes(size)?,
            }
        }
        Ok(())
    }
    fn clear_stringtables(&mut self) -> Result<(), DemoParserError> {
        self.string_tables = vec![];
        Ok(())
    }
    pub fn parse_header(&mut self, bytes: &[u8]) -> Result<(), DemoParserError> {
        let header = match CDemoFileHeader::decode(bytes) {
            Ok(list) => list,
            Err(_) => return Err(DemoParserError::MalformedMessage),
        };
        self.header.insert("demo_file_stamp".to_string(), header.demo_file_stamp.to_string());
        self.header.insert("demo_version_guid".to_string(), header.demo_version_guid().to_string());
        self.header.insert("patch_version".to_string(), header.patch_version().to_string());
        self.header.insert("server_name".to_string(), header.server_name().to_string());
        self.header.insert("client_name".to_string(), header.client_name().to_string());
        self.header.insert("map_name".to_string(), header.map_name().to_string());
        self.header.insert("server_start_tick".to_string(), header.server_start_tick().to_string());
        self.header.insert("game_directory".to_string(), header.game_directory().to_string());
        self.header.insert("fullpackets_version".to_string(), header.fullpackets_version().to_string());
        self.header
            .insert("allow_clientside_entities".to_string(), header.allow_clientside_entities().to_string());
        self.header
            .insert("allow_clientside_particles".to_string(), header.allow_clientside_particles().to_string());
        self.header
            .insert("allow_clientside_particles".to_string(), header.allow_clientside_particles().to_string());
        self.header.insert("addons".to_string(), header.addons().to_string());
        self.header.insert("demo_version_name".to_string(), header.demo_version_name().to_string());
        self.header.insert("addons".to_string(), header.addons().to_string());
        Ok(())
    }


    pub fn parse_class_info(&mut self, bytes: &[u8]) -> Result<(), DemoParserError> {
        let (mut serializers, qf_mapper, p) = self.parse_sendtable()?;
        let msg = match CDemoClassInfo::decode(bytes) {
            Err(_) => return Err(DemoParserError::MalformedMessage),
            Ok(msg) => msg,
        };
        let mut cls_by_id = vec![
            Class {
                class_id: 0,
                name: "None".to_string(),
                serializer: Serializer {
                    fields: vec![],
                    name: "None".to_string(),
                },
            };
            msg.classes.len() + 1
        ];
        for class_t in msg.classes {
            let cls_id = class_t.class_id();
            let network_name = class_t.network_name();

            if let Some(ser) = serializers.remove(network_name) {
                cls_by_id[cls_id as usize] = Class {
                    class_id: cls_id,
                    name: network_name.to_string(),
                    serializer: ser,
                }
            }
        }
        self.cls_by_id = Some(Arc::new(cls_by_id));
        self.qf_mapper = qf_mapper;
        self.prop_controller = p;
        return Ok(());
    }
}
