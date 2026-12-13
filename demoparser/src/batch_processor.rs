//! Batch processing utilities for handling in-memory collections
//!
//! Provides bulk insert functionality for master files and DuckDB metadata
//! recalculation for improved performance in batch scenarios.

use anyhow::Result;
use dashmap::DashMap;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::collection_buffer::CollectionBuffer;
use config::AppConfig;
use interface::models::collection::KillCollection;
use interface::models::demo_source::DemoSource;
use kill_collection_master::duckdb::{DuckDBConnections, DuckDBWriter};
use kill_collection_master::master_writer::MasterWriter;

// process_batch_collections_to_masters (CSV) removed.

/// Process a batch of in-memory collections to master files with bulk inserts
/// Returns a list of DuckDB files that were updated
pub fn process_batch_memory_collections_to_masters(
    collections_batch: Vec<Vec<KillCollection>>,
    config: &AppConfig,
    master_file_lock: &Arc<DashMap<PathBuf, Arc<Mutex<()>>>>,
    progress_callback: Option<&dyn Fn(usize, usize)>,
) -> Result<HashSet<PathBuf>> {
    if collections_batch.is_empty() {
        if let Some(callback) = progress_callback {
            callback(1, 1);
        }
        return Ok(HashSet::new());
    }

    // Load the kill_collection_master config
    let master_config = kill_collection_master::config::AppConfig::load()
        .map_err(|e| anyhow::anyhow!("Failed to load master config: {}", e))?;

    // Group collections by (collection_type, folder)
    let mut grouped_collections: HashMap<(String, String), Vec<KillCollection>> = HashMap::new();

    for demo_collections in collections_batch {
        for collection in demo_collections {
            let folder = collection.folder.clone();
            let key = (collection.collection_type.clone(), folder);
            grouped_collections
                .entry(key)
                .or_insert_with(Vec::new)
                .push(collection);
        }
    }

    process_grouped_collections(
        grouped_collections,
        config,
        master_file_lock,
        master_config,
        progress_callback,
    )
}

/// Helper function to process grouped collections to masters
fn process_grouped_collections(
    grouped_collections: HashMap<(String, String), Vec<KillCollection>>,
    config: &AppConfig,
    master_file_lock: &Arc<DashMap<PathBuf, Arc<Mutex<()>>>>,
    _master_config: kill_collection_master::config::AppConfig,
    progress_callback: Option<&dyn Fn(usize, usize)>,
) -> Result<HashSet<PathBuf>> {
    let mut updated_duckdb_files = HashSet::new();
    let total_groups = grouped_collections.len();
    let mut groups_processed = 0;

    // Process each group with a single bulk write
    for ((collection_type, folder), collections) in grouped_collections {
        let master_path = config::storage::database_path(&config.paths.parser_output, &collection_type, &folder);

        let master_writer =
            MasterWriter::new(&master_path.to_string_lossy(), &collection_type, &folder)?;

        // Get lock for this master file
        let entry = master_file_lock
            .entry(master_path.clone())
            .or_insert_with(|| Arc::new(Mutex::new(())));
        let lock = Arc::clone(entry.value());

        // Bulk write all collections for this type/folder in one go (Actually just DuckDB now)
        println!(
            "  Bulk inserting {} {} collections to {}_{}...",
            collections.len(),
            collection_type,
            collection_type,
            folder
        );
        master_writer.write_master_csv(&collections, Some(&lock))?;

        // Track the updated DuckDB file
        let duckdb_path = config::storage::database_path(&config.paths.parser_output, &collection_type, &folder);
        if duckdb_path.exists() {
            updated_duckdb_files.insert(duckdb_path);
        }

        groups_processed += 1;
        if let Some(callback) = progress_callback {
            callback(groups_processed, total_groups);
        }
    }

    Ok(updated_duckdb_files)
}

/// Recalculate metadata for all updated DuckDB files
pub fn recalculate_duckdb_metadata(
    duckdb_files: &HashSet<PathBuf>,
    master_file_lock: &Arc<DashMap<PathBuf, Arc<Mutex<()>>>>,
) -> Result<()> {
    finalize_duckdb_writes(duckdb_files, master_file_lock, HashMap::new())
}

