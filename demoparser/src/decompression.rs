//! Decompression utilities for handling compressed demo files
//!
//! Supports .gz and .zst compression formats, with async batch decompression
//! for improved performance in parallel processing scenarios.

use anyhow::{anyhow, Result};
use config::AppConfig;
use parser::compression::{read_compressed_demo, Compression};
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::{NamedTempFile, TempDir};
use tokio::task;

/// Represents decompressed files for a batch
#[derive(Debug)]
pub struct BatchDecompressedFiles {
    pub demo_files: Vec<PathBuf>,
    pub decompressed_files: HashMap<PathBuf, PathBuf>,
    pub failed_files: Vec<(PathBuf, String)>,
    pub(crate) scratch: Vec<TempDir>,
}

fn output_dir<'a>(source: &'a Path, dir: Option<&'a Path>) -> Result<&'a Path> {
    let dir = dir
        .or_else(|| source.parent())
        .ok_or_else(|| anyhow!("missing output directory"))?;
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    fs::create_dir_all(dir)?;
    Ok(dir)
}

pub(crate) fn extract_temp(source: &Path, dir: &Path) -> Result<NamedTempFile> {
    let format = Compression::from_path(source)
        .ok_or_else(|| anyhow!("unsupported archive: {}", source.display()))?;
    let mut temp = tempfile::Builder::new().suffix(".dem").tempfile_in(dir)?;
    format.copy_to(fs::File::open(source)?, temp.as_file_mut())?;
    Ok(temp)
}

/// Publish only complete files. Never overwrite a source demo or a competing extraction.
pub fn decompress_file(source: &Path, unzip_dir: Option<&PathBuf>) -> Result<PathBuf> {
    let dir = output_dir(source, unzip_dir.map(PathBuf::as_path))?;
    let target = dir.join(
        source
            .file_stem()
            .ok_or_else(|| anyhow!("missing archive name"))?,
    );
    extract_temp(source, dir)?.persist_noclobber(&target)?;
    Ok(target)
}

pub fn decompress_gz_file(path: &Path, dir: Option<&PathBuf>) -> Result<PathBuf> {
    decompress_file(path, dir)
}

pub fn decompress_zst_file(path: &Path, dir: Option<&PathBuf>) -> Result<PathBuf> {
    decompress_file(path, dir)
}

pub fn decompress_gz_to_memory(path: &Path) -> Result<Vec<u8>> {
    Ok(Compression::Gzip.read(fs::File::open(path)?)?)
}

pub fn decompress_zst_to_memory(path: &Path) -> Result<Vec<u8>> {
    Ok(Compression::Zstd.read(fs::File::open(path)?)?)
}

// Keep the original basename for catalog identities. A private directory per
// input prevents unrelated archives with the same name from sharing a file.
fn extract_batch_file(source: &Path, dir: Option<&Path>) -> Result<(PathBuf, TempDir)> {
    let scratch = tempfile::Builder::new()
        .prefix("s2dvr-")
        .tempdir_in(output_dir(source, dir)?)?;
    let path = decompress_file(source, Some(&scratch.path().to_path_buf()))?;
    Ok((path, scratch))
}

