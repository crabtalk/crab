use crate::audit::{
    report::Report,
    run::{Run, Stage},
};
use berm_lang::{Result, Schema, deadline, tool};
use std::collections::BTreeSet;

mod check;
mod discovery;
mod markdown;
mod page;
mod report;
mod run;

const MAX_PAGES: usize = 1_000;
const AUDIT_BATCH: usize = 10;
const MAX_CHECKED: usize = 1_000;
const CHECK_BATCH: usize = 40;
const MAX_URL_BYTES: usize = 512;
const CHECK_TIMEOUT: u64 = 1_800;
const FINISH_BUDGET_MS: u64 = 12_000;
// Milliseconds of CPU one call spends on stages, of its 100: each stage's cost
// is what it used on the 1,000-page fixture with every page changed
// (2026-12-04).
const CALL_WORK: u64 = 70;

impl Stage {
    fn cost(self) -> u64 {
        match self {
            Self::Discover => 5,
            Self::Check(_) => 10,
            Self::Select => 2,
            Self::Audit(_) => 1,
            Self::Analyze => 60,
            Self::Save => 6,
        }
    }
}

#[derive(Schema)]
pub(crate) struct Progress {
    /// The finished audit; absent while work remains.
    report: Option<Report>,
    /// Pages checked so far of those this run checks.
    checked: usize,
    /// Pages audited so far of those this run audits; zero before selection.
    audited: usize,
}

/// Audit site SEO
///
/// Checks up to 1,000 sitemap pages, audits the changed ones and reports what
/// is new or fixed since the last audit. One call does part of the work:
/// while `report` is absent, call again with the same site to continue.
#[tool(
    access = "public",
    catalog = "web.seo",
    prompt = "audit every page of https://example.com for SEO problems and tell me what changed since last time",
    budget(cpu = 100000, read = 1000000, written = 101000, memory = 128)
)]
pub(crate) fn audit(
    /// Absolute HTTP or HTTPS URL. A path limits the audit to that section.
    site: String,
    /// Sitemap URLs known to have changed. Pending URLs in this list go first.
    pages: Option<Vec<String>>,
    /// Maximum pages to audit. Defaults to 1,000 and is capped at 1,000.
    max: Option<usize>,
) -> Result<Progress> {
    let mut run = Run::resume(&site, pages.unwrap_or_default(), max)?;
    let mut spent = 0;
    loop {
        let stage = run.stage();
        if spent > 0 && (spent + stage.cost() > CALL_WORK || deadline() <= FINISH_BUDGET_MS) {
            return Ok(Progress {
                report: None,
                checked: (run.checked() * CHECK_BATCH).min(run.plan().len()),
                audited: (run.audited() * AUDIT_BATCH).min(run.selection().len()),
            });
        }
        spent += stage.cost();
        match stage {
            Stage::Discover => {
                let plan = discovery::discover(&run)?;
                run.planned(plan)?;
            }
            Stage::Check(batch) => {
                let urls = &run.plan()[batch * CHECK_BATCH..];
                check::check(&run.site, &urls[..urls.len().min(CHECK_BATCH)])?;
                run.checked_batch()?;
            }
            Stage::Select => {
                let selection = page::select(&run)?;
                run.selected(selection)?;
            }
            Stage::Audit(batch) => {
                let urls = &run.selection()[batch * AUDIT_BATCH..];
                let urls = &urls[..urls.len().min(AUDIT_BATCH)];
                let plan: BTreeSet<&str> = run.plan().iter().map(String::as_str).collect();
                let checked: Vec<&str> = urls
                    .iter()
                    .map(String::as_str)
                    .filter(|url| plan.contains(url))
                    .collect();
                page::batch(&run, urls, &checked)?;
                run.audited_batch()?;
            }
            Stage::Analyze => {
                report::analyze(&run)?;
                run.analyzed = true;
            }
            Stage::Save => {
                let report = report::save(&run)?;
                return Ok(Progress {
                    checked: report.checked,
                    audited: report.audited,
                    report: Some(report),
                });
            }
        }
    }
}
