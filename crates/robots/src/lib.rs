//! A robots.txt, read as RFC 9309 says: the groups for a crawler's token,
//! else those for `*`, their rules matched longest first, `allow` winning a
//! tie, paths compared percent-encoded.

#![no_std]

extern crate alloc;

use alloc::{borrow::Cow, string::String, vec::Vec};

/// A parsed robots.txt.
#[derive(Default)]
pub struct Robots {
    /// Each group, in file order.
    pub groups: Vec<Group>,
    /// The `Sitemap:` URLs, in the order written.
    pub sitemaps: Vec<String>,
    /// The first `Content-Signal:` value, as written.
    pub signal: Option<String>,
}

/// One group: the user-agents its lines name, and what applies to them.
pub struct Group {
    /// Its user-agents, as written.
    pub agents: Vec<String>,
    /// Each rule in file order: whether it allows, and its path pattern,
    /// percent-encoded.
    pub rules: Vec<(bool, String)>,
    /// Each `Content-Signal:` value in it, as written.
    pub signals: Vec<String>,
}

impl Group {
    /// Whether one of its user-agents is `agent`, ASCII case ignored.
    pub fn names(&self, agent: &str) -> bool {
        self.agents
            .iter()
            .any(|given| given.eq_ignore_ascii_case(agent))
    }
}

/// The groups that apply to one crawler.
pub struct Applied<'a> {
    /// The user-agent they name: the crawler's token, or `*`.
    pub name: &'a str,
    /// Each, with its place in [`Robots::groups`]; none when no group names
    /// the token or `*`.
    pub groups: Vec<(usize, &'a Group)>,
}

impl Applied<'_> {
    /// What they decide for `path`, a URL's path and query: whether the rule
    /// with the longest pattern matching it allows, `allow` winning a tie;
    /// `None` when none matches.
    pub fn decide(&self, path: &str) -> Option<bool> {
        let path = encoded(path);
        self.groups
            .iter()
            .flat_map(|(_, group)| &group.rules)
            .filter(|(_, pattern)| matches(pattern.as_bytes(), path.as_bytes()))
            .max_by_key(|(allow, pattern)| (pattern.len(), *allow))
            .map(|(allow, _)| *allow)
    }

    /// Whether the crawler may fetch `path`, a URL's path and query.
    pub fn allows(&self, path: &str) -> bool {
        self.decide(path).unwrap_or(true)
    }
}

impl From<&str> for Robots {
    /// `text` read line by line: a `User-agent:` after a rule begins a group,
    /// and a rule or `Content-Signal:` belongs to the group open.
    fn from(text: &str) -> Self {
        let mut robots = Robots::default();
        // Whether a `User-agent:` joins the last group: no rule followed it.
        let mut open = false;
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.split('#').next().unwrap_or_default();
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            let is = |name: &str| key.eq_ignore_ascii_case(name);
            if is("user-agent") {
                if !open {
                    robots.groups.push(Group {
                        agents: Vec::new(),
                        rules: Vec::new(),
                        signals: Vec::new(),
                    });
                    open = true;
                }
                if let Some(group) = robots.groups.last_mut() {
                    group.agents.push(String::from(value));
                }
            } else if is("allow") || is("disallow") {
                open = false;
                if let Some(group) = robots.groups.last_mut()
                    && !value.is_empty()
                {
                    group.rules.push((is("allow"), encoded(value).into_owned()));
                }
            } else if is("content-signal") {
                robots.signal.get_or_insert_with(|| String::from(value));
                if let Some(group) = robots.groups.last_mut() {
                    group.signals.push(String::from(value));
                }
            } else if is("sitemap") && !value.is_empty() {
                robots.sitemaps.push(String::from(value));
            }
        }
        robots
    }
}

impl Robots {
    /// The groups that apply to the crawler whose `User-Agent` is `agent`:
    /// each naming the part of it before the first `/`, else each naming `*`.
    pub fn applied<'a>(&'a self, agent: &'a str) -> Applied<'a> {
        let token = agent.split('/').next().unwrap_or_default();
        let named = |name| {
            self.groups
                .iter()
                .enumerate()
                .filter(|(_, group)| group.names(name))
                .collect::<Vec<_>>()
        };
        match named(token) {
            groups if !groups.is_empty() => Applied {
                name: token,
                groups,
            },
            _ => Applied {
                name: "*",
                groups: named("*"),
            },
        }
    }
}

/// `text` with each octet outside ASCII percent-encoded and the hex digits of
/// each `%XX` already in it uppercased, as RFC 9309 §2.2.2 compares paths.
fn encoded(text: &str) -> Cow<'_, str> {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let bytes = text.as_bytes();
    if bytes.iter().all(|&byte| byte.is_ascii() && byte != b'%') {
        return Cow::Borrowed(text);
    }
    let mut encoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            0x80.. => encoded.extend([
                b'%',
                HEX[usize::from(byte >> 4)],
                HEX[usize::from(byte & 15)],
            ]),
            b'%' if bytes
                .get(at + 1..at + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit)) =>
            {
                encoded.extend([
                    b'%',
                    bytes[at + 1].to_ascii_uppercase(),
                    bytes[at + 2].to_ascii_uppercase(),
                ]);
                at += 2;
            }
            _ => encoded.push(byte),
        }
        at += 1;
    }
    // Every byte pushed is ASCII.
    Cow::Owned(String::from_utf8(encoded).unwrap_or_default())
}

/// Whether `pattern`, with `*` for any run and a final `$` for the end,
/// matches the start of `path`.
fn matches(pattern: &[u8], path: &[u8]) -> bool {
    let (pattern, anchored) = match pattern.strip_suffix(b"$") {
        Some(pattern) => (pattern, true),
        None => (pattern, false),
    };
    let (mut p, mut s) = (0, 0);
    // Where to resume after the last `*`: the pattern past it, and the path
    // position it has taken up to.
    let mut star = None;
    loop {
        match pattern.get(p) {
            None if !anchored || s == path.len() => return true,
            Some(b'*') => {
                p += 1;
                star = Some((p, s));
                continue;
            }
            Some(&byte) if path.get(s) == Some(&byte) => {
                p += 1;
                s += 1;
                continue;
            }
            _ => {}
        }
        match star {
            Some((after, taken)) if taken < path.len() => {
                star = Some((after, taken + 1));
                (p, s) = (after, taken + 1);
            }
            _ => return false,
        }
    }
}
