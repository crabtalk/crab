use crate::{account::Account, period::Window};
use alloc::string::String;
use berm_lang::{
    Result, caller_storage, deny,
    serde::{Deserialize, Serialize},
};
use cloudflare_analytics::traffic::{HOST, Site, Traffic};

const CONNECTION: &str = "cloudflare_connection";
const SETUP: &str =
    "Grant a Cloudflare Analytics Read token for api.cloudflare.com and call connect_cloudflare";

#[derive(Deserialize, Serialize)]
#[serde(crate = "berm_lang::serde")]
pub(crate) struct Cloudflare {
    site: Site,
    secret_id: String,
}

impl Cloudflare {
    pub fn connect(
        account: &Account,
        zone_id: &str,
        hostname: &str,
        secret_id: String,
    ) -> Result<()> {
        let site = Site::new(zone_id, hostname)?;
        account
            .granted_secret(&secret_id, HOST)?
            .ok_or_else(|| deny(SETUP))?;
        caller_storage::set(CONNECTION, &Self { site, secret_id })?;
        Ok(())
    }

    pub fn traffic(account: &Account, window: Window) -> Result<Traffic> {
        let connection = caller_storage::get::<Self>(CONNECTION)?.ok_or_else(|| deny(SETUP))?;
        let secret = account
            .granted_secret(&connection.secret_id, HOST)?
            .ok_or_else(|| deny(SETUP))?;
        connection.site.traffic(secret, window.since, window.until)
    }
}
