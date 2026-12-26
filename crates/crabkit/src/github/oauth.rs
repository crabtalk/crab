//! OAuth code exchange and the profile it authorizes. The consuming app declares
//! GITHUB_CLIENT_ID and GITHUB_CLIENT_SECRET for github.com; repository tokens are not used.

use crate::github::{api, types::User};
use alloc::format;
use berm_lang::{Result, http};

/// Exchange a code and read its user's profile, without returning or retaining the token.
/// The app must verify OAuth state before calling this function.
pub fn user(code: &str, redirect: &str) -> Result<User> {
    let form = http::form(&[("code", code), ("redirect_uri", redirect)]);
    let token = http::token(
        "GitHub",
        "https://github.com/login/oauth/access_token",
        &format!(
            "{form}&client_id={{secret:GITHUB_CLIENT_ID}}&client_secret={{secret:GITHUB_CLIENT_SECRET}}"
        ),
    )?;
    let profile = api::fetch(
        "GET",
        "https://api.github.com/user",
        &[],
        &format!("Bearer {token}"),
    )?;
    profile.read("GitHub")
}
