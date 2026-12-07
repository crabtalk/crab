use crate::audit::{AUDIT_BATCH, CHECK_BATCH, MAX_PAGES, discovery::web_url};
use berm_lang::{Result, caller_storage, now, random, serde, serde_json};
use url::Url;

// A run left unfinished this long starts over on the next call.
const RUN_TTL_MS: u64 = 24 * 60 * 60 * 1000;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(crate = "berm_lang::serde")]
pub(super) struct Input {
    pub pages: Vec<String>,
    pub max: usize,
}

/// The work an audit has left, in the order it runs.
#[derive(Clone, Copy)]
pub(super) enum Stage {
    Discover,
    Check(usize),
    Select,
    Audit(usize),
    Analyze,
    Save,
}

/// One caller's audit of one site, carried across calls in caller storage.
pub(super) struct Run {
    pub id: String,
    pub site: String,
    pub input: Input,
    plan: Option<Vec<String>>,
    checked: usize,
    selection: Option<Vec<String>>,
    audited: usize,
    pub analyzed: bool,
}

type Row = (
    String,
    u64,
    String,
    Option<String>,
    usize,
    Option<String>,
    usize,
    u8,
);

impl Run {
    /// The caller's unfinished audit of `site`, else a new one for `pages`
    /// and `max`.
    pub fn resume(site: &str, pages: Vec<String>, max: Option<usize>) -> Result<Self> {
        let mut site = Url::parse(site)
            .ok()
            .and_then(web_url)
            .ok_or("Provide a public HTTP or HTTPS site URL of at most 512 bytes")?;
        site.set_query(None);
        let site = site.to_string();
        let now = now();
        if let Some((id, started_at, input, plan, checked, selection, audited, analyzed)) =
            caller_storage::rows::<Row>(
                "SELECT run, started_at, input, plan, checked, selection, audited, analysis IS NOT NULL
                 FROM runs WHERE site = ?1",
                &(&site,),
            )?
            .pop()
            && started_at + RUN_TTL_MS > now
        {
            return Ok(Self {
                id,
                site,
                input: serde_json::from_str(&input)?,
                plan: plan.as_deref().map(serde_json::from_str).transpose()?,
                checked,
                selection: selection.as_deref().map(serde_json::from_str).transpose()?,
                audited,
                analyzed: analyzed != 0,
            });
        }
        let mut bytes = [0; 16];
        random(&mut bytes);
        let id: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let input = Input {
            pages,
            max: max.unwrap_or(MAX_PAGES).min(MAX_PAGES),
        };
        caller_storage::rows::<()>(
            "INSERT INTO runs (site, run, started_at, input) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (site) DO UPDATE SET run = excluded.run, started_at = excluded.started_at,
               input = excluded.input, robots = NULL, sitemap_complete = 0, unlisted = NULL,
               analysis = NULL, root_markdown = 0, plan = NULL, checked = 0, selection = NULL,
               audited = 0",
            &(&site, &id, now, serde_json::to_string(&input)?),
        )?;
        Ok(Self {
            id,
            site,
            input,
            plan: None,
            checked: 0,
            selection: None,
            audited: 0,
            analyzed: false,
        })
    }

    pub fn stage(&self) -> Stage {
        let Some(plan) = &self.plan else {
            return Stage::Discover;
        };
        if self.checked < plan.len().div_ceil(CHECK_BATCH) {
            return Stage::Check(self.checked);
        }
        let Some(selection) = &self.selection else {
            return Stage::Select;
        };
        if self.audited < selection.len().div_ceil(AUDIT_BATCH) {
            return Stage::Audit(self.audited);
        }
        if self.analyzed {
            Stage::Save
        } else {
            Stage::Analyze
        }
    }

    /// Check batches done.
    pub fn checked(&self) -> usize {
        self.checked
    }

    /// Audit batches done.
    pub fn audited(&self) -> usize {
        self.audited
    }

    /// The pages this run checks, in order; empty before discovery.
    pub fn plan(&self) -> &[String] {
        self.plan.as_deref().unwrap_or_default()
    }

    /// The pages this run audits, in order; empty before selection.
    pub fn selection(&self) -> &[String] {
        self.selection.as_deref().unwrap_or_default()
    }

    pub fn planned(&mut self, plan: Vec<String>) -> Result<()> {
        caller_storage::rows::<()>(
            "UPDATE runs SET plan = ?2 WHERE site = ?1",
            &(&self.site, serde_json::to_string(&plan)?),
        )?;
        self.plan = Some(plan);
        Ok(())
    }

    pub fn checked_batch(&mut self) -> Result<()> {
        self.checked += 1;
        caller_storage::rows::<()>(
            "UPDATE runs SET checked = ?2 WHERE site = ?1",
            &(&self.site, self.checked),
        )?;
        Ok(())
    }

    pub fn selected(&mut self, selection: Vec<String>) -> Result<()> {
        caller_storage::rows::<()>(
            "UPDATE runs SET selection = ?2 WHERE site = ?1",
            &(&self.site, serde_json::to_string(&selection)?),
        )?;
        self.selection = Some(selection);
        Ok(())
    }

    pub fn audited_batch(&mut self) -> Result<()> {
        self.audited += 1;
        caller_storage::rows::<()>(
            "UPDATE runs SET audited = ?2 WHERE site = ?1",
            &(&self.site, self.audited),
        )?;
        Ok(())
    }
}
