use crate::{
    Denied, deny,
    env::Env,
    host::{self, Host},
    state::service,
};
use axum::{http::StatusCode, response::Response};
use berm::database;
use rusqlite::{Connection, params};
use tempfile::NamedTempFile;
use tokio::task;

impl<E: Env> Host<E> {
    pub async fn export_caller(&self, id: &str) -> Result<Response, Denied> {
        crate::api::serve::sqlite_file(self.caller_storage.export(id).await?, id).await
    }

    pub async fn delete_caller(&self, id: &str) -> Result<(), Denied> {
        Ok(self.caller_storage.delete(id).await?)
    }

    pub async fn export(&self, service: &str) -> Result<NamedTempFile, Denied> {
        let _held = self.deploying.hold(service).await;
        let (scope, name) = host::split(service);
        if service::row(&self.store, scope, name).await?.is_none() {
            return Err(deny(
                StatusCode::NOT_FOUND,
                "The service and its data are no longer available",
            )
            .explained(Denied::DATA_UNAVAILABLE));
        }
        let database = self.databases.path(service);
        let (file, exists) = task::spawn_blocking(move || {
            NamedTempFile::new().map(|file| (file, database.exists()))
        })
        .await
        .map_err(anyhow::Error::from)?
        .map_err(|error| deny(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
        let path = file.path().to_owned();
        let result = if exists {
            self.databases
                .get(service)
                .map_err(|error| deny(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?
                .export(path)
                .await
        } else {
            let (scope, name) = host::split(service);
            let (scope, name) = (scope.to_owned(), name.to_owned());
            self.store
                .read(move |conn| {
                    let mut target = Connection::open(path)?;
                    target.execute_batch(database::STATE_SCHEMA)?;
                    let tx = target.transaction()?;
                    let mut read = conn.prepare(
                        "SELECT key, value FROM service_state WHERE scope = ?1 AND name = ?2",
                    )?;
                    let mut rows = read.query(params![scope, name])?;
                    while let Some(row) = rows.next()? {
                        tx.execute(
                            "INSERT INTO _berm_state(key,value) VALUES(?1,?2)",
                            params![row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?],
                        )?;
                    }
                    tx.commit()
                })
                .await
        };
        result.map_err(|error| deny(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
        Ok(file)
    }
}
