use crate::{period::Window, site};
use alloc::{format, string::String};
use berm_lang::{Result, deny, rows};
use cloudflare_analytics::traffic::{Site, Traffic};

/// The deployment's Cloudflare credential, as its `crab.toml` declares it.
const TOKEN: &str = "CLOUDFLARE_TOKEN";

pub(crate) struct Cloudflare;

impl Cloudflare {
    /// What Cloudflare served for `domain` in `window`, from the zone serving
    /// it, found once and kept with the site.
    pub fn traffic(domain: &str, window: Window) -> Result<Traffic> {
        let domain = site::normalize(domain)?;
        let Some((zone,)) =
            rows::<(Option<String>,)>("SELECT zone FROM sites WHERE domain = ?1", &(&domain,))?
                .pop()
        else {
            return Err(deny(&format!("{domain} is not one of the sites")));
        };
        let site = match zone {
            Some(zone) => Site::new(&zone, &domain)?,
            None => {
                let site = Site::find(TOKEN, &domain)
                    .map_err(|error| unset(error.message))?
                    .ok_or_else(|| {
                        deny(&format!(
                            "The Cloudflare token reaches no zone serving {domain}"
                        ))
                    })?;
                rows::<()>(
                    "UPDATE sites SET zone = ?2 WHERE domain = ?1",
                    &(&domain, site.zone_id()),
                )?;
                site
            }
        };
        site.traffic(TOKEN, window.since, window.until)
            .map_err(|error| unset(error.message))
    }
}

/// Cloudflare's refusal of an unset or too narrow token, as a refusal.
fn unset(message: String) -> berm_lang::Error {
    match message.contains(" 401:") || message.contains(" 403:") {
        true => deny(
            "Set the deployment's Cloudflare credential, a token with Zone Read and Analytics Read",
        ),
        false => message.into(),
    }
}
