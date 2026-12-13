//! Keep the server protocol modern while selecting the original map in CS2.
use crate::io_ops::ensure_distinct_output;
use anyhow::{Context, Result, ensure};
use cs2_demo_upgrade_core::demo::{Demo, cmd};
use demo_writer::upgrader::wire::*;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

#[derive(clap::Args)]
pub(crate) struct Args {
	demo: PathBuf,
	/// Original recording for a previously converted demo
	#[arg(long, conflicts_with = "source_patch")]
	source: Option<PathBuf>,
	/// Known original patch number, e.g. 14082
	#[arg(long)]
	source_patch: Option<u32>,
	/// Read the installed compatibility table from game/csgo/pak01_dir.vpk
	#[arg(long)]
	game_dir: Option<PathBuf>,
	/// Save a new playback demo. Existing files are never overwritten.
	#[arg(short, long)]
	output: Option<PathBuf>,
}

use demo_writer::maps::{automatic, lookup, original_version};

struct Header {
	map: String,
	patch: u32,
	build: Option<u32>,
	server: u32,
	addon: bool,
	offset: usize,
	payload: Vec<u8>,
}

pub(crate) fn server(demo: &Demo<'_>) -> Result<Option<u32>> {
	let mut protocol = None;
	for packet in demo.frames.iter().filter(|f| f.cmd == cmd::SIGNON_PACKET) {
		let decoded = packet.data()?;
		let Some(stream) = pb_opt_bytes(&decoded, 3)? else {
			continue;
		};
		for msg in read_net_messages_with_spans(stream)? {
			if msg.msg_type == 40 {
				let p = u32::try_from(pb_opt_varint(&msg.payload, 1)?.context("missing server protocol")?)?;
				ensure!(protocol.is_none_or(|old| old == p), "conflicting server protocols");
				protocol = Some(p);
			}
		}
	}
	Ok(protocol)
}

/// Reject accidental or forged mismatches before choosing passthrough.
pub(crate) fn protocols(demo: &Demo<'_>) -> Result<(i32, i32)> {
	let patch = cs2_demo_upgrade_core::demo::patch_version(demo)?;
	let Some(server) = server(demo)? else { return Ok((patch, patch)) };
	if server as i32 != patch {
		let header = demo.first(cmd::FILE_HEADER).context("missing demo header")?.data()?;
		ensure!(demo_writer::maps::is_playback_header(&header, server)?, "header and server protocol differ without a verified historical map");
	}
	Ok((patch, server as i32))
}

fn read(path: &Path) -> Result<Header> {
	let data = demo_writer::map_demo(path)?;
	let demo = Demo::parse(&data)?;
	header(&data, &demo)
}

fn header(data: &[u8], demo: &Demo<'_>) -> Result<Header> {
	let frame = demo.first(cmd::FILE_HEADER).context("missing demo header")?;
	ensure!(!frame.compressed, "compressed header cannot be edited in place");
	let payload = frame.payload;
	let h = read_demo_header(data)?;
	Ok(Header {
		map: h.map_name,
		patch: h.network_protocol,
		build: h.build_number,
		server: server(demo)?.context("missing signon ServerInfo")?,
		addon: pb_opt_bytes(payload, 10)?.is_some_and(|v| !v.is_empty()),
		offset: frame.offset + frame.bytes.len() - payload.len(),
		payload: payload.to_vec(),
	})
}

pub(crate) fn playback_pair(path: &Path, dir: Option<&Path>) -> Result<(i32, i32)> {
	let h = read(path)?;
	ensure!(
		!h.addon && !h.map.contains('/') && matches!(h.server, 14155 | 14201)
			&& (13948..h.server).contains(&h.patch),
		"expected a map playback copy"
	);
	let (_, id) = lookup(dir, &h.map, h.patch)?.context("unrecognized map compatibility range")?;
	eprintln!("Checking {} Workshop {id} with server protocol {}", h.map, h.server);
	Ok((h.patch as i32, h.server as i32))
}