// Each database uses its own DuckDB worker threads. Bound parallelism even when
// importing many folders, and respect the parser pool's lower thread limit.
const MAX_PARALLEL_CATALOGS: usize = 3;
pub(crate) type CatalogConnections = HashMap<PathBuf, DuckDBConnections>;

pub(crate) fn finalize_duckdb_writes(
    duckdb_files: &HashSet<PathBuf>,
    master_file_lock: &Arc<DashMap<PathBuf, Arc<Mutex<()>>>>,
    mut connections: CatalogConnections,
) -> Result<()> {
    use crate::crash_logger;

    if !duckdb_files.is_empty() {
        let message = format!("Recalculating metadata for {} DuckDB files...", duckdb_files.len());
        crash_logger::log_info(&message);
        println!("{message}");
    }
    for path in duckdb_files {
        connections.entry(path.clone()).or_default();
    }

    // Include handles from failed writes. Checkpoint every open database even
    // when metadata for this or a different partition could not be refreshed.
    let mut jobs = connections.into_iter();
    let mut errors = Vec::new();
    while jobs.len() > 0 {
        let batch: Vec<_> = jobs.by_ref().take(MAX_PARALLEL_CATALOGS).collect();
        let results: Vec<_> = batch.into_par_iter().map(|(path, db)| {
            let lock = Arc::clone(master_file_lock.entry(path.clone()).or_default().value());
            let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
            let mut failures = Vec::new();
            if duckdb_files.contains(&path) {
                if let Err(error) = refresh_catalog(&path, &db) {
                    failures.push(format!("Failed to update metadata for {}: {error}", path.display()));
                }
            }
            if let Err(error) = db.checkpoint_and_close() {
                failures.push(format!("DuckDB checkpoint failed: {error}"));
            }
            failures
        }).collect();
        errors.extend(results.into_iter().flatten());
    }
    if !errors.is_empty() {
        let summary = errors.join("; ");
        crash_logger::log_error(&summary);
        anyhow::bail!("{summary}");
    }
    Ok(())
}

fn refresh_catalog(path: &Path, db: &DuckDBConnections) -> Result<()> {
    let (collection_type, folder) = duckdb_identity(path).ok_or_else(|| {
        anyhow::anyhow!("Cannot recover collection type and folder from {}", path.display())
    })?;
    let writer = DuckDBWriter::new(&path.to_string_lossy(), &collection_type, &folder);
    if let Some(conn) = db.get(path) {
        writer.recalculate_metadata_on(conn)?;
    } else {
        writer.recalculate_metadata().map_err(|error| anyhow::anyhow!("{error}"))?;
    }
    println!("  ✓ Metadata updated: {}", path.display());
    Ok(())
}

/// Recover the database partition from `{TYPE}_{folder}.duckdb`.
///
/// Collection types are fixed tokens without underscores, while source-folder names may contain
/// any number of them. Splitting at the first underscore preserves the complete folder identity.
fn duckdb_identity(path: &Path) -> Option<(String, String)> {
    if path.extension()?.to_str()? != "duckdb" { return None; }
    let (kind, folder) = config::storage::database_identity(path)?;
    (!kind.is_empty() && !folder.is_empty()).then_some((kind, folder))
}

/// Add batch collections to the RAM buffer instead of writing to DuckDB immediately
/// This is the new approach for better performance with tickbytick processing
pub fn add_batch_collections_to_buffer(
    collections_batch: Vec<Vec<KillCollection>>,
    buffer: &CollectionBuffer,
    progress_callback: Option<&dyn Fn(usize, usize)>,
) -> Result<()> {
    if collections_batch.is_empty() {
        if let Some(callback) = progress_callback {
            callback(1, 1);
        }
        return Ok(());
    }

    let total_demos = collections_batch.len();
    let mut processed_demos = 0;

    for demo_collections in collections_batch {
        buffer.add_collections(demo_collections);
        processed_demos += 1;

        if let Some(callback) = progress_callback {
            callback(processed_demos, total_demos);
        }
    }

    let total_collections = buffer.len();
    println!("Added {} collections to RAM buffer", total_collections);

    Ok(())
}

