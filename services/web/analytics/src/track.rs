use crate::site::Site;
use alloc::string::String;
use berm_lang::{Result, Schema, client, deny, now, rows};
use url::Url;

#[derive(Schema, Default)]
pub struct Utm {
    pub source: Option<String>,
    pub medium: Option<String>,
    pub campaign: Option<String>,
}

#[derive(Schema)]
pub struct Tracked {
    pub visitor: String,
}

impl Tracked {
    /// Record a page view, or the named event `event`, on a site measured now.
    /// A visitor the page names none of is the host's daily key for the
    /// browser.
    pub fn record(
        domain: &str,
        visitor: Option<String>,
        session: &str,
        path: &str,
        referrer: Option<&str>,
        utm: Utm,
        event: Option<&str>,
    ) -> Result<Self> {
        let domain = Site::measured(domain)?;
        let visitor = match visitor {
            Some(visitor) => visitor,
            None => client()?
                .ok_or_else(|| deny("No visitor ID is available. Supply a visitor ID to track"))?,
        };
        validate_ids(&visitor, session)?;
        if path.len() > 2048 || !path.starts_with('/') {
            return Err(deny("Use a path starting with / and at most 2048 bytes"));
        }
        if referrer.is_some_and(|value| value.len() > 2048) {
            return Err(deny("Referrer must be at most 2048 bytes"));
        }
        if [&utm.source, &utm.medium, &utm.campaign]
            .into_iter()
            .flatten()
            .any(|value| value.len() > 256)
        {
            return Err(deny("UTM fields must be at most 256 bytes each"));
        }
        validate_name(event)?;
        let kind = if event.is_some() { "event" } else { "view" };
        rows::<()>(
            "INSERT INTO hits
             (domain, visitor, session, kind, path, channel, referrer, source, medium, campaign, name, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            &(
                &domain,
                &visitor,
                session,
                kind,
                path,
                channel(&domain, utm.source.as_deref(), referrer),
                referrer,
                utm.source,
                utm.medium,
                utm.campaign,
                event,
                now() / 1000,
            ),
        )?;
        Ok(Self { visitor })
    }
}

/// Record the named event `name` for `visitor` on a site measured now, from
/// the owner's backend. It takes the channel of the visitor's latest hit, or
/// `direct`.
pub(crate) fn event(domain: &str, visitor: &str, session: &str, name: &str) -> Result<()> {
    let domain = Site::measured(domain)?;
    validate_ids(visitor, session)?;
    validate_name(Some(name))?;
    rows::<()>(
        "INSERT INTO hits (domain, visitor, session, kind, channel, name, at)
         VALUES (?1, ?2, ?3, 'event', COALESCE((SELECT channel FROM hits WHERE visitor = ?2
                 ORDER BY at DESC, id DESC LIMIT 1), 'direct'), ?4, ?5)",
        &(&domain, visitor, session, name, now() / 1000),
    )?;
    Ok(())
}

fn validate_ids(visitor: &str, session: &str) -> Result<()> {
    if [visitor, session]
        .iter()
        .any(|value| value.is_empty() || value.len() > 256)
    {
        return Err(deny("Visitor and session IDs must be 1 to 256 bytes"));
    }
    Ok(())
}

fn validate_name(name: Option<&str>) -> Result<()> {
    if name.is_some_and(|name| {
        name.is_empty()
            || name.len() > 64
            || !name.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
            })
    }) {
        return Err(deny(
            "Use an event name of 1 to 64 lowercase letters, digits, underscores or hyphens",
        ));
    }
    Ok(())
}

/// Where a hit came from: its UTM source, else the referring host when it is
/// another site, else `direct`.
pub(crate) fn channel(domain: &str, source: Option<&str>, referrer: Option<&str>) -> String {
    if let Some(source) = source.filter(|source| !source.is_empty()) {
        return source.into();
    }
    if let Some(url) = referrer.and_then(|referrer| Url::parse(referrer).ok())
        && matches!(url.scheme(), "http" | "https")
        && let Some(host) = url.host_str()
    {
        let host = host.trim_end_matches('.');
        let host = host.strip_prefix("www.").unwrap_or(host);
        if host != domain {
            return host.into();
        }
    }
    "direct".into()
}
