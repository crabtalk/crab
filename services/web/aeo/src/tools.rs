use crate::{
    audit,
    report::{Audits, CheckName, Failed, Listed, Report, Stored},
};
use berm_lang::{Result, rows, serde_json, tool};
use std::collections::{BTreeMap, BTreeSet};
use url::Host;

/// How long a domain's audit answers before the site is read again.
const FRESH: u64 = 10 * 60 * 1000;
const PAGE: u32 = 50;
const MAX_PAGE: u32 = 200;

/// The audits of the domains `?1`, a JSON array, that failed the check of bit
/// `?2`, each when given.
const MATCHED: &str = "(?1 IS NULL OR domain IN (SELECT value FROM json_each(?1)))
             AND (?2 IS NULL OR (passed >> ?2) & 1 = 0)";

/// Audit a site for agents
///
/// Score a site on nine checks of whether AI crawlers and agents can reach
/// and read it: robots.txt, sitemaps, llms.txt, Link headers, five sample
/// pages, agent discovery files and an MCP server, each with the issues it
/// found. A domain audited in the last ten minutes answers that audit. On
/// `crabtalk/aeo`, the result is served at
/// `https://crabtalk.ai/use-cases/agent-readiness/<domain>`.
#[tool(
    access = "public",
    catalog = "ai-search.readiness",
    prompt = "score stripe.com for AI crawlers and agents",
    prompt = "audit example.com for answer engines and tell me what to fix first",
    budget(cpu = 500000, read = 10, written = 10, memory = 128)
)]
pub fn audit(
    /// The site's domain, such as `example.com`, or an HTTP or HTTPS URL; the
    /// audit starts from its home page.
    site: String,
) -> Result<Report> {
    let now = berm_lang::now();
    let given = audit::domain(&audit::home(&site)?);
    if let Some((report,)) = rows::<(String,)>(
        "SELECT report FROM audits WHERE domain = ?1 AND audited_at > ?2",
        &(&given, now.saturating_sub(FRESH)),
    )?
    .pop()
    {
        let mut report: Report = serde_json::from_str(&report)?;
        report.cached = true;
        return Ok(report);
    }
    let report = Report::audit(&site, now)?;
    let public = url::Url::parse(&report.site)
        .ok()
        .is_some_and(|url| matches!(url.host(), Some(Host::Domain(host)) if host.contains('.')));
    if public {
        rows::<()>(
            "INSERT INTO audits (domain, score, passed, report, audited_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (domain) DO UPDATE SET score = excluded.score, passed = excluded.passed,
             report = excluded.report, audited_at = excluded.audited_at",
            &(
                &report.domain,
                report.score.passed,
                report
                    .checks
                    .iter()
                    .filter(|check| check.passed)
                    .fold(0u32, |bits, check| bits | 1 << check.check as u32),
                serde_json::to_string(&report)?,
                report.audited_at,
            ),
        )?;
    }
    Ok(report)
}

/// Read a site's stored audit
///
/// A domain's latest audit of any age, without reading the site again; how
/// many stored audits scored lower; and how many passed each of 0 to 9
/// checks. None for a domain never audited. On `crabtalk/aeo`, the same
/// audit is served at
/// `https://crabtalk.ai/use-cases/agent-readiness/<domain>`.
#[tool(
    query,
    access = "anonymous",
    catalog = "ai-search.readiness",
    prompt = "show the last agent readiness audit of example.com",
    budget(cpu = 100000, read = 10000, written = 1, memory = 32)
)]
pub fn report(
    /// The site's domain, such as `example.com`, or an HTTP or HTTPS URL.
    site: String,
) -> Result<Option<Stored>> {
    let domain = audit::domain(&audit::home(&site)?);
    let Some((report,)) =
        rows::<(String,)>("SELECT report FROM audits WHERE domain = ?1", &(&domain,))?.pop()
    else {
        return Ok(None);
    };
    let report: Report = serde_json::from_str(&report)?;
    let mut scores = vec![0u32; CheckName::ALL.len() + 1];
    for (score, count) in rows::<(usize, u32)>(
        "SELECT score, count(*) FROM audits GROUP BY score",
        &[(); 0],
    )? {
        if let Some(slot) = scores.get_mut(score) {
            *slot = count;
        }
    }
    let below = scores[..usize::from(report.score.passed)].iter().sum();
    Ok(Some(Stored {
        of: scores.iter().sum(),
        below,
        scores,
        report,
    }))
}

