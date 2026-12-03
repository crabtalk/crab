//! GitHub and Google, through `berm.http.fetch`: an authorization code
//! exchanged for an access token with the client credentials in the
//! service's secrets, and the identity that token reads.

use crate::Identity;
use alloc::{
    borrow::ToOwned,
    format,
    string::{String, ToString},
    vec::Vec,
};
use berm_lang::{
    Result, http,
    serde::{Deserialize, de::DeserializeOwned},
};
use github::oauth;

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct GoogleUser {
    sub: String,
    name: Option<String>,
    email: Option<String>,
    email_verified: Option<bool>,
    picture: Option<String>,
}

impl Identity {
    /// The GitHub identity `code` was granted for.
    pub fn github(code: &str, redirect: &str) -> Result<Self> {
        let user = oauth::user(code, redirect)?;
        Ok(Self {
            provider: "github".to_owned(),
            subject: user.id.to_string(),
            name: user.name.or(Some(user.login)),
            email: user.email,
            avatar: user.avatar_url,
        })
    }

    /// The Google identity `code` was granted for.
    pub fn google(code: &str, redirect: &str, verifier: Option<&str>) -> Result<Self> {
        let mut fields = Vec::from([
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect),
        ]);
        if let Some(verifier) = verifier {
            fields.push(("code_verifier", verifier));
        }
        let form = http::form(&fields);
        let access = http::token(
            "Google",
            "https://oauth2.googleapis.com/token",
            &format!(
                "{form}&client_id={{secret:GOOGLE_CLIENT_ID}}&client_secret={{secret:GOOGLE_CLIENT_SECRET}}"
            ),
        )?;
        let user: GoogleUser = get(
            "Google",
            "https://openidconnect.googleapis.com/v1/userinfo",
            &[("Authorization", &format!("Bearer {access}"))],
        )?;
        Ok(Self {
            provider: "google".to_owned(),
            subject: user.sub,
            name: user.name,
            email: user.email.filter(|_| user.email_verified == Some(true)),
            avatar: user.picture,
        })
    }
}

/// What `provider` answers a `GET` of `url`, read as `T`.
fn get<T: DeserializeOwned>(provider: &str, url: &str, headers: &[(&str, &str)]) -> Result<T> {
    let response = http::fetch("GET", url, headers, b"")?;
    if !response.is_success() {
        return Err(format!("{provider} answered {} for the user", response.status).into());
    }
    response
        .json()
        .map_err(|_| format!("{provider} answered a user this service cannot read").into())
}
