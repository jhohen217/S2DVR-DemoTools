use duckdb::{params, Connection, Result as DuckResult};

/// Recalculate all metadata tables from the kill_collections data
pub fn recalculate_metadata(
    db_path: &str,
    collection_type: &str,
    folder: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::open(db_path)?;

    // CRITICAL FIX: Initialize tables if they don't exist
    // This prevents crashes when recalculating metadata on newly created DuckDB files
    super::schema::initialize_tables(&conn)?;

    recalculate_metadata_on(&conn, collection_type, folder)?;
    println!("Recalculated metadata for DuckDB: {}", db_path);
    Ok(())
}

pub(super) fn recalculate_metadata_on(
    conn: &Connection,
    collection_type: &str,
    folder: &str,
) -> DuckResult<()> {
    let tx = conn.unchecked_transaction()?;
    update_manifest_info(&tx, collection_type, folder)?;
    update_map_totals(&tx, collection_type)?;
    update_weapon_totals(&tx, collection_type)?;
    tx.commit()
}

/// Update manifest info by recalculating from the database
pub fn update_manifest_info(
    conn: &Connection,
    collection_type: &str,
    folder: &str,
) -> DuckResult<()> {
    // Keep an existing source directory and propagate any insertion error.
    conn.execute(
        "INSERT INTO manifest_info
            (type, folder, total_collections, total_demos, unique_steam_ids, demo_base_path, last_updated)
         SELECT ?, ?, COUNT(*), COUNT(DISTINCT demo_name), COUNT(DISTINCT steam_id), '', ?
         FROM kill_collections WHERE type = ?
         ON CONFLICT (type, folder) DO UPDATE SET
            total_collections = excluded.total_collections,
            total_demos = excluded.total_demos,
            unique_steam_ids = excluded.unique_steam_ids,
            last_updated = excluded.last_updated",
        params![collection_type, folder, chrono::Utc::now().to_rfc3339(), collection_type],
    )?;

    Ok(())
}

/// Update map totals by recalculating from the database
pub fn update_map_totals(conn: &Connection, collection_type: &str) -> DuckResult<()> {
    conn.execute("DELETE FROM map_totals", [])?;
    conn.execute(
        "INSERT INTO map_totals (map_name, count)
            SELECT map_name, COUNT(*) as count
            FROM kill_collections
            WHERE type = ?
            GROUP BY map_name",
        params![collection_type],
    )?;
    Ok(())
}

/// Update weapon totals by recalculating from the database
pub fn update_weapon_totals(conn: &Connection, collection_type: &str) -> DuckResult<()> {
    conn.execute("DELETE FROM weapon_totals", [])?;

    // Count every nonempty token but only one exclusive use per collection.
    // Empty tokens still disqualify otherwise exclusive lists, e.g. "a;".
    conn.execute(
        "INSERT INTO weapon_totals (weapon, count, exclusive_count)
         WITH lists AS (
             SELECT string_split(weapons, ';') AS items
             FROM kill_collections WHERE type = ? AND weapons <> ''
         ), expanded AS (
             SELECT unnest(items) AS weapon, generate_subscripts(items, 1) AS pos,
                    list_unique(items) = 1 AS sole
             FROM lists
         )
         SELECT weapon, count(*), count(*) FILTER (WHERE sole AND pos = 1)
         FROM expanded WHERE weapon <> '' GROUP BY weapon",
        params![collection_type],
    )?;
    Ok(())
}

#[test]
fn totals_count_occurrences_and_exclusive_collections_separately() {
    let conn = Connection::open_in_memory().unwrap();
    super::schema::initialize_tables(&conn).unwrap();
    conn.execute_batch(
        "INSERT INTO kill_collections (steam_id, demo_name, round, type, weapons)
        VALUES ('1','m',1,'ACE','a;a'), ('1','m',2,'ACE','a;b'),
               ('1','m',3,'ACE','b;'), ('1','m',4,'ACE',''),
               ('1','m',5,'QUAD','c'), ('1','m',6,'ACE','b')",
    )
    .unwrap();
    update_weapon_totals(&conn, "ACE").unwrap();
    let rows: Vec<(String, i32, i32)> = conn
        .prepare("SELECT weapon, count, exclusive_count FROM weapon_totals ORDER BY weapon")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<DuckResult<_>>()
        .unwrap();
    assert_eq!(rows, [("a".into(), 3, 1), ("b".into(), 3, 1)]);
}
