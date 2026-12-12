// Send-table flattening and decoder rules follow LaihoE/demoparser (MIT):
// https://github.com/LaihoE/demoparser/blob/8035c3d9c61e00fb6634f76541e535f64f0f4d3f/src/parser/src/first_pass/sendtables.rs

use crate::codec::decoder::Decoder;
use crate::codec::fieldtype::{self, FieldType};
use crate::codec::path::Path;
use crate::codec::qf::QuantizedFloat;
use crate::demo::{Demo, cmd, pb};
use anyhow::{Context, Result, bail};
use std::collections::HashMap;

// Protobuf field tags from CS2 1.41.5.5:
// https://github.com/SteamTracking/GameTracking-CS2/blob/8cd938ef20c91f76f668224a83cf3019353527ba/Protobufs/demo.proto
// https://github.com/SteamTracking/GameTracking-CS2/blob/8cd938ef20c91f76f668224a83cf3019353527ba/Protobufs/netmessages.proto
mod tag {
	pub(super) const SEND_TABLES_DATA: u32 = 1;

	pub(super) const CLASS_INFO_CLASSES: u32 = 1;
	pub(super) const CLASS_ID: u32 = 1;
	pub(super) const CLASS_NETWORK_NAME: u32 = 2;

	pub(super) const FLATTENED_SERIALIZERS: u32 = 1;
	pub(super) const FLATTENED_SYMBOLS: u32 = 2;
	pub(super) const FLATTENED_FIELDS: u32 = 3;

	pub(super) const SERIALIZER_NAME_SYM: u32 = 1;
	pub(super) const SERIALIZER_VERSION: u32 = 2;
	pub(super) const SERIALIZER_FIELDS_INDEX: u32 = 3;

	pub(super) const FIELD_VAR_TYPE_SYM: u32 = 1;
	pub(super) const FIELD_VAR_NAME_SYM: u32 = 2;
	pub(super) const FIELD_BIT_COUNT: u32 = 3;
	pub(super) const FIELD_LOW_VALUE: u32 = 4;
	pub(super) const FIELD_HIGH_VALUE: u32 = 5;
	pub(super) const FIELD_ENCODE_FLAGS: u32 = 6;
	pub(super) const FIELD_SERIALIZER_NAME_SYM: u32 = 7;
	pub(super) const FIELD_SERIALIZER_VERSION: u32 = 8;
	pub(super) const FIELD_SEND_NODE_SYM: u32 = 9;
	pub(super) const FIELD_VAR_ENCODER_SYM: u32 = 10;
	pub(super) const FIELD_POLYMORPHIC_TYPES: u32 = 11;
	pub(super) const FIELD_VAR_SERIALIZER_SYM: u32 = 12;
}

// Source 2 send-table path resolution caps at 6 indices (matching engine and demoparser).
const MAX_FIELD_DEPTH: usize = 6;

#[derive(Clone, Debug, Default)]
pub struct RawField {
	pub var_type_sym: Option<i32>,
	pub var_name_sym: Option<i32>,
	pub bit_count: Option<i32>,
	pub low: Option<f32>,
	pub high: Option<f32>,
	pub flags: Option<i32>,
	pub serializer_sym: Option<i32>,
	pub serializer_version: Option<i32>,
	pub send_node_sym: Option<i32>,
	pub encoder_sym: Option<i32>,
	pub var_serializer_sym: Option<i32>,
	pub polymorphic: Vec<(Option<i32>, Option<i32>)>,
}

#[derive(Clone, Debug)]
pub struct RawSerializer {
	pub name_sym: Option<i32>,
	pub version: Option<i32>,
	pub field_indices: Vec<i32>,
}

#[derive(Clone, Debug)]
pub struct RawClass {
	pub id: Option<i32>,
	pub network_name: Option<String>,
}

#[derive(Clone, Debug)]
pub struct FlatField {
	pub var_name: String,
	pub var_type: String,
	pub encoder: String,
	pub serializer: Option<String>,
	pub bit_count: Option<i32>,
	pub low: Option<f32>,
	pub high: Option<f32>,
	pub flags: Option<i32>,
	pub raw: RawField,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
	Value(Decoder),
	Vector(Box<Field>),
	Array(Box<Field>, usize),
	Serializer(u32),
	Pointer(u32, Decoder),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
	pub flat_index: u32,
	pub kind: Kind,
}

#[derive(Clone, Debug)]
pub struct Serializer {
	pub name: String,
	pub fields: Vec<Field>,
}

