//! A remix's var values, in the `vars` column of `services`.

use crate::state::store::Store;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};

/// The value `scope/name`'s remix sets for `var`, `None` when it sets none.
pub(crate) async fn read(
    store: &Store,
    scope: &str,
    name: &str,
    var: String,
) -> Result<Option<String>> {
    let (scope, name) = (scope.to_owned(), name.to_owned());
    store
        .read(move |conn| {
            conn.prepare_cached(
                "SELECT json_extract(vars, '$.' || ?3) FROM services
                  WHERE scope = ?1 AND name = ?2",
            )?
            .query_row(params![scope, name, var], |row| {
                row.get::<_, Option<String>>(0)
            })
            .optional()
            .map(Option::flatten)
        })
        .await
}
