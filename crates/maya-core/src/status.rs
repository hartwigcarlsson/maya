//! Systemets status.

use jiff::Timestamp;

use crate::Database;

/// Vilket program och vilken databas som körs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemStatus {
    pub version: &'static str,
    pub schema_version: i64,
    pub instance_id: String,
    pub created_at: Timestamp,
}

#[derive(Debug, thiserror::Error)]
pub enum StatusError {
    #[error("statusen går inte att läsa ur databasen: {0}")]
    Query(#[from] sqlx::Error),
    #[error("databasen har en ogiltig skapandetid: {0}")]
    CreatedAt(#[from] jiff::Error),
}

/// Läser statusen. Anropas av webben, `/healthz` och MCP.
pub async fn system_status(db: &Database) -> Result<SystemStatus, StatusError> {
    let row = sqlx::query!(
        r#"SELECT instance_id, created_at,
                  (SELECT MAX(version) FROM _sqlx_migrations WHERE success) AS "schema_version!: i64"
           FROM instance"#
    )
    .fetch_one(db.read())
    .await?;

    Ok(SystemStatus {
        version: env!("CARGO_PKG_VERSION"),
        schema_version: row.schema_version,
        instance_id: row.instance_id,
        created_at: row.created_at.parse()?,
    })
}

#[cfg(test)]
mod tests {
    use sqlx::Row;
    use tempfile::tempdir;

    use super::*;

    #[tokio::test]
    async fn system_status_matches_the_database() {
        let before = Timestamp::now();
        let dir = tempdir().unwrap();
        let db = Database::open(dir.path()).await.unwrap();

        let status = system_status(&db).await.unwrap();

        let row = sqlx::query("SELECT instance_id, created_at FROM instance")
            .fetch_one(db.read())
            .await
            .unwrap();
        assert_eq!(status.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(status.schema_version, 3);
        assert_eq!(status.instance_id, row.get::<String, _>(0));
        assert_eq!(status.instance_id.len(), 32);
        assert_eq!(status.created_at.to_string(), row.get::<String, _>(1));
        // Databasen sparar hela sekunder.
        assert!(
            (before.as_second()..=Timestamp::now().as_second())
                .contains(&status.created_at.as_second())
        );
    }
}
