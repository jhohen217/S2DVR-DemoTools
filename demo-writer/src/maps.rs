//! Resolve stock maps against Valve's compatibility ranges. An explicit install must be readable.
use crate::upgrader::wire::*;
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub type Table = BTreeMap<String, BTreeMap<String, u64>>;
fn installed(dir: &Path) -> Result<Table> {
    let root = if dir.join("csgo").is_dir() {
        dir.join("csgo")
    } else {
        dir.to_owned()
    };
    let index = root.join("pak01_dir.vpk");
    let (entries, start) = read_vpk_directory_filtered(&index, &["txt"])?;
    let entry = entries
        .get("maps/workshop_compatibility_versions.txt")
        .context("no map compatibility table in VPK")?;
    let mut bytes = entry.preload.clone();
    let len = entry.length as usize;
    ensure!(len <= 1024 * 1024, "oversized map table");
    if len > 0 {
        let (path, base) = if entry.archive == 0x7fff {
            (index, start as u64)
        } else {
            (root.join(format!("pak01_{:03}.vpk", entry.archive)), 0)
        };
        let mut file = std::fs::File::open(path)?;
        file.seek(SeekFrom::Start(base + u64::from(entry.offset)))?;
        let pos = bytes.len();
        bytes.resize(pos + len, 0);
        file.read_exact(&mut bytes[pos..])?;
    }
    ensure!(
        crc32fast::hash(&bytes) == entry.crc,
        "map table CRC mismatch"
    );
    Ok(serde_json::from_slice(&bytes)?)
}

pub fn select(table: &Table, map: &str, patch: u32) -> Result<Option<(u32, u64)>> {
    Ok(range(table, map, patch)?.1)
}

fn range(table: &Table, map: &str, patch: u32) -> Result<(Option<u32>, Option<(u32, u64)>)> {
    let mut result = None;
    let mut floor = None;
    for (version, &id) in table.get(map).into_iter().flatten() {
        let digits = version
            .split('.')
            .map(str::parse::<u32>)
            .collect::<Result<Vec<_>, _>>()?;
        let [1, minor, sub, rev] = digits[..] else {
            anyhow::bail!("invalid map version {version}")
        };
        ensure!(
            minor < 100 && sub < 10 && rev < 10 && id != 0,
            "invalid map entry {version}"
        );
        let ceiling = 10000 + minor * 100 + sub * 10 + rev;
        if ceiling < patch {
            floor = Some(floor.unwrap_or(0u32).max(ceiling + 1));
        }
        if patch <= ceiling && result.is_none_or(|(p, _)| ceiling < p) {
            result = Some((ceiling, id));
        }
    }
    Ok((floor, result))
}

pub struct Catalog {
    root: Option<PathBuf>,
    pub versions: Table,
    pub source: &'static str,
}

fn candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(dir) = std::env::var_os("S2DVR_CS2_GAME_DIR").filter(|p| !p.is_empty()) {
        paths.push(dir.into());
    }
    let mut roots = Vec::new();
    if let Some(steam) = std::env::var_os("SteamPath") {
        roots.push(PathBuf::from(steam));
    }
    #[cfg(windows)]
    if let Some(system) = std::env::var_os("SystemRoot") {
        // Use the registered client path even for a nonstandard Steam installation.
        if let Ok(result) =
            std::process::Command::new(PathBuf::from(system).join("System32/reg.exe"))
                .args(["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"])
                .output()
        {
            if let Some((_, path)) = String::from_utf8_lossy(&result.stdout).split_once("REG_SZ") {
                roots.push(PathBuf::from(path.trim()));
            }
        }
    }
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(p) = std::env::var_os(var) {
            roots.push(PathBuf::from(p).join("Steam"));
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(PathBuf::from(home).join(".local/share/Steam"));
    }
    for root in roots {
        let mut libraries = vec![root.clone()];
        if let Ok(text) = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) {
            for line in text.lines() {
                let mut parts = line.split('"');
                if parts.nth(1) == Some("path") {
                    if let Some(p) = parts.nth(1) {
                        libraries.push(PathBuf::from(p.replace("\\\\", "\\")));
                    }
                }
            }
        }
        paths.extend(
            libraries
                .into_iter()
                .map(|p| p.join("steamapps/common/Counter-Strike Global Offensive/game/csgo")),
        );
    }
    paths
}

pub fn automatic() -> &'static Catalog {
    static DEFAULT: OnceLock<Catalog> = OnceLock::new();
    DEFAULT.get_or_init(|| {
        for dir in candidates() {
            if let Ok(versions) = installed(&dir) {
                if !versions.is_empty() {
                    return Catalog {
                        versions,
                        source: "installed",
                        root: Some(dir),
                    };
                }
            }
        }
        Catalog {
            versions: serde_json::from_str(include_str!(
                "../../cs2-demo-upgrade/crates/cli/src/map_versions.json"
            ))
            .expect("bundled map table"),
            source: "bundled-14201",
            root: None,
        }
    })
}

