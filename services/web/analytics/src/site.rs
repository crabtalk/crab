use alloc::{format, string::String, vec::Vec};
use berm_lang::{Result, Schema, deny, now, rows};
use crabkit::cloudflare_analytics::traffic;
use url::{Host, Url};

/// A website the owner measures.
#[derive(Schema)]
pub struct Site {
    pub domain: String,
    /// When it was added, in Unix seconds.
    pub added_at: u64,
    /// When it was removed, in Unix seconds; a removed site keeps its history
    /// and takes no new hits.
    pub removed_at: Option<u64>,
}

impl Site {
    /// Add `domain`, or measure it again after it was removed.
    pub(crate) fn add(domain: &str) -> Result<Self> {
        let domain = normalize(domain)?;
        rows::<()>(
            "INSERT INTO sites (domain, added_at) VALUES (?1, ?2)
             ON CONFLICT (domain) DO UPDATE SET removed_at = NULL",
            &(&domain, now() / 1000),
        )?;
        Self::find(&domain)?.ok_or_else(|| "The site was not saved".into())
    }

    /// Stop measuring `domain`, keeping what it recorded.
    pub(crate) fn remove(domain: &str) -> Result<Self> {
        let domain = normalize(domain)?;
        rows::<()>(
            "UPDATE sites SET removed_at = ?2 WHERE domain = ?1 AND removed_at IS NULL",
            &(&domain, now() / 1000),
        )?;
        Self::find(&domain)?.ok_or_else(|| deny(&format!("{domain} is not one of the sites")))
    }

    /// Every site, measured or removed, in the order they were added.
    pub(crate) fn all() -> Result<Vec<Self>> {
        Ok(rows::<(String, u64, Option<u64>)>(
            "SELECT domain, added_at, removed_at FROM sites ORDER BY added_at, domain",
            &[(); 0],
        )?
        .into_iter()
        .map(|(domain, added_at, removed_at)| Self {
            domain,
            added_at,
            removed_at,
        })
        .collect())
    }

    fn find(domain: &str) -> Result<Option<Self>> {
        Ok(rows::<Self>(
            "SELECT domain, added_at, removed_at FROM sites WHERE domain = ?1",
            &(domain,),
        )?
        .pop())
    }

    /// `domain`, normalized, when it is a site measured now; refused otherwise.
    pub(crate) fn measured(domain: &str) -> Result<String> {
        let domain = normalize(domain)?;
        match Self::find(&domain)? {
            Some(Self {
                removed_at: None, ..
            }) => Ok(domain),
            _ => Err(deny(&format!("{domain} is not one of the sites measured"))),
        }
    }
}

/// A site's domain: its host, lowercased, without `www.` or a trailing dot.
pub(crate) fn normalize(domain: &str) -> Result<String> {
    let domain = domain.trim();
    let url = if domain.contains("://") {
        Url::parse(domain)
    } else {
        Url::parse(&format!("https://{domain}"))
    }
    .map_err(|_| deny("Use a valid domain name"))?;
    let (Some(Host::Domain(host)), "http" | "https", "", None) =
        (url.host(), url.scheme(), url.username(), url.password())
    else {
        return Err(deny("Use a valid domain name"));
    };
    let host = traffic::hostname(host).ok_or_else(|| deny("Use a valid domain name"))?;
    Ok(match host.strip_prefix("www.") {
        Some(host) => host.into(),
        None => host,
    })
}
