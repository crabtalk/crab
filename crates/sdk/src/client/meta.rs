//! `/meta` — what the deployment is, and what it serves.

use crate::{
    account::{billing::PublicPlan, key::KeyDefaults},
    client::{Client, Error},
    system::meta::{Explanation, Metering, VersionInfo},
};
use reqwest::Method;

impl Client {
    /// The version gate: the oldest client this deployment serves, and what it
    /// is running.
    pub async fn version(&self) -> Result<VersionInfo, Error> {
        self.json(self.at(Method::GET, "/meta/version")).await
    }

    pub async fn key_defaults(&self) -> Result<KeyDefaults, Error> {
        self.json(self.at(Method::GET, "/meta/keys")).await
    }

    /// Every plan Cloud sells. A local host returns [`Error::Host`].
    pub async fn plans(&self) -> Result<Vec<PublicPlan>, Error> {
        if self.owner.is_none() {
            return Err(Error::Host(
                "plans require logging in to crab Cloud; run `crab auth login`",
            ));
        }
        self.json(self.at(Method::GET, "/meta/plans")).await
    }

    /// What error code `code` means, as `E0001`.
    pub async fn explain(&self, code: &str) -> Result<Explanation, Error> {
        self.json(self.at(Method::GET, &format!("/meta/errors/{code}")))
            .await
    }

    /// What metering costs a service's owner.
    pub async fn rates(&self) -> Result<Metering, Error> {
        self.json(self.at(Method::GET, "/meta/rates")).await
    }

    /// Whether the deployment is serving, by status code alone: a `503` is
    /// `false`.
    pub async fn health(&self) -> Result<bool, Error> {
        self.probe(self.at(Method::GET, "/meta/health")).await
    }
}