/// Write all buffered collections to DuckDB at batch completion
/// This is called after tickbytick processing is complete
pub fn write_buffered_collections_to_duckdb(
    buffer: &CollectionBuffer,
    grouped_demo_sources: &HashMap<(String, String), Vec<DemoSource>>,
    config: &AppConfig,
    master_file_lock: &Arc<DashMap<PathBuf, Arc<Mutex<()>>>>,
    touched_duckdb_files: &Mutex<HashSet<PathBuf>>,
    progress_callback: Option<&dyn Fn(usize, usize)>,
) -> Result<()> {
    write_buffered_collections_in_run(
        buffer,
        grouped_demo_sources,
        config,
        master_file_lock,
        touched_duckdb_files,
        &Mutex::new(CatalogConnections::default()),
        progress_callback,
    )
}

pub(crate) fn write_buffered_collections_in_run(
    buffer: &CollectionBuffer,
    grouped_demo_sources: &HashMap<(String, String), Vec<DemoSource>>,
    config: &AppConfig,
    master_file_lock: &Arc<DashMap<PathBuf, Arc<Mutex<()>>>>,
    touched_duckdb_files: &Mutex<HashSet<PathBuf>>,
    connections: &Mutex<CatalogConnections>,
    progress_callback: Option<&dyn Fn(usize, usize)>,
) -> Result<()> {
    if buffer.is_empty() {
        if let Some(callback) = progress_callback {
            callback(1, 1);
        }
        return Ok(());
    }

    // Get completion stats
    let (completed, total) = buffer.get_completion_stats();
    println!(
        "Writing {} collections to DuckDB ({} with tickbytick data, {} without)...",
        total,
        completed,
        total - completed
    );

    // Get grouped collections from buffer
    let grouped_collections = buffer.get_grouped_collections();
    let grouped_assets = buffer.get_grouped_assets();
    let total_groups = grouped_collections.len();
    let mut groups_processed = 0;
    let mut jobs = grouped_collections.into_iter();
    while jobs.len() > 0 {
        let batch: Vec<_> = jobs.by_ref().take(MAX_PARALLEL_CATALOGS).collect();
        let results: Vec<_> = batch.into_par_iter().map(|(key, collections)| -> Result<()> {
            let (collection_type, folder) = &key;
            let path = config::storage::database_path(&config.paths.parser_output, collection_type, folder);
            let writer = MasterWriter::new(&path.to_string_lossy(), collection_type, folder)?;
            let sources = grouped_demo_sources.get(&key).map(Vec::as_slice).unwrap_or_default();
            let assets = grouped_assets.get(&key).map(Vec::as_slice).unwrap_or_default();

            // Hold the file lock from checkout through return, including on error.
            // The shared map lock never spans a database operation.
            let lock = Arc::clone(master_file_lock.entry(path.clone()).or_default().value());
            let _guard = lock.lock().expect("DuckDB file lock poisoned");
            let mut db = connections.lock().expect("DuckDB connections poisoned")
                .remove(&path).unwrap_or_default();
            let result = writer.write_collections_with_assets_in_run(
                &collections, sources, assets, None, &mut db,
            );
            connections.lock().expect("DuckDB connections poisoned").insert(path.clone(), db);
            result?;
            touched_duckdb_files.lock().expect("touched DuckDB set poisoned").insert(path);
            Ok(())
        }).collect();
        // Progress callbacks run on the caller, including for single-threaded GUIs.
        for result in results {
            result?;
            groups_processed += 1;
            if let Some(callback) = progress_callback {
                callback(groups_processed, total_groups);
            }
        }
    }

    Ok(())
}