#[derive(Clone, Debug)]
pub struct Class {
	pub name: String,
	pub serializer: Option<u32>,
}

#[derive(Clone)]
pub struct Schema {
	pub classes: Vec<Class>,
	pub serializers: Vec<Serializer>,
	pub flat: Vec<FlatField>,
	pub qf: Vec<QuantizedFloat>,
	pub class_bits: u32,
	pub symbols: Vec<String>,
	pub raw_serializers: Vec<RawSerializer>,
	pub raw_classes: Vec<RawClass>,
}

impl Field {
	fn child<'a>(&'a self, schema: &'a Schema, index: i32) -> Option<&'a Field> {
		match &self.kind {
			Kind::Vector(element) | Kind::Array(element, _) => Some(element),
			Kind::Serializer(ser_id) | Kind::Pointer(ser_id, _) => schema.serializers[*ser_id as usize]
				.fields
				.get(usize::try_from(index).ok()?),
			Kind::Value(_) => None,
		}
	}

	pub fn decoder(&self) -> Option<Decoder> {
		match self.kind {
			Kind::Value(decoder) | Kind::Pointer(_, decoder) => Some(decoder),
			Kind::Vector(_) => Some(Decoder::Unsigned),
			_ => None,
		}
	}
}

impl Schema {
	pub fn from_demo(demo: &Demo<'_>) -> Result<Self> {
		let class_info = demo.first(cmd::CLASS_INFO).context("demo has no DEM_ClassInfo")?;
		let send_tables = demo.frames[..class_info.index]
			.iter()
			.rev()
			.find(|frame| frame.cmd == cmd::SEND_TABLES)
			.context("no DEM_SendTables before DEM_ClassInfo")?;
		Self::from_frames(&send_tables.data()?, &class_info.data()?)
	}

	pub fn from_frames(send_tables_frame: &[u8], class_info_frame: &[u8]) -> Result<Self> {
		let raw = parse_send_tables(send_tables_frame)?;
		let resolved = resolve_flat_fields(&raw.symbols, &raw.fields)?;
		let (serializers, serializers_by_name) = build_serializers(
			&raw.symbols,
			&raw.serializers,
			&resolved.flat,
			&resolved.types,
			&resolved.decoders,
		)?;
		let (classes, raw_classes) = bind_classes(class_info_frame, serializers_by_name)?;
		let class_bits = classes.len().next_power_of_two().trailing_zeros();

		Ok(Self {
			classes,
			serializers,
			flat: resolved.flat,
			qf: resolved.qf,
			class_bits,
			symbols: raw.symbols,
			raw_serializers: raw.serializers,
			raw_classes,
		})
	}

	pub fn class(&self, class_id: u32) -> Result<&Class> {
		self.classes
			.get(class_id as usize)
			.with_context(|| format!("class {class_id} not in class table"))
	}

	pub fn class_name(&self, class_id: u32) -> &str {
		self.classes
			.get(class_id as usize)
			.map_or("?", |class| class.name.as_str())
	}

	pub fn serializer_of(&self, class_id: u32) -> Result<Option<&Serializer>> {
		Ok(self
			.class(class_id)?
			.serializer
			.map(|ser_id| &self.serializers[ser_id as usize]))
	}

	pub fn field(&self, class_id: u32, path: &Path) -> Result<&Field> {
		self.field_in(class_id, self.serializer_of(class_id)?, path)
	}

	pub(crate) fn field_in<'a>(
		&'a self,
		class_id: u32,
		root: Option<&'a Serializer>,
		path: &Path,
	) -> Result<&'a Field> {
		let indices = path.as_slice();
		let found = (|| {
			if indices.is_empty() || indices.len() > MAX_FIELD_DEPTH {
				return None;
			}
			let mut field = root?.fields.get(usize::try_from(indices[0]).ok()?)?;
			for &index in &indices[1..] {
				field = field.child(self, index)?;
			}
			Some(field)
		})();
		found.with_context(|| format!("{} has no field at {path:?}", self.class_name(class_id)))
	}

	pub fn decoder(&self, class_id: u32, path: &Path) -> Result<Decoder> {
		self.decoder_in(class_id, self.serializer_of(class_id)?, path)
	}

	pub(crate) fn decoder_in(&self, class_id: u32, root: Option<&Serializer>, path: &Path) -> Result<Decoder> {
		let field = self.field_in(class_id, root, path)?;
		field.decoder().with_context(|| {
			format!(
				"{} {path:?} ({}) has no decoder",
				self.class_name(class_id),
				self.flat[field.flat_index as usize].var_name
			)
		})
	}
}

