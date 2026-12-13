//! Private, length-delimited DEM_FileHeader fields. Stamps describe only
//! the last successful operation of each kind. They are not authentication.
use super::pb;
use anyhow::{Result, ensure};

pub const TRIM: u32 = 51002;
pub const UPGRADE: u32 = 51003;
pub const MODEL_REPAIR: u32 = 51004;
const MAGIC: &[u8] = b"S2DT\x01";

pub fn version(header: &[u8], tag: u32) -> Result<Option<&str>> {
	let mut found = None;
	for field in pb::fields(header) {
		let field = field?;
		if field.number == tag {
			ensure!(found.is_none(), "duplicate DemoTools field {tag}");
			let value = field
				.bytes()
				.and_then(|b| b.strip_prefix(MAGIC))
				.and_then(|v| std::str::from_utf8(v).ok())
				.filter(|v| {
					!v.is_empty()
						&& v.len() <= 64 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
				});
			ensure!(value.is_some(), "unrecognized DemoTools field {tag}");
			found = value;
		}
	}
	Ok(found)
}

pub(crate) fn stamp(mut header: Vec<u8>, tag: u32) -> Result<Vec<u8>> {
	let release = include_str!("../../../../../VERSION").trim();
	let value = [MAGIC, release.as_bytes()].concat();
	if version(&header, tag)?.is_some() {
		header = pb::set_bytes(&header, tag, &value)?.0;
	} else {
		pb::write_bytes_field(&mut header, tag, &value);
	}
	ensure!(
		version(&header, tag)? == Some(release),
		"failed to record DemoTools version"
	);
	Ok(header)
}

#[test]
fn independent_operation_versions_survive_repeated_edits() -> Result<()> {
	let mut header = Vec::new();
	pb::write_bytes_field(&mut header, TRIM, b"S2DT\x011.5.99");
	pb::write_bytes_field(&mut header, 51001, b"map");
	assert_eq!(version(&header, UPGRADE)?, None);
	let upgraded = stamp(header, UPGRADE)?;
	assert_eq!(stamp(upgraded.clone(), UPGRADE)?, upgraded);
	let repaired = stamp(upgraded, MODEL_REPAIR)?;
	assert_eq!(version(&repaired, TRIM)?, Some("1.5.99"));
	assert_eq!(pb::get_bytes(&repaired, 51001)?, Some(&b"map"[..]));
	assert_eq!(
		version(&repaired, UPGRADE)?,
		Some(include_str!("../../../../../VERSION").trim())
	);
	let mut malformed = repaired.clone();
	pb::write_bytes_field(&mut malformed, UPGRADE, b"unknown");
	assert!(stamp(malformed, UPGRADE).is_err());
	Ok(())
}