/// Persist replay assets and source provenance for an existing catalogue selection without
/// rewriting any `kill_collections` rows or recalculating collection metadata.
pub fn write_buffered_assets_to_duckdb(
    buffer: &CollectionBuffer,
    grouped_demo_sources: &HashMap<(String, String), Vec<DemoSource>>,
    config: &AppConfig,
    master_file_lock: &Arc<DashMap<PathBuf, Arc<Mutex<()>>>>,
    progress_callback: Option<&dyn Fn(usize, usize)>,
) -> Result<()> {
    use interface::models::tick_asset::AssetFormat;

    let mut grouped_collections = buffer.get_grouped_collections();
    let grouped_assets = buffer.get_grouped_assets();
    let mut groups: HashSet<(String, String)> = grouped_assets.keys().cloned().collect();
    groups.extend(grouped_demo_sources.keys().cloned());
    if groups.is_empty() {
        if let Some(callback) = progress_callback {
            callback(1, 1);
        }
        return Ok(());
    }

    let total_groups = groups.len();
    for (index, key) in groups.into_iter().enumerate() {
        let (collection_type, folder) = &key;
        let path = config::storage::database_path(&config.paths.parser_output, collection_type, folder);
        let master_writer = MasterWriter::new(&path.to_string_lossy(), collection_type, folder)?;
        let lock = Arc::clone(master_file_lock.entry(path).or_default().value());
        let sources = grouped_demo_sources.get(&key).map(Vec::as_slice).unwrap_or_default();
        let assets = grouped_assets.get(&key).map(Vec::as_slice).unwrap_or_default();
        println!(
            "  Repairing {}_{}: {} provenance rows, {} replay assets",
            collection_type,
            folder,
            sources.len(),
            assets.len()
        );
        let local_demos: HashSet<_> = assets.iter()
            .filter(|asset| asset.format == AssetFormat::Dem
                && asset.format_version == crate::round_replay::LOCAL_DEM_VERSION)
            .map(|asset| (asset.collection_num, crate::normalized_demo_identity(&asset.demo_name)))
            .collect();
        let mut timelines = grouped_collections.remove(&key).unwrap_or_default();
        timelines.retain(|row| !local_demos.is_empty() && local_demos.contains(
            &(row.collection_num, crate::normalized_demo_identity(&row.demo_name))
        ));
        master_writer.repair_catalog_assets_with_timeline(sources, assets, &timelines, Some(&lock))?;
        if let Some(callback) = progress_callback {
            callback(index + 1, total_groups);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duckdb_identity_preserves_underscores_in_folder() {
        let path = Path::new(r"C:\output\KillCollectionMaster\ACE_2024_01.duckdb");
        assert_eq!(duckdb_identity(path), Some(("ACE".into(), "2024_01".into())));
    }

    #[test]
    fn duckdb_identity_rejects_malformed_names() {
        assert_eq!(duckdb_identity(Path::new("ACE.duckdb")), None);
        assert_eq!(duckdb_identity(Path::new("_folder.duckdb")), None);
        assert_eq!(duckdb_identity(Path::new("ACE_.duckdb")), None);
        assert_eq!(duckdb_identity(Path::new("ACE_folder.csv")), None);
    }

    #[test]
    fn metadata_recalculation_propagates_database_errors() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("ACE_folder_name.duckdb");
        std::fs::write(&database, b"not a DuckDB database").unwrap();

        let good = directory.path().join("DOUBLE_folder_name.duckdb");
        let writer = DuckDBWriter::new(&good.to_string_lossy(), "DOUBLE", "folder_name");
        let mut db = DuckDBConnections::default();
        db.get_or_open(&writer).unwrap().execute_batch(
            "INSERT INTO manifest_info (type, folder, total_demos, demo_base_path)
             VALUES ('DOUBLE', 'folder_name', 99, 'saved/path')",
        ).unwrap();

        let databases = HashSet::from([database, good.clone()]);
        let locks = Arc::new(DashMap::new());
        let handles = HashMap::from([(good.clone(), db)]);
        let error = finalize_duckdb_writes(&databases, &locks, handles).unwrap_err();
        assert!(error.to_string().contains("ACE_folder_name.duckdb"));

        // A failing sibling must not prevent metadata or checkpoint on a healthy file.
        assert!(!good.with_extension("duckdb.wal").exists());
        let conn = duckdb::Connection::open(good).unwrap();
        let row: (i32, String) = conn.query_row(
            "SELECT total_demos, demo_base_path FROM manifest_info", [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).unwrap();
        assert_eq!(row, (0, "saved/path".to_owned()));
    }
}
