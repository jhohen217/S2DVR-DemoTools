//! Original demo provenance rows.

use duckdb::{Connection, Result as DuckResult};
use interface::models::demo_source::DemoSource;

/// Upsert inside the caller's transaction. Keeping this transaction-neutral lets collection
/// rows and provenance become durable in one commit.
pub fn upsert_demo_sources(conn: &Connection, sources: &[DemoSource]) -> DuckResult<()> {
    if sources.is_empty() {
        return Ok(());
    }

    // Duplicate canonical names need sequential updates, including the
    // written_at change when a source changes twice within a batch.
    let names: Vec<_> = sources
        .iter()
        .map(|source| interface::utils::parser_utils::canonical_demo_name(&source.demo_name))
        .collect();
    let mut seen = std::collections::HashSet::with_capacity(names.len());
    let batch = if names.iter().all(|name| seen.insert(name)) {
        256
    } else {
        1
    };
    for (sources, names) in sources.chunks(batch).zip(names.chunks(batch)) {
        let values = vec!["(?, ?, ?, ?, ?, CURRENT_TIMESTAMP)"; sources.len()].join(",");
        let mut stmt = conn.prepare_cached(&format!(
            "INSERT INTO demo_sources (demo_name, source_path, size_bytes, modified_ns, map_metadata, written_at)
             VALUES {values}
             ON CONFLICT (demo_name) DO UPDATE SET
                source_path = excluded.source_path,
                size_bytes = excluded.size_bytes,
                modified_ns = excluded.modified_ns,
                map_metadata = excluded.map_metadata,
                written_at = excluded.written_at
             WHERE demo_sources.source_path IS DISTINCT FROM excluded.source_path
                OR demo_sources.size_bytes IS DISTINCT FROM excluded.size_bytes
                OR demo_sources.modified_ns IS DISTINCT FROM excluded.modified_ns
                OR demo_sources.map_metadata IS DISTINCT FROM excluded.map_metadata"
        ))?;
        let params = sources.iter().zip(names).flat_map(|(source, name)| {
            [
                name as &dyn duckdb::ToSql,
                &source.source_path,
                &source.size_bytes,
                &source.modified_ns,
                &source.map_metadata,
            ]
        });
        stmt.execute(duckdb::params_from_iter(params))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::duckdb::schema::initialize_tables;

    #[test]
    fn upsert_replaces_source_identity() {
        let conn = Connection::open_in_memory().unwrap();
        initialize_tables(&conn).unwrap();
        let mut source = DemoSource {
            map_metadata: None,
            demo_name: "match.dem.gz".into(),
            source_path: "D:/one.dem".into(),
            size_bytes: 10,
            modified_ns: 20,
        };
        upsert_demo_sources(&conn, &[source.clone()]).unwrap();
        source.demo_name = "match.dem.zst".into();
        source.source_path = "D:/two.dem.zst".into();
        source.size_bytes = 7;
        upsert_demo_sources(&conn, &[source]).unwrap();
        let stored: (String, i64) = conn
            .query_row(
                "SELECT source_path, size_bytes FROM demo_sources WHERE demo_name = 'match'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(stored, ("D:/two.dem.zst".into(), 7));
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM demo_sources", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1, "transport changes must update one provenance row");
    }

    #[test]
    fn batch_keeps_timestamps_and_applies_aliases_in_order() {
        let conn = Connection::open_in_memory().unwrap();
        initialize_tables(&conn).unwrap();
        let mut rows: Vec<_> = (0..257)
            .map(|n| DemoSource {
                map_metadata: None,
                demo_name: format!("match{n}.dem"),
                source_path: format!("a/{n}"),
                size_bytes: n,
                modified_ns: 5,
            })
            .collect();
        upsert_demo_sources(&conn, &rows).unwrap();
        conn.execute(
            "UPDATE demo_sources SET written_at = TIMESTAMP '2000-01-01'",
            [],
        )
        .unwrap();
        rows[0].size_bytes = 333;
        upsert_demo_sources(&conn, &rows).unwrap();
        let unchanged: i64 = conn
            .query_row(
                "SELECT count(*) FROM demo_sources WHERE written_at = TIMESTAMP '2000-01-01'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(unchanged, 256);
        rows[1].demo_name = "match0.dem.zst".into();
        upsert_demo_sources(&conn, &rows[..2]).unwrap();
        let size: i64 = conn
            .query_row(
                "SELECT size_bytes FROM demo_sources WHERE demo_name='match0'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(size, 1);
    }
}