/// Decompress files for a batch in the background
pub async fn decompress_batch_async(
    batch: &[PathBuf],
    config: &AppConfig,
    should_skip_fn: impl Fn(&PathBuf, &AppConfig) -> Result<bool> + Send + Sync + 'static,
    pool: Arc<rayon::ThreadPool>,
    progress_callback: Option<Arc<Box<dyn Fn(String) + Send + Sync>>>,
) -> Result<BatchDecompressedFiles> {
    let batch = batch.to_vec();
    let config = config.clone();
    let results = task::spawn_blocking(move || {
        pool.install(|| {
            batch
                .par_iter()
                .filter_map(|path| {
                    if matches!(should_skip_fn(path, &config), Ok(true)) {
                        return None;
                    }
                    let load = || -> Result<_> {
                        if path
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("dem"))
                        {
                            return Ok((path.clone(), None));
                        }
                        let loaded = if config.paths.ram_unzip {
                            let key = path.to_string_lossy();
                            if interface::demo_cache::get_cached_demo(&key).is_some() {
                                return Ok((path.clone(), None));
                            }
                            interface::demo_cache::cache_demo(
                                key.into_owned(),
                                read_compressed_demo(path)?,
                            );
                            (path.clone(), None)
                        } else {
                            let (file, guard) =
                                extract_batch_file(path, config.paths.unzip_dir.as_deref())?;
                            (file, Some((path.clone(), guard)))
                        };
                        if let Some(callback) = &progress_callback {
                            callback(
                                path.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                            );
                        }
                        Ok(loaded)
                    };
                    Some(load().map_err(|e| (path.clone(), format!("Decompression failed: {e}"))))
                })
                .collect::<Vec<_>>()
        })
    })
    .await?;

    let mut batch = BatchDecompressedFiles {
        demo_files: Vec::with_capacity(results.len()),
        decompressed_files: HashMap::new(),
        failed_files: Vec::new(),
        scratch: Vec::new(),
    };
    for result in results {
        match result {
            Ok((path, origin)) => {
                if let Some((source, guard)) = origin {
                    batch.decompressed_files.insert(path.clone(), source);
                    batch.scratch.push(guard);
                }
                batch.demo_files.push(path);
            }
            Err(failure) => batch.failed_files.push(failure),
        }
    }
    Ok(batch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tick_by_tick::demo_loader::DemoFile;
    use flate2::{write::GzEncoder, Compression as Level};
    use std::io::Write;

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Level::fast());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn gzip_members_are_checked_through_eof_in_memory_and_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("clip.dem.GZ");
        let mut bytes = gzip(b"first");
        bytes.extend(gzip(b"second"));
        fs::write(&archive, &bytes).unwrap();
        assert_eq!(read_compressed_demo(&archive).unwrap(), b"firstsecond");
        assert_eq!(&*demo_writer::map_demo(&archive).unwrap(), b"firstsecond");
        let out = decompress_file(&archive, None).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"firstsecond");
        fs::remove_file(&out).unwrap();
        bytes.pop();
        fs::write(&archive, &bytes).unwrap();
        assert!(read_compressed_demo(&archive).is_err());
        assert!(decompress_file(&archive, None).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn extraction_never_overwrites_or_cleans_up_a_sibling_demo() {
        let dir = tempfile::tempdir().unwrap();
        for ext in ["gz", "zst"] {
            let archive = dir.path().join(format!("match.dem.{ext}"));
            let original = dir.path().join("match.dem");
            fs::write(&original, b"original").unwrap();
            let data = if ext == "gz" {
                gzip(b"archive")
            } else {
                zstd::bulk::compress(b"archive", 1).unwrap()
            };
            fs::write(&archive, data).unwrap();
            assert!(decompress_file(&archive, None).is_err());
            let (left, right) = rayon::join(
                || extract_batch_file(&archive, None),
                || extract_batch_file(&archive, None),
            );
            let (a, ga) = left.unwrap();
            let (b, gb) = right.unwrap();
            assert_ne!(a, b);
            drop(ga);
            assert!(!a.exists());
            assert_eq!(fs::read(&b).unwrap(), b"archive");
            drop(gb);
            assert!(!b.exists());
            assert_eq!(fs::read(&original).unwrap(), b"original");
        }
    }

    #[test]
    fn mapped_extractions_have_independent_lifetimes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.dem.gz");
        fs::write(&path, gzip(&[42; 2048])).unwrap();
        let load = || DemoFile::load(path.to_str().unwrap(), Some(dir.path())).unwrap();
        let a = load();
        let b = load();
        assert_ne!(a.temp_path, b.temp_path);
        let temp = a.temp_path.clone().unwrap();
        drop(a);
        assert!(!temp.exists());
        assert_eq!(b.data(), &[42; 2048]);
        drop(b);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