fn original(source: &Path, target: &Header) -> Result<(u32, Option<u32>)> {
	let src = read(source)?;
	ensure!(
		src.map == target.map && !src.addon && src.server == src.patch,
		"source map, addon or protocol mismatch"
	);
	Ok((src.patch, src.build))
}

fn edited_header(h: &Header, source: u32) -> Result<Vec<u8>> {
	ensure!(!h.addon && !h.map.contains('/'), "cannot override custom maps");
	ensure!(
		matches!(h.server, 14155 | 14201) && (h.server == h.patch || h.patch == source) && (13948..h.server).contains(&source),
		"expected an upgraded 14155/14201 demo and its older source patch"
	);
	let bytes = pb_edit_varint(&h.payload, 2, |_| Ok(u64::from(source)))?;
	ensure!(bytes.len() == h.payload.len(), "header patch would move demo offsets");
	Ok(bytes)
}

fn patch(path: &Path, h: &Header, source: u32) -> Result<()> {
	let bytes = edited_header(h, source)?;
	let mut file = std::fs::OpenOptions::new().write(true).open(path)?;
	file.seek(SeekFrom::Start(h.offset as u64))?;
	file.write_all(&bytes)?;
	drop(file);
	let check = read(path)?;
	ensure!(
		check.patch == source && check.server == h.server && check.payload == bytes,
		"map header verification failed"
	);
	Ok(())
}

/// Receipt, stdin and trim conversions stay in memory. Only the header varint changes.
pub(crate) fn apply_clip(data: &mut [u8], source: u32) -> Result<()> {
	let h = header(data, &Demo::parse(data)?)?;
	if !h.addon && !h.map.contains('/') && lookup(None, &h.map, source)?.is_some() {
		let bytes = edited_header(&h, source)?;
		data[h.offset..h.offset + bytes.len()].copy_from_slice(&bytes);
	}
	Ok(())
}

// Caller owns a private staging file. A missing mapping keeps normal playback.
pub(crate) fn apply(data: &[u8], demo: &Demo<'_>, staged: &Path) -> Result<Option<String>> {
	let src = header(data, demo)?;
	if src.addon || src.map.contains('/') {
		return Ok(None);
	}
	let Some((_, id)) = lookup(None, &src.map, src.patch)? else {
		return Ok(None);
	};
	let dest = read(staged)?;
	ensure!(
		src.map == dest.map && src.server == src.patch,
		"incompatible map source"
	);
	patch(staged, &dest, src.patch)?;
	Ok(Some(format!(
		"playback copy requests {} Workshop {id} via header patch {} (server protocol {}). Steam access may be required.",
		src.map, src.patch, dest.server
	)))
}

pub(crate) fn run(args: &Args) -> Result<()> {
	let h = read(&args.demo)?;
	let (source, build) = if let Some(src) = args.source.as_deref() {
		original(src, &h)?
	} else if let Some(patch) = args.source_patch {
		(patch, None)
	} else if let Some((patch, build)) = original_version(&h.payload) {
		(patch, Some(build))
	} else {
		(h.patch, if h.patch == h.server { h.build } else { None })
	};
	ensure!((10000..20000).contains(&source), "invalid source patch");
	let choice = if h.addon || h.map.contains('/') {
		None
	} else {
		lookup(args.game_dir.as_deref(), &h.map, source)?
	};
	println!(
		"{}",
		serde_json::json!({
			"map": h.map, "header_patch": h.patch, "server_protocol": h.server,
			"source_build": build,
			"lookup_patch": source, "custom_map": h.addon || h.map.contains('/'),
			"compatible_through": choice.map(|c| c.0), "workshop_id": choice.map(|c| c.1),
			"table": if args.game_dir.is_some() { "installed" } else { automatic().source }
		})
	);
	if let Some(out) = &args.output {
		ensure!(
			choice.is_some(),
			"no compatible Workshop version for this map and patch"
		);
		ensure_distinct_output(&args.demo, out)?;
		ensure!(!out.exists(), "output already exists");
		let parent = out
			.parent()
			.filter(|d| !d.as_os_str().is_empty())
			.unwrap_or(Path::new("."));
		std::fs::create_dir_all(parent)?;
		let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
		ensure!(!crate::io_ops::is_archive(out), "playback copies must be uncompressed");
		let original = demo_writer::map_demo(&args.demo)?;
		let mut bytes = original.to_vec();
		let edited = edited_header(&h, source)?;
		bytes[h.offset..h.offset + edited.len()].copy_from_slice(&edited);
		let bytes = demo_writer::history::record(
			&original,
			bytes,
			"map_version",
			serde_json::json!({"from_patch":h.patch,"to_patch":source,"workshop_id":choice.map(|c|c.1),"compatible_through":choice.map(|c|c.0)}),
		)?;
		tmp.write_all(&bytes)?;
		tmp.flush()?;
		let checked = read(tmp.path())?;
		ensure!(
			checked.patch == source && checked.server == h.server,
			"map version readback failed"
		);
		tmp.persist_noclobber(out)?;
	}
	Ok(())
}