struct RawSendTables<'a> {
	symbols: Vec<String>,
	serializers: Vec<RawSerializer>,
	fields: Vec<&'a [u8]>,
}

fn symbol_at(symbols: &[String], index: i32) -> Result<&str> {
	usize::try_from(index)
		.ok()
		.and_then(|idx| symbols.get(idx))
		.map(String::as_str)
		.with_context(|| format!("send-table symbol {index} out of range"))
}

fn append_repeated_int32(out: &mut Vec<i32>, value: pb::Value<'_>) -> Result<()> {
	match value {
		pb::Value::Varint(raw) => out.push(pb::int32(raw)),
		pb::Value::Len(packed) => {
			let mut pos = 0;
			while pos < packed.len() {
				out.push(pb::int32(pb::read_varint(packed, &mut pos).context("packed int32")?));
			}
		}
		_ => bail!("repeated int32 has wire type {}", value.wire()),
	}
	Ok(())
}

fn parse_send_tables(frame: &[u8]) -> Result<RawSendTables<'_>> {
	let data = pb::get_bytes(frame, tag::SEND_TABLES_DATA)?.unwrap_or_default();
	let mut pos = 0;
	let declared_len = usize::try_from(pb::read_varint(data, &mut pos).context("send tables: length")?)
		.context("send tables: length out of range")?;
	let end = pos.checked_add(declared_len).context("send tables: length overflow")?;
	let msg = data
		.get(pos..end)
		.context("send tables payload shorter than declared length")?;

	let mut symbols = Vec::new();
	let mut raw_serializer_blobs = Vec::new();
	let mut fields = Vec::new();

	for entry in pb::fields(msg) {
		let entry = entry?;
		match (entry.number, entry.bytes()) {
			(tag::FLATTENED_SERIALIZERS, Some(blob)) => raw_serializer_blobs.push(blob),
			(tag::FLATTENED_SYMBOLS, Some(blob)) => {
				symbols.push(String::from_utf8(blob.to_vec()).context("send-table symbol is not UTF-8")?);
			}
			(tag::FLATTENED_FIELDS, Some(blob)) => fields.push(blob),
			_ => {}
		}
	}

	let mut serializers = Vec::with_capacity(raw_serializer_blobs.len());
	for blob in raw_serializer_blobs {
		let mut name_sym = None;
		let mut version = None;
		let mut field_indices = Vec::new();
		for entry in pb::fields(blob) {
			let entry = entry?;
			match entry.number {
				tag::SERIALIZER_NAME_SYM => name_sym = entry.varint().map(pb::int32),
				tag::SERIALIZER_VERSION => version = entry.varint().map(pb::int32),
				tag::SERIALIZER_FIELDS_INDEX => append_repeated_int32(&mut field_indices, entry.value)?,
				_ => {}
			}
		}
		serializers.push(RawSerializer {
			name_sym,
			version,
			field_indices,
		});
	}

	Ok(RawSendTables {
		symbols,
		serializers,
		fields,
	})
}

fn parse_flat_field(symbols: &[String], blob: &[u8]) -> Result<FlatField> {
	let mut raw = RawField::default();

	for entry in pb::fields(blob) {
		let entry = entry?;
		match entry.number {
			tag::FIELD_VAR_TYPE_SYM => raw.var_type_sym = entry.varint().map(pb::int32),
			tag::FIELD_VAR_NAME_SYM => raw.var_name_sym = entry.varint().map(pb::int32),
			tag::FIELD_BIT_COUNT => raw.bit_count = entry.varint().map(pb::int32),
			tag::FIELD_LOW_VALUE => raw.low = entry.fixed32().map(f32::from_bits),
			tag::FIELD_HIGH_VALUE => raw.high = entry.fixed32().map(f32::from_bits),
			tag::FIELD_ENCODE_FLAGS => raw.flags = entry.varint().map(pb::int32),
			tag::FIELD_SERIALIZER_NAME_SYM => raw.serializer_sym = entry.varint().map(pb::int32),
			tag::FIELD_SERIALIZER_VERSION => raw.serializer_version = entry.varint().map(pb::int32),
			tag::FIELD_SEND_NODE_SYM => raw.send_node_sym = entry.varint().map(pb::int32),
			tag::FIELD_VAR_ENCODER_SYM => raw.encoder_sym = entry.varint().map(pb::int32),
			tag::FIELD_POLYMORPHIC_TYPES => {
				let poly = entry.bytes().context("polymorphic type")?;
				let name = pb::get_varint(poly, 1)?.map(pb::int32);
				let version = pb::get_varint(poly, 2)?.map(pb::int32);
				raw.polymorphic.push((name, version));
			}
			tag::FIELD_VAR_SERIALIZER_SYM => raw.var_serializer_sym = entry.varint().map(pb::int32),
			_ => {}
		}
	}

	// Unset protobuf symbol indices default to symbol 0; keep numeric presence so encoding can default `high` to 1.0.
	Ok(FlatField {
		var_name: symbol_at(symbols, raw.var_name_sym.unwrap_or(0))?.to_string(),
		var_type: symbol_at(symbols, raw.var_type_sym.unwrap_or(0))?.to_string(),
		encoder: match raw.encoder_sym {
			Some(sym) => symbol_at(symbols, sym)?.to_string(),
			None => String::new(),
		},
		serializer: match raw.serializer_sym {
			Some(sym) => Some(symbol_at(symbols, sym)?.to_string()),
			None => None,
		},
		bit_count: raw.bit_count,
		low: raw.low,
		high: raw.high,
		flags: raw.flags,
		raw,
	})
}

