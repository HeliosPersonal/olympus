//! The capability catalogue filled from client probes.

use async_trait::async_trait;
use olympus_app::{
    agent::ports::{CapabilityCatalogue, CatalogueEntry, CatalogueError},
    execution::AdapterError,
};
use olympus_domain::{
    agent_contract::{ClientKind, ClientProbe, ProbeSource},
    clock::SharedClock,
};
use serde_json::Value;
use sqlx::{PgPool, Row};

use crate::ids::new_id;

pub struct PgCapabilityCatalogue {
    pool: PgPool,
    clock: SharedClock,
}

impl PgCapabilityCatalogue {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn adapter(error: impl Into<AdapterError>) -> CatalogueError {
    CatalogueError(error.into())
}

#[async_trait]
impl CapabilityCatalogue for PgCapabilityCatalogue {
    async fn store(
        &self,
        client: ClientKind,
        probe: &ClientProbe,
        source: ProbeSource,
    ) -> Result<(), CatalogueError> {
        sqlx::query("INSERT INTO olympus.capability_catalogue (id,client,client_version,features,models,probe_source,probed_at) VALUES ($1,$2,$3,$4,$5,$6,$7)")
            .bind(new_id())
            .bind(client.as_str())
            .bind(&probe.client_version)
            .bind(serde_json::to_value(&probe.features).map_err(adapter)?)
            .bind(serde_json::to_value(&probe.models).map_err(adapter)?)
            .bind(source.as_str())
            .bind(self.clock.now())
            .execute(&self.pool)
            .await
            .map_err(adapter)?;
        Ok(())
    }

    async fn current(&self, client: ClientKind) -> Result<Option<CatalogueEntry>, CatalogueError> {
        let row = sqlx::query("SELECT client_version,features,models,probe_source,probed_at FROM olympus.capability_catalogue WHERE client=$1 ORDER BY seq DESC LIMIT 1")
            .bind(client.as_str())
            .fetch_optional(&self.pool)
            .await
            .map_err(adapter)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let features: Value = row.try_get("features").map_err(adapter)?;
        let models: Value = row.try_get("models").map_err(adapter)?;
        let source: String = row.try_get("probe_source").map_err(adapter)?;
        Ok(Some(CatalogueEntry {
            client,
            probe: ClientProbe {
                client_version: row.try_get("client_version").map_err(adapter)?,
                features: serde_json::from_value(features).map_err(adapter)?,
                models: serde_json::from_value(models).map_err(adapter)?,
            },
            source: serde_json::from_value(Value::String(source)).map_err(adapter)?,
            probed_at: row.try_get("probed_at").map_err(adapter)?,
        }))
    }
}
