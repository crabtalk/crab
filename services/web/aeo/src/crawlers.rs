//! `robots.txt` rules for the crawlers search engines and AI products send,
//! read as RFC 9309 reads them.

use berm_lang::Schema;
use std::{collections::BTreeMap, ops::Deref};

/// The user-agent tokens checked, as each product documents them.
pub const AGENTS: [&str; 22] = [
    "GPTBot",
    "OAI-SearchBot",
    "ChatGPT-User",
    "ClaudeBot",
    "Claude-SearchBot",
    "Claude-User",
    "PerplexityBot",
    "Perplexity-User",
    "Googlebot",
    "Google-Extended",
    "Google-CloudVertexBot",
    "bingbot",
    "Applebot",
    "Applebot-Extended",
    "Bytespider",
    "meta-externalagent",
    "meta-externalfetcher",
    "FacebookBot",
    "Amazonbot",
    "DuckAssistBot",
    "MistralAI-User",
    "CCBot",
];

#[derive(Debug, PartialEq, Eq, Schema)]
pub enum Rule {
    Allowed,
    Blocked,
    /// No group names the crawler and there is no `*` group.
    Unspecified,
}

#[derive(Debug, Default, PartialEq, Eq, Schema)]
pub struct ContentSignals {
    pub search: Option<bool>,
    pub ai_input: Option<bool>,
    pub ai_train: Option<bool>,
}

/// The signals of a group's `Content-Signal:` lines.
impl From<&robots::Group> for ContentSignals {
    fn from(group: &robots::Group) -> Self {
        let mut signals = Self::default();
        for value in &group.signals {
            signals.read(value);
        }
        signals
    }
}

impl ContentSignals {
    fn read(&mut self, value: &str) {
        for pair in value.split(',') {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };
            let signal = match key.trim().to_ascii_lowercase().as_str() {
                "search" => &mut self.search,
                "ai-input" => &mut self.ai_input,
                "ai-train" => &mut self.ai_train,
                _ => continue,
            };
            let value = value.trim();
            if value.eq_ignore_ascii_case("no") {
                *signal = Some(false);
            } else if value.eq_ignore_ascii_case("yes") {
                signal.get_or_insert(true);
            }
        }
    }

    fn merge(&mut self, other: &Self) {
        for (signal, value) in [
            (&mut self.search, other.search),
            (&mut self.ai_input, other.ai_input),
            (&mut self.ai_train, other.ai_train),
        ] {
            if let Some(value) = value {
                *signal = Some(signal.unwrap_or(true) && value);
            }
        }
    }
}

#[derive(Debug, Schema)]
pub struct Crawler {
    pub agent: String,
    pub rule: Rule,
    /// The user-agent of the group that applied: the crawler's own, or `*`.
    pub group: Option<String>,
    pub content_signals: ContentSignals,
}

/// A parsed `robots.txt`.
pub struct Robots(robots::Robots);

impl From<&str> for Robots {
    fn from(text: &str) -> Self {
        Self(robots::Robots::from(text))
    }
}

impl Deref for Robots {
    type Target = robots::Robots;

    fn deref(&self) -> &robots::Robots {
        &self.0
    }
}

impl Robots {
    /// The signals of each group that applies to one of `AGENTS` and asks to
    /// keep the site out of search or AI answers, with the agents it applies
    /// to.
    pub(crate) fn restrictive_groups(
        &self,
    ) -> impl Iterator<Item = (ContentSignals, Vec<&'static str>)> {
        let mut applied = BTreeMap::<_, (ContentSignals, Vec<_>)>::new();
        for agent in AGENTS {
            for (index, group) in self.applied(agent).groups {
                let signals = ContentSignals::from(group);
                if signals.ai_input == Some(false) || signals.search == Some(false) {
                    applied
                        .entry(index)
                        .or_insert((signals, Vec::new()))
                        .1
                        .push(agent);
                }
            }
        }
        applied.into_values()
    }

    /// What applies to `agent` fetching `path`: its own groups, else `*`'s;
    /// the longest matching pattern wins, and `allow` wins a tie.
    pub fn crawler(&self, agent: &str, path: &str) -> Crawler {
        let applied = self.applied(agent);
        if applied.groups.is_empty() {
            return Crawler {
                agent: agent.into(),
                rule: Rule::Unspecified,
                group: None,
                content_signals: ContentSignals::default(),
            };
        }
        let mut content_signals = ContentSignals::default();
        for (_, group) in &applied.groups {
            content_signals.merge(&ContentSignals::from(*group));
        }
        Crawler {
            agent: agent.into(),
            rule: rule(&applied, path),
            group: Some(applied.name.into()),
            content_signals,
        }
    }

    /// Each of `AGENTS` with the `pages` it is blocked from, each page a URL
    /// and the path and query its rules match.
    pub fn blocked<'a>(&self, pages: &[(&'a str, &str)]) -> Vec<(&'static str, Vec<&'a str>)> {
        let mut decided = BTreeMap::<Vec<usize>, Vec<&'a str>>::new();
        AGENTS
            .iter()
            .map(|agent| {
                let applied = self.applied(agent);
                let indices = applied.groups.iter().map(|(index, _)| *index).collect();
                let blocked = decided
                    .entry(indices)
                    .or_insert_with(|| {
                        pages
                            .iter()
                            .filter(|(_, path)| rule(&applied, path) == Rule::Blocked)
                            .map(|(url, _)| *url)
                            .collect()
                    })
                    .clone();
                (*agent, blocked)
            })
            .collect()
    }
}

/// What `applied` decides for `path`.
fn rule(applied: &robots::Applied<'_>, path: &str) -> Rule {
    match applied.decide(path) {
        Some(false) => Rule::Blocked,
        _ => Rule::Allowed,
    }
}