struct ResolvedFlatFields {
	flat: Vec<FlatField>,
	types: Vec<FieldType>,
	decoders: Vec<Decoder>,
	qf: Vec<QuantizedFloat>,
}

fn resolve_flat_fields(symbols: &[String], raw_fields: &[&[u8]]) -> Result<ResolvedFlatFields> {
	let mut flat = Vec::with_capacity(raw_fields.len());
	let mut types = Vec::with_capacity(raw_fields.len());
	let mut decoders = Vec::with_capacity(raw_fields.len());
	let mut qf = Vec::new();

	for blob in raw_fields {
		let field = parse_flat_field(symbols, blob)?;
		let field_type = fieldtype::parse(&field.var_type)?;
		let decoder = resolve_decoder(&field, &field_type, &mut qf)?;
		flat.push(field);
		types.push(field_type);
		decoders.push(decoder);
	}

	Ok(ResolvedFlatFields {
		flat,
		types,
		decoders,
		qf,
	})
}

fn resolve_decoder(field: &FlatField, field_type: &FieldType, qf_table: &mut Vec<QuantizedFloat>) -> Result<Decoder> {
	let mut decoder = match_type_decoder(field, field_type, qf_table)?;
	match field.var_name.as_str() {
		"m_PredFloatVariables" | "m_OwnerOnlyPredNetFloatVariables" => decoder = Decoder::Noscale,
		"m_OwnerOnlyPredNetVectorVariables" | "m_PredVectorVariables" => decoder = Decoder::VectorNoscale,
		"m_pGameModeRules" => decoder = Decoder::GameModeRules,
		_ => {}
	}
	if field.encoder == "qangle_precise" {
		decoder = Decoder::QAnglePrecise;
	}
	Ok(decoder)
}

fn match_type_decoder(
	field: &FlatField,
	field_type: &FieldType,
	qf_table: &mut Vec<QuantizedFloat>,
) -> Result<Decoder> {
	if field.var_name == "m_iClip1" {
		return Ok(Decoder::Ammo);
	}
	// Parameterized handles (`CStrongHandle<T>`, `CHandle<T>`) decode by outer handle type, not `T`.
	if field_type.base == "CStrongHandle" {
		return Ok(if field.encoder == "fixed64" {
			Decoder::Fixed64
		} else {
			Decoder::Unsigned64
		});
	}
	if field_type.base == "CHandle" {
		return Ok(Decoder::Unsigned);
	}
	if let Some(decoder) = primitive_decoder(&field_type.base) {
		return Ok(decoder);
	}

	let inner_name = field_type
		.generic
		.as_deref()
		.map_or(field_type.base.as_str(), |inner| inner.base.as_str());

	Ok(match inner_name {
		"float32" | "CNetworkedQuantizedFloat" => float_decoder(field, qf_table)?,
		"Vector" | "VectorWS" => vector_decoder(field, 3),
		"Vector2D" => vector_decoder(field, 2),
		"Vector4D" => vector_decoder(field, 4),
		"uint64" | "CStrongHandle" | "CEntityHandle" | "ResourceId_t" => {
			if field.encoder == "fixed64" {
				Decoder::Fixed64
			} else {
				Decoder::Unsigned64
			}
		}
		"QAngle" => match (field.var_name.as_str(), field.bit_count.unwrap_or(0)) {
			("m_angEyeAngles", _) => Decoder::QAnglePitchYaw,
			(_, 0) => Decoder::QAngleVar,
			(_, bits) => {
				let width = u8::try_from(bits)
					.ok()
					.filter(|&w| w <= 32)
					.with_context(|| format!("{}: invalid QAngle bit count {bits}", field.var_name))?;
				Decoder::QAngle3(width)
			}
		},
		"CHandle" => Decoder::Unsigned,
		_ => primitive_decoder(inner_name).unwrap_or(Decoder::Unsigned),
	})
}

