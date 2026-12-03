use berm_lang::{Result, Schema, serde_json, tool};
use dataforseo::{KEYWORDS, Market, Month};

/// Volumes are counted in the United States, in English.
const LOCATION: u32 = 2840;
const LANGUAGE: &str = "en";

/// A listed query's monthly Google searches.
#[derive(Debug, Schema)]
pub struct Volume {
    pub query: String,
    /// The average of the last 12 months; none when Google has no figure, or
    /// before the query is first refreshed.
    pub volume: Option<u64>,
    /// Each of the last 12 months, newest first.
    pub monthly: Vec<Month>,
    /// The month, `YYYY-MM`, the figures were asked of DataForSEO; none
    /// before the query is first refreshed.
    pub month: Option<String>,
}

/// Search volumes of the listed queries
///
/// How many times a month Google is searched for each query this deployment
/// lists, in the United States, most searched first. The figures are read
/// from this deployment's own records, refreshed once a month and the day
/// after the list changes.
#[tool(
    access = "public",
    query,
    catalog = "google.keywords.volume",
    prompt = "which of the searches I listed do people type most",
    budget(cpu = 50000, read = 100000, written = 1, memory = 16)
)]
pub fn volumes() -> Result<Vec<Volume>> {
    let mut held = berm_lang::rows::<(String, String, Option<u64>, String)>(
        "SELECT query, month, volume, monthly FROM volumes",
        &[0u8; 0],
    )?;
    let mut volumes = listed()?
        .into_iter()
        .map(|query| -> Result<Volume> {
            Ok(match held.iter().position(|(held, ..)| *held == query) {
                Some(at) => {
                    let (_, month, volume, monthly) = held.swap_remove(at);
                    Volume {
                        query,
                        volume,
                        monthly: serde_json::from_str(&monthly)?,
                        month: Some(month),
                    }
                }
                None => Volume {
                    query,
                    volume: None,
                    monthly: Vec::new(),
                    month: None,
                },
            })
        })
        .collect::<Result<Vec<_>>>()?;
    volumes.sort_by_key(|volume| std::cmp::Reverse(volume.volume));
    Ok(volumes)
}

/// Refresh search volumes
///
/// Ask DataForSEO, in one request, for the listed queries that have no figure
/// from this month.
#[tool(
    cron,
    access = "internal",
    budget(cpu = 100000, read = 2000, written = 2000, memory = 32)
)]
pub fn refresh() -> Result<()> {
    let month: String = search_console::rfc3339(berm_lang::now())[..7].into();
    let fresh =
        berm_lang::rows::<(String,)>("SELECT query FROM volumes WHERE month = ?", &(&month,))?;
    let due: Vec<String> = listed()?
        .into_iter()
        .filter(|query| !fresh.iter().any(|(held,)| held == query))
        .collect();
    if due.is_empty() {
        return Ok(());
    }
    let answered = Market {
        location: LOCATION,
        language: LANGUAGE.into(),
    }
    .volumes(&due)?;
    for query in due {
        let found = answered.iter().find(|volume| volume.keyword == query);
        let monthly = found.map(|volume| &volume.monthly[..]).unwrap_or_default();
        berm_lang::sql(
            "INSERT INTO volumes (query, month, volume, monthly) VALUES (?, ?, ?, ?)
             ON CONFLICT (query) DO UPDATE SET month = excluded.month,
             volume = excluded.volume, monthly = excluded.monthly",
            &serde_json::to_string(&(
                &query,
                &month,
                found.and_then(|volume| volume.volume),
                serde_json::to_string(monthly)?,
            ))?,
        )?;
    }
    Ok(())
}

/// The `queries` var: one query a line, lowercased with its spaces collapsed,
/// each once, at most [`KEYWORDS`].
fn listed() -> Result<Vec<String>> {
    let mut queries: Vec<String> = Vec::new();
    for line in berm_lang::var("queries")?.lines() {
        let query = line
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if !query.is_empty() && !queries.contains(&query) {
            queries.push(query);
        }
    }
    if queries.len() > KEYWORDS {
        return Err(format!(
            "queries lists {} searches, past the {KEYWORDS} one refresh asks",
            queries.len()
        )
        .into());
    }
    Ok(queries)
}