pub fn lookup(dir: Option<&Path>, map: &str, patch: u32) -> Result<Option<(u32, u64)>> {
    match dir {
        Some(root) => select(&installed(root)?, map, patch),
        None => select(&automatic().versions, map, patch),
    }
}

// Optional namespaced protobuf extension added by the converter before offsets are rebuilt.
pub fn original_version(payload: &[u8]) -> Option<(u32, u32)> {
    let bytes = pb_opt_bytes(payload, 51001)
        .ok()??
        .strip_prefix(b"S2MV\x01")?;
    if bytes.len() != 8 {
        return None;
    }
    let patch = u32::from_le_bytes(bytes[..4].try_into().ok()?);
    let build = u32::from_le_bytes(bytes[4..].try_into().ok()?);
    (13948..=14141).contains(&patch).then_some((patch, build))
}

/// A split header is valid only for a converted stock map with the original
/// patch in our marker and a matching Valve compatibility range.
pub fn is_playback_header(payload: &[u8], server: u32) -> Result<bool> {
    let Some((patch, _)) = original_version(payload) else { return Ok(false) };
    if !matches!(server, 14155 | 14201)
        || pb_opt_varint(payload, 2)? != Some(u64::from(patch))
        || pb_opt_bytes(payload, 10)?.is_some_and(|a| !a.is_empty())
    {
        return Ok(false);
    }
    let map = std::str::from_utf8(pb_opt_bytes(payload, 5)?.unwrap_or_default())?;
    Ok(!map.contains('/') && lookup(None, map, patch)?.is_some())
}

// The outer VPK advertises the CRC of the exact nested map archive. This is
// a compatibility asset checksum, not an assertion about the recording server.
fn workshop_crc(map: &str, id: u64) -> Option<u32> {
    let mut roots = Vec::new();
    if let Some(tool) = std::env::var_os("S2DVR_STEAMCMD") {
        if let Some(parent) = Path::new(&tool).parent() {
            roots.push(parent.join("steamapps"));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("S2DVR/SteamCMD/steamapps"));
    }
    if let Some(dir) = &automatic().root {
        if let Some(apps) = dir.ancestors().find(|p| {
            p.file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("steamapps"))
        }) {
            roots.insert(0, apps.to_owned());
        }
    }
    for root in roots {
        let path = root.join(format!("workshop/content/730/{id}/{id}.vpk"));
        if let Ok((index, _)) = read_vpk_directory_filtered(&path, &["vpk"]) {
            if let Some(entry) = index.get(&format!("maps/{map}.vpk")) {
                return Some(entry.crc);
            }
        }
    }
    None
}

pub fn metadata(data: &[u8]) -> Result<serde_json::Value> {
    let mut map = identity(data)?;
    if let Some(history) = crate::history::read(&first_file_header_payload(data)?)? {
        if history.edits.iter().any(|e| e.operation == "map_swap") {
            // Do not use the original map's compatibility range for a retarget.
            map["source_patch"] = serde_json::json!(read_demo_header(data)?.network_protocol);
        }
        map["history"] = history.summary();
    }
    Ok(map)
}
pub(crate) fn identity(data: &[u8]) -> Result<serde_json::Value> {
    let payload = first_file_header_payload(data)?;
    let h = read_demo_header(data)?;
    let (patch, build) = original_version(&payload)
        .unwrap_or((h.network_protocol, h.build_number.unwrap_or_default()));
    let custom =
        h.map_name.contains('/') || pb_opt_bytes(&payload, 10)?.is_some_and(|b| !b.is_empty());
    let (floor, choice) = if custom {
        (None, None)
    } else {
        range(&automatic().versions, &h.map_name, patch)?
    };
    let crc = choice.and_then(|(_, id)| workshop_crc(&h.map_name, id));
    Ok(
        serde_json::json!({"map":h.map_name,"workshop_map_crc32":crc,"source_patch":patch,"source_build":build,
        "addon":pb_opt_bytes(&payload,10)?.and_then(|b|std::str::from_utf8(b).ok()).filter(|s|!s.is_empty()),
        "custom_map":custom,"compatible_from":floor.filter(|_|choice.is_some()),"compatible_through":choice.map(|v|v.0),"workshop_id":choice.map(|v|v.1)}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_or_damaged_marker_never_changes_the_map() {
        assert_eq!(original_version(&pb_pack_bytes(51001, b"S2MV")), None);
        assert_eq!(original_version(&pb_pack_bytes(51001, &[0; 13])), None);
    }

    #[test]
    fn converted_header_recovers_recording_build_and_patch() {
        let mut payload = b"S2MV\x01".to_vec();
        payload.extend_from_slice(&14082u32.to_le_bytes());
        payload.extend_from_slice(&10329u32.to_le_bytes());
        assert_eq!(
            original_version(&pb_pack_bytes(51001, &payload)),
            Some((14082, 10329))
        );
    }
}