fn float_decoder(field: &FlatField, qf_table: &mut Vec<QuantizedFloat>) -> Result<Decoder> {
	if matches!(field.var_name.as_str(), "m_flSimulationTime" | "m_flAnimTime") {
		return Ok(Decoder::FloatSimulationTime);
	}
	let bit_count = field.bit_count.unwrap_or(0);
	match field.encoder.as_str() {
		"coord" => Ok(Decoder::FloatCoord),
		"m_flSimulationTime" => Ok(Decoder::FloatSimulationTime),
		_ if bit_count <= 0 || bit_count >= 32 => Ok(Decoder::Noscale),
		_ => {
			let index = u16::try_from(qf_table.len()).context("too many quantized float decoders")?;
			qf_table.push(QuantizedFloat::new(
				bit_count as u32,
				field.flags.unwrap_or(0),
				field.low.unwrap_or(0.0),
				field.high.unwrap_or(0.0),
			));
			Ok(Decoder::QuantizedFloat(index))
		}
	}
}

fn vector_decoder(field: &FlatField, dims: u32) -> Decoder {
	if dims == 3 && field.encoder == "normal" {
		return Decoder::VectorNormal;
	}
	let bit_count = field.bit_count.unwrap_or(0);
	match field.encoder.as_str() {
		"coord" => Decoder::VectorFloatCoord,
		_ if bit_count <= 0 || bit_count >= 32 => Decoder::VectorNoscale,
		// Quantized vectors fall back to `VectorNormal` without allocating a `QuantizedFloat`.
		_ => Decoder::VectorNormal,
	}
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ContainerKind {
	Pointer,
	Vector,
	Array,
	Value,
}

fn classify_field(field: &FlatField, field_type: &FieldType) -> ContainerKind {
	if field_type.is_pointer {
		ContainerKind::Pointer
	} else if field.serializer.is_some() || matches!(field_type.base.as_str(), "CUtlVector" | "CNetworkUtlVectorBase") {
		// Every non-pointer field carrying a nested serializer encodes a length prefix like a vector.
		ContainerKind::Vector
	} else if field_type.array_len.is_some() && field_type.base != "char" {
		ContainerKind::Array
	} else {
		ContainerKind::Value
	}
}

fn build_serializers(
	symbols: &[String],
	raw_serializers: &[RawSerializer],
	flat: &[FlatField],
	types: &[FieldType],
	decoders: &[Decoder],
) -> Result<(Vec<Serializer>, HashMap<String, u32>)> {
	let mut serializers: Vec<Serializer> = Vec::with_capacity(raw_serializers.len());
	let mut by_name: HashMap<String, u32> = HashMap::new();
	let mut resolved_fields: Vec<Option<Field>> = vec![None; flat.len()];

	for raw in raw_serializers {
		let name = symbol_at(symbols, raw.name_sym.unwrap_or(0))?;
		let mut fields = Vec::with_capacity(raw.field_indices.len());

		for &raw_index in &raw.field_indices {
			let flat_idx = usize::try_from(raw_index)
				.ok()
				.filter(|&idx| idx < flat.len())
				.with_context(|| format!("serializer {name} references out-of-range field {raw_index}"))?;

			if resolved_fields[flat_idx].is_none() {
				let built = build_field(
					flat_idx,
					&flat[flat_idx],
					&types[flat_idx],
					decoders[flat_idx],
					&by_name,
				)?;
				resolved_fields[flat_idx] = Some(built);
			}
			fields.push(resolved_fields[flat_idx].clone().unwrap());
		}

		// Nested serializer lookups resolve to the latest version defined before first use.
		by_name.insert(name.to_string(), serializers.len() as u32);
		serializers.push(Serializer {
			name: name.to_string(),
			fields,
		});
	}

	Ok((serializers, by_name))
}

fn build_field(
	flat_idx: usize,
	flat: &FlatField,
	field_type: &FieldType,
	decoder: Decoder,
	serializers_by_name: &HashMap<String, u32>,
) -> Result<Field> {
	let container = classify_field(flat, field_type);
	let flat_index = flat_idx as u32;

	let inner_kind = match &flat.serializer {
		Some(ser_name) => {
			let ser_id = *serializers_by_name
				.get(ser_name.as_str())
				.with_context(|| format!("{}: serializer {ser_name} used before definition", flat.var_name))?;
			if container == ContainerKind::Pointer {
				let ptr_decoder = if ser_name == "CCSGameModeRules" {
					Decoder::GameModeRules
				} else {
					Decoder::Boolean
				};
				Kind::Pointer(ser_id, ptr_decoder)
			} else {
				Kind::Serializer(ser_id)
			}
		}
		None => Kind::Value(decoder),
	};

	let inner = Field {
		flat_index,
		kind: inner_kind,
	};

	Ok(match container {
		ContainerKind::Array => Field {
			flat_index,
			kind: Kind::Array(Box::new(inner), field_type.array_len.unwrap_or(0)),
		},
		ContainerKind::Vector => Field {
			flat_index,
			kind: Kind::Vector(Box::new(inner)),
		},
		ContainerKind::Pointer | ContainerKind::Value => inner,
	})
}

fn bind_classes(
	class_info_frame: &[u8],
	mut unclaimed_serializers: HashMap<String, u32>,
) -> Result<(Vec<Class>, Vec<RawClass>)> {
	let mut raw_classes = Vec::new();
	for field in pb::fields(class_info_frame) {
		let field = field?;
		if let (tag::CLASS_INFO_CLASSES, Some(blob)) = (field.number, field.bytes()) {
			let id = pb::get_varint(blob, tag::CLASS_ID)?.map(pb::int32);
			let network_name = pb::get_str(blob, tag::CLASS_NETWORK_NAME)?.map(str::to_string);
			raw_classes.push(RawClass { id, network_name });
		}
	}

	let mut classes = vec![
		Class {
			name: "None".to_string(),
			serializer: None,
		};
		raw_classes.len() + 1
	];

	for entry in &raw_classes {
		let class_id = entry.id.unwrap_or(0);
		let name = entry.network_name.as_deref().unwrap_or("");
		let slot = usize::try_from(class_id)
			.ok()
			.filter(|&idx| idx < classes.len())
			.with_context(|| format!("class id {class_id} out of range"))?;
		if let Some(ser_id) = unclaimed_serializers.remove(name) {
			classes[slot] = Class {
				name: name.to_string(),
				serializer: Some(ser_id),
			};
		}
	}

	Ok((classes, raw_classes))
}

fn primitive_decoder(type_name: &str) -> Option<Decoder> {
	use Decoder::*;
	Some(match type_name {
		"bool" => Boolean,
		"char" | "CUtlString" | "CUtlSymbolLarge" | "CGlobalSymbol" => String,
		"int8" | "int16" | "int32" | "int64" => Signed,
		"uint8" | "uint16" | "uint32" | "color32" | "CGameSceneNodeHandle" | "Color" | "CUtlStringToken" => Unsigned,
		"GameTime_t" | "Quaternion" | "CTransform" => Noscale,
		"CBodyComponent" | "CPhysicsComponent" | "CRenderComponent" => Component,
		"CUtlBinaryBlock" => BinaryBlock,
		"HSequence"
		| "AttachmentHandle_t"
		| "CEntityIndex"
		| "MoveCollide_t"
		| "MoveType_t"
		| "RenderMode_t"
		| "RenderFx_t"
		| "SolidType_t"
		| "SurroundingBoundsType_t"
		| "ModelConfigHandle_t"
		| "NPC_STATE"
		| "StanceType_t"
		| "AbilityPathType_t"
		| "WeaponState_t"
		| "DoorState_t"
		| "RagdollBlendDirection"
		| "BeamType_t"
		| "BeamClipStyle_t"
		| "EntityDisolveType_t"
		| "tablet_skin_state_t"
		| "CSWeaponMode"
		| "ESurvivalSpawnTileState"
		| "SpawnStage_t"
		| "ESurvivalGameRuleDecision_t"
		| "RelativeDamagedDirection_t"
		| "CSPlayerState"
		| "MedalRank_t"
		| "CSPlayerBlockingUseAction_t"
		| "MoveMountingAmount_t"
		| "QuestProgress::Reason" => Unsigned64,
		_ => return None,
	})
}