/// Query the stored audits
///
/// The latest audit of each domain audited, highest score first, with how
/// many failed each check. `domains` keeps only those domains, such as a
/// list of companies, and `failing` only the audits that failed a check.
#[tool(
    query,
    access = "public",
    catalog = "ai-search.readiness",
    prompt = "how many of these companies' sites have no llms.txt",
    prompt = "which sites score best for AI agents",
    budget(cpu = 100000, read = 20000, written = 1, memory = 32)
)]
pub fn audits(
    /// Domains or URLs to keep.
    domains: Option<Vec<String>>,
    /// Keep only the audits that failed this check.
    failing: Option<CheckName>,
    /// The `next` of the page before.
    after: Option<String>,
    /// Audits a page, 1 to 200. Defaults to 50.
    limit: Option<u32>,
) -> Result<Audits> {
    let wanted = domains
        .map(|domains| {
            domains
                .iter()
                .map(|given| Ok(audit::domain(&audit::home(given)?)))
                .collect::<Result<BTreeSet<String>>>()
        })
        .transpose()?;
    let list = wanted.as_ref().map(serde_json::to_string).transpose()?;
    let bit = failing.map(|check| check as u32);
    let limit = limit.unwrap_or(PAGE).clamp(1, MAX_PAGE);
    let (score, domain) = match after.as_deref().map(|after| after.split_once(':')) {
        None => (u8::MAX as u32 + 1, String::new()),
        Some(Some((score, domain))) => (
            score
                .parse()
                .map_err(|_| "Pass `after` as a page's `next`")?,
            domain.to_owned(),
        ),
        Some(None) => return Err("Pass `after` as a page's `next`".into()),
    };
    let failed_sums: Vec<String> = CheckName::ALL
        .iter()
        .map(|&check| format!("sum((passed >> {}) & 1 = 0)", check as u32))
        .collect();
    // The audits matched at each score, highest first: how many, how many
    // scored higher, and how many failed each check.
    let mut count = 0;
    let mut total = 0;
    let mut failed = vec![0u32; CheckName::ALL.len()];
    let mut higher = BTreeMap::<u32, u32>::new();
    for counts in rows::<Vec<u32>>(
        &format!(
            "SELECT score, count(*), {} FROM audits WHERE {MATCHED}
             GROUP BY score ORDER BY score DESC",
            failed_sums.join(", "),
        ),
        &(&list, bit),
    )? {
        let [score, audits, ref missed @ ..] = counts[..] else {
            continue;
        };
        higher.insert(score, count);
        count += audits;
        total += score * audits;
        for (failed, missed) in failed.iter_mut().zip(missed) {
            *failed += missed;
        }
    }
    let average = (count > 0).then(|| f64::from(total) / f64::from(count));

    let missing = match &wanted {
        Some(wanted) => {
            let stored: BTreeSet<String> = rows::<(String,)>(
                "SELECT domain FROM audits WHERE domain IN (SELECT value FROM json_each(?1))",
                &(&list,),
            )?
            .into_iter()
            .map(|(domain,)| domain)
            .collect();
            wanted
                .iter()
                .filter(|domain| !stored.contains(*domain))
                .cloned()
                .collect()
        }
        None => Vec::new(),
    };

    let mut audits: Vec<Listed> = rows::<(String, u8, u64)>(
        &format!(
            "SELECT domain, score, audited_at FROM audits
             WHERE {MATCHED} AND (score < ?3 OR (score = ?3 AND domain > ?4))
             ORDER BY score DESC, domain LIMIT ?5",
        ),
        &(&list, bit, score, &domain, limit + 1),
    )?
    .into_iter()
    .map(|(domain, score, audited_at)| Listed {
        rank: higher.get(&u32::from(score)).copied().unwrap_or_default() + 1,
        domain,
        score,
        audited_at,
    })
    .collect();
    let next = (audits.len() > limit as usize)
        .then(|| {
            audits.truncate(limit as usize);
            audits
                .last()
                .map(|last| format!("{}:{}", last.score, last.domain))
        })
        .flatten();
    Ok(Audits {
        count,
        missing,
        average,
        failed: CheckName::ALL
            .iter()
            .zip(failed)
            .map(|(&check, failed)| Failed { check, failed })
            .collect(),
        audits,
        next,
    })
}
