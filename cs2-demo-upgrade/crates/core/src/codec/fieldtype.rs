// Send-table type rules follow LaihoE/demoparser (MIT):
// https://github.com/LaihoE/demoparser/blob/8035c3d9c61e00fb6634f76541e535f64f0f4d3f/src/parser/src/first_pass/sendtables.rs

use anyhow::{Result, bail};

// Send-table component types transmitted as sub-table pointers without a `*` suffix in `var_type`.
const IMPLICIT_POINTER_TYPES: [&str; 5] = [
	"CBodyComponent",
	"CLightComponent",
	"CPhysicsComponent",
	"CRenderComponent",
	"CPlayerLocalData",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FieldType {
	pub base: String,
	pub generic: Option<Box<FieldType>>,
	pub is_pointer: bool,
	pub array_len: Option<usize>,
}

// Parses C++ send-table type strings of the form `Base[< Inner >][*][[Len]]`.
pub(crate) fn parse(raw: &str) -> Result<FieldType> {
	let trimmed = raw.trim();
	let base_end = trimmed.find(['<', '*', '[']).unwrap_or(trimmed.len());
	let base = trimmed[..base_end].trim();
	if base.is_empty() {
		bail!("send-table type {raw:?} has no base name");
	}

	let mut rest = &trimmed[base_end..];
	let mut generic = None;
	let mut is_pointer = IMPLICIT_POINTER_TYPES.contains(&base);
	let mut array_len = None;

	if let Some(after_open) = rest.strip_prefix('<') {
		let Some(close) = after_open.rfind('>') else {
			bail!("send-table type {raw:?} has unclosed '<'");
		};
		generic = Some(Box::new(parse(&after_open[..close])?));
		rest = after_open[close + 1..].trim_start();
	}

	if let Some(after_star) = rest.strip_prefix('*') {
		is_pointer = true;
		rest = after_star.trim_start();
	}

	if let Some(after_bracket) = rest.strip_prefix('[') {
		let Some(close) = after_bracket.rfind(']') else {
			bail!("send-table type {raw:?} has unclosed '['");
		};
		// Symbolic array bounds (e.g. `[MAX_ITEM_STOCKS]`) parse as 0, matching engine/demoparser.
		let count = after_bracket[..close].trim().parse::<usize>().unwrap_or(0);
		array_len = Some(count);
	}

	Ok(FieldType {
		base: base.to_string(),
		generic,
		is_pointer,
		array_len,
	})
}
