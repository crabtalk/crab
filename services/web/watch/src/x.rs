//! X profiles, watched as pages at `https://x.com/{handle}` and read through
//! FxEmbed's public API, `api.fxtwitter.com`: x.com and that API answer no
//! crawler, so a profile is fetched as an API client, outside the crawl.

use crate::store;
use berm_lang::{
    CallError,
    http::{self, Request},
    serde_json::Value,
};
use url::Url;

/// The site every profile is read from, and kept under.
pub const DOMAIN: &str = "api.fxtwitter.com";

/// The most profiles a `check` fetches.
const BATCH: u64 = 20;

/// Bytes of FxEmbed's answer read.
const BYTES: usize = 64 << 10;

/// The first path segments x.com uses for its own pages, never a handle.
const PATHS: &[&str] = &[
    "compose",
    "explore",
    "hashtag",
    "home",
    "i",
    "intent",
    "login",
    "messages",
    "notifications",
    "privacy",
    "search",
    "settings",
    "share",
    "signup",
    "tos",
];

/// The profile `url` names on x.com or twitter.com, as `https://x.com/{handle}`
/// with the handle lowercased.
pub fn profile(url: &Url) -> Option<String> {
    let host = url.host_str()?.to_ascii_lowercase();
    let host = host
        .strip_prefix("www.")
        .or_else(|| host.strip_prefix("mobile."))
        .unwrap_or(&host);
    if !matches!(host, "x.com" | "twitter.com") {
        return None;
    }
    let handle = url.path().trim_matches('/');
    let handle = handle.strip_prefix('@').unwrap_or(handle);
    let valid = (1..=15).contains(&handle.len())
        && handle
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    let handle = handle.to_ascii_lowercase();
    (valid && !PATHS.contains(&handle.as_str())).then(|| format!("https://x.com/{handle}"))
}

/// Fetch the profiles watched and not fetched since `due`, or failed before
/// `retry`, up to [`BATCH`], and save each as a version when it changed.
/// Answers whether others are due.
pub fn refresh(due: u64, retry: u64, agent: &str, timeout: u64) -> Result<bool, CallError> {
    let urls = store::profiles(due, retry, BATCH + 1)?;
    let more = urls.len() as u64 > BATCH;
    let urls = &urls[..urls.len().min(BATCH as usize)];
    if urls.is_empty() {
        return Ok(false);
    }
    let apis: Vec<String> = urls
        .iter()
        .map(|url| format!("https://api.fxtwitter.com/2/profile/{}", handle(url)))
        .collect();
    let headers = [("User-Agent", agent), ("Accept", "application/json")];
    let requests: Vec<Request<'_>> = apis
        .iter()
        .map(|api| Request {
            method: "GET",
            url: api,
            headers: &headers,
            body: b"",
            timeout: Some(timeout),
            limit: Some(BYTES),
        })
        .collect();
    let answers = http::fetch_all(&requests)?;
    let now = berm_lang::now();
    for (url, answer) in urls.iter().zip(answers) {
        let read = answer
            .map_err(|error| String::from(error.message()))
            .and_then(|response| match response.status {
                200 => response
                    .json::<Value>()
                    .map_err(|error| format!("FxEmbed answered unreadable JSON: {error}")),
                404 => Err(String::from("no such account")),
                status => Err(match response.header("location") {
                    Some(location) => format!("FxEmbed answered HTTP {status}, to {location}"),
                    None => format!(
                        "FxEmbed answered HTTP {status}: {}",
                        String::from_utf8_lossy(&response.body[..response.body.len().min(200)])
                    ),
                }),
            })
            .and_then(|body| {
                Profile::of(&body).ok_or_else(|| format!("FxEmbed answered no profile: {body}"))
            });
        match read {
            Ok(profile) => {
                store::fetched(url, now, None)?;
                store::save(url, &profile.title(), "", &profile.markdown(), now)?;
            }
            Err(error) => store::fetched(url, now, Some(&error))?,
        }
    }
    Ok(more)
}

/// The handle of a profile URL [`profile`] answered.
fn handle(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or_default()
}

/// What a profile is kept as.
struct Profile {
    name: String,
    handle: String,
    followers: u64,
    following: u64,
    posts: u64,
    bio: String,
}

impl Profile {
    /// The profile in FxEmbed's answer, when it holds one.
    fn of(body: &Value) -> Option<Self> {
        let user = body.get("user")?;
        let text = |key: &str| {
            user.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        let count = |key: &str| user.get(key).and_then(Value::as_u64).unwrap_or(0);
        let handle = text("screen_name");
        (!handle.is_empty()).then(|| Self {
            name: text("name"),
            followers: count("followers"),
            following: count("following"),
            posts: count("tweets"),
            bio: text("description"),
            handle,
        })
    }

    fn title(&self) -> String {
        format!("{} (@{})", self.name, self.handle)
    }

    /// One line each for its counts, then its bio: a change in a count is a
    /// removed and an added line.
    fn markdown(&self) -> String {
        let mut markdown = format!(
            "# {}\n\nFollowers: {}\nFollowing: {}\nPosts: {}\n",
            self.title(),
            self.followers,
            self.following,
            self.posts
        );
        if !self.bio.is_empty() {
            markdown.push_str(&format!("\n{}\n", self.bio));
        }
        markdown
    }
}