#[test]
fn train_boundaries_and_newer_maps() {
	use demo_writer::maps::{select, Table};
	let t: Table = serde_json::from_str(include_str!("map_versions.json")).unwrap();
	assert_eq!(select(&t, "de_train", 14072).unwrap(), Some((14072, 3452533692)));
	for p in [14073, 14082, 14086] {
		assert_eq!(select(&t, "de_train", p).unwrap(), Some((14086, 3523194515)));
	}
	assert_eq!(select(&t, "de_train", 14087).unwrap(), None);
	assert_eq!(select(&t, "unknown", 14082).unwrap(), None);
	assert_eq!(select(&t, "de_inferno", 14087).unwrap(), Some((14115, 3591716680)));
}

#[cfg(test)]
mod tests {
	use super::*;
	use cs2_demo_upgrade_core::demo::{NetMessage, Stream, netmsg};

	fn demo(path: &Path, patch: u32, addon: &[u8]) {
		let mut data = MAGIC.to_vec();
		data.extend([0; 8]);
		let payload = [
			pb_pack_bytes(5, b"de_train"),
			pb_pack_bytes(10, addon),
			pb_pack_varint(2, patch.into()),
			pb_pack_varint(99, 11),
		]
		.concat();
		data.extend(encode_frame(1, 0, &payload).unwrap());
		let stream = netmsg::join(&Stream {
			messages: vec![NetMessage::new(40, pb_pack_varint(1, patch.into()))],
			..Stream::default()
		});
		data.extend(encode_frame(8 | 64, 0, &pb_pack_bytes(3, &stream)).unwrap());
		std::fs::write(path, data).unwrap();
	}

	#[test]
	fn only_the_header_changes_and_custom_maps_are_skipped() {
		let apply = |input: &Path, output: &Path| {
			let data = std::fs::read(input).unwrap();
			super::apply(&data, &Demo::parse(&data).unwrap(), output)
		};
		let dir = tempfile::tempdir().unwrap();
		let input = dir.path().join("src.dem");
		let output = dir.path().join("dst.dem");
		for target in [14155, 14201] {
			demo(&output, target, b"");
			let original = std::fs::read(&output).unwrap();
			demo(&input, 14082, b"12345");
			assert!(apply(&input, &output).unwrap().is_none());
			assert_eq!(std::fs::read(&output).unwrap(), original);
			demo(&input, 14082, b"");
			assert!(apply(&input, &output).unwrap().is_some());
			let h = read(&output).unwrap();
			assert_eq!((h.patch, h.server), (14082, target));
			assert_eq!(playback_pair(&output, None).unwrap(), (14082, target as i32));
			assert!(playback_pair(&input, None).is_err());
			assert_eq!(pb_opt_varint(&h.payload, 99).unwrap(), Some(11));
			let changed = std::fs::read(&output).unwrap();
			assert_eq!(changed.len(), original.len());
			let end = h.offset + h.payload.len();
			assert_eq!(&original[end..], &changed[end..]);
			let mut clip = original;
			apply_clip(&mut clip, 14082).unwrap();
			assert_eq!(clip, changed);
			patch(&output, &h, 14082).unwrap();
			assert_eq!(std::fs::read(&output).unwrap(), changed);
		}
	}
}
