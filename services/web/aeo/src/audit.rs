//! One audit of a site, from its home page: whether agents and answer engines
//! can reach and read it.

use crate::{
    AGENT,
    agents::{self, CARD, DISCOVERY, INITIALIZE, MAX_FILE, MAX_MCP},
    crawlers::{AGENTS, Robots, Rule},
    fetch::{self, Ask},
    icon,
    llms::{self, CHECKED_LINKS, LlmsTxt},
    report::{
        AgentLink, Check, CheckName, Code, Crawler, Discovered, Evidence, Issue, Level, Mcp,
        Report, Sample, Score, State,
    },
    sitemaps::{MAX_SITEMAP, Sitemaps},
};
use berm_lang::Result;
use std::collections::{BTreeMap, BTreeSet};
use url::{Position, Url};
use webpage::page::MAX_SOURCE;

const MAX_TEXT_FILE: usize = 512 * 1024;
/// Characters of visible text below which a page that runs scripts is taken
/// to fill its content in with JavaScript.
const SHELL_TEXT: usize = 200;

impl Report {
    /// Audit `site`, a domain or an HTTP or HTTPS URL, from its home page, at
    /// `now` in Unix milliseconds.
    pub fn audit(site: &str, now: u64) -> Result<Self> {
        let given = home(site)?;
        let home = fetch::all(vec![Ask::get(given, MAX_SOURCE + 1).accept(fetch::HTML)])?
            .pop()
            .expect("one answer a request")
            .map_err(|why| format!("The site's home page did not answer: {why}"))?;
        let origin = home.url.join("/").expect("an HTTP URL has a root");
        let at = |path: &str| origin.join(path).expect("a path joins the root");
        let bare = domain(&origin);
        let guesses: Vec<Url> = [
            format!("https://mcp.{bare}/"),
            format!("https://mcp.{bare}/mcp"),
        ]
        .iter()
        .filter_map(|url| Url::parse(url).ok())
        .chain([at("/mcp")])
        .collect();
        let default_sitemap = at("/sitemap.xml");

        let mut asks = vec![
            Ask::get(at("/robots.txt"), MAX_TEXT_FILE),
            Ask::get(at("/llms.txt"), MAX_TEXT_FILE),
            Ask::get(default_sitemap.clone(), MAX_SITEMAP + 1),
            Ask::get(home.url.clone(), 1).accept(fetch::MARKDOWN).once(),
        ];
        asks.extend(
            DISCOVERY
                .iter()
                .map(|(_, path, _)| Ask::get(at(path), MAX_FILE)),
        );
        asks.extend(
            guesses
                .iter()
                .map(|url| Ask::mcp(url.clone(), INITIALIZE, MAX_MCP)),
        );
        let mut answers = fetch::all(asks)?.into_iter();
        let mut next = || answers.next().and_then(Result::ok);
        let (robots, llms_file, sitemap, home_markdown) = (next(), next(), next(), next());
        let files: Vec<_> = DISCOVERY.iter().map(|_| next()).collect();
        let probes: Vec<_> = guesses.iter().map(|_| next()).collect();

        let mut issues = Vec::new();

        // robots.txt and the sitemaps it names.
        let robots_status = robots.as_ref().map(|answer| answer.response.status);
        let unreachable = robots_status.is_some_and(|status| status >= 500 || status == 429);
        let rules = robots
            .as_ref()
            .filter(|answer| answer.response.is_success())
            .map(|answer| Robots::from(String::from_utf8_lossy(&answer.response.body).as_ref()));
        let named: Vec<Url> = rules
            .iter()
            .flat_map(|rules| &rules.sitemaps)
            .filter_map(|given| robots.as_ref()?.url.join(given).ok())
            .filter(|url| matches!(url.scheme(), "http" | "https"))
            .collect();
        let named_any = !named.is_empty();
        let mut sitemaps = Sitemaps::new(
            origin.clone(),
            if named_any {
                named
            } else {
                vec![default_sitemap.clone()]
            },
        );
        let default_read = sitemaps
            .take(&default_sitemap)
            .then(|| sitemaps.read(default_sitemap.clone(), sitemap));
        let mut unreadable = Vec::new();
        if let Some(Some(problem)) = &default_read
            && named_any
            && sitemaps.answered(&default_sitemap)
        {
            unreadable.push((default_sitemap.clone(), problem.clone()));
        }

        // llms.txt.
        let mut llms = LlmsTxt {
            status: llms_file.as_ref().map(|answer| answer.response.status),
            title: None,
            links: 0,
            broken: Vec::new(),
        };
        let mut links = Vec::new();
        if let Some(file) = llms_file.as_ref().filter(|_| llms.found()) {
            let text = String::from_utf8_lossy(&file.response.body);
            llms.title = llms::title(&text);
            links = llms::links(&text, &file.url);
            llms.links = links.len();
            links.truncate(CHECKED_LINKS);
        }

        // The MCP Server Card's endpoint, when the guesses did not try it.
        let card = files[CARD]
            .as_ref()
            .filter(|answer| answer.response.is_success())
            .and_then(agents::card_endpoint)
            .filter(|endpoint| !guesses.contains(endpoint));

        // A round for the sitemaps, the llms.txt links and the card's endpoint.
        let round = sitemaps.next();
        let mut asks: Vec<Ask> = round
            .iter()
            .map(|url| Ask::get(url.clone(), MAX_SITEMAP + 1))
            .collect();
        asks.extend(links.iter().map(|link| Ask::get(link.clone(), 1)));
        asks.extend(
            card.iter()
                .map(|url| Ask::mcp(url.clone(), INITIALIZE, MAX_MCP)),
        );
        let mut answers = fetch::all(asks)?.into_iter();
        for url in round {
            if let Some(problem) = sitemaps.read(url.clone(), answers.next().and_then(Result::ok))
                && sitemaps.answered(&url)
            {
                unreadable.push((url, problem));
            }
        }
        for link in &links {
            if answers
                .next()
                .and_then(Result::ok)
                .is_some_and(|answer| matches!(answer.response.status, 404 | 410))
            {
                llms.broken.push(link.to_string());
            }
        }
        let card_probe = card
            .as_ref()
            .and_then(|_| answers.next().and_then(Result::ok));
        loop {
            let round = sitemaps.next();
            if round.is_empty() {
                break;
            }
            let asks = round
                .iter()
                .map(|url| Ask::get(url.clone(), MAX_SITEMAP + 1))
                .collect();
            for (url, answer) in round.into_iter().zip(fetch::all(asks)?) {
                if let Some(problem) = sitemaps.read(url.clone(), answer.ok())
                    && sitemaps.answered(&url)
                {
                    unreadable.push((url, problem));
                }
            }
        }

        // The sample pages: the home page and the listed pages at the start,
        // a quarter, half and three quarters of the way.
        // Only pages robots.txt lets CrabTalk-AEO read, and none when it did
        // not answer or answered a server error.
        let listed = &sitemaps.listed;
        let readable: Vec<&Url> = match (&rules, robots_status) {
            (_, None) => Vec::new(),
            _ if unreachable => Vec::new(),
            (Some(rules), _) => listed
                .iter()
                .filter(|url| {
                    rules
                        .crawler(AGENT, &url[Position::BeforePath..Position::AfterQuery])
                        .rule
                        != Rule::Blocked
                })
                .collect(),
            (None, _) => listed.iter().collect(),
        };
        let mut picked = BTreeSet::new();
        let others: Vec<&Url> = [
            0,
            readable.len() / 4,
            readable.len() / 2,
            readable.len() * 3 / 4,
        ]
        .into_iter()
        .filter_map(|index| readable.get(index).copied())
        .filter(|url| **url != home.url && picked.insert((*url).clone()))
        .collect();
        let mut asks = Vec::new();
        for url in &others {
            asks.push(
                Ask::get((*url).clone(), MAX_SOURCE + 1)
                    .accept(fetch::HTML)
                    .once(),
            );
            asks.push(Ask::get((*url).clone(), 1).accept(fetch::MARKDOWN).once());
        }
        let mut answers = fetch::all(asks)?.into_iter();
        let links_found = AgentLink::inspect(&home);
        let icon = icon::icon(&home);
        let home_url = home.url.clone();
        let mut samples = vec![Sample::read(&home_url, Some(home), home_markdown)];
        for url in &others {
            let (html, markdown) = (
                answers.next().and_then(Result::ok),
                answers.next().and_then(Result::ok),
            );
            samples.push(Sample::read(url, html, markdown));
        }

        // 1. AI crawlers kept out.
        let pages: Vec<(&str, &str)> = listed
            .iter()
            .chain([&home_url])
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|url| {
                (
                    url.as_str(),
                    &url[Position::BeforePath..Position::AfterQuery],
                )
            })
            .collect();
        let blocked = match &rules {
            Some(rules) if !unreachable => rules.blocked(&pages),
            _ => Vec::new(),
        };
        if let Some(status) = robots_status.filter(|_| unreachable) {
            issues.push(Issue::new(
                Code::RobotsUnreachable,
                Level::KeepsAgentsOut,
                format!("robots.txt answered {status}; crawlers treat every page as disallowed until it answers 2xx or 404."),
            ));
        }
        let mut by_pages = BTreeMap::<&[&str], Vec<&str>>::new();
        for (agent, pages) in blocked.iter().filter(|(_, pages)| !pages.is_empty()) {
            by_pages.entry(pages.as_slice()).or_default().push(agent);
        }
        for (blocked_pages, agents) in by_pages {
            let agents = agents.join(", ");
            issues.push(
                Issue::new(
                    Code::CrawlerBlocked,
                    Level::KeepsAgentsOut,
                    format!(
                        "robots.txt blocks {agents} from {} of {} pages. Allow them unless keeping the site out of their answers is intended.",
                        blocked_pages.len(),
                        pages.len()
                    ),
                )
                .about(agents.clone())
                .on(blocked_pages.len(), blocked_pages.iter().copied()),
            );
        }
        let mut signals = BTreeMap::<&str, BTreeSet<&str>>::new();
        if let Some(rules) = rules.as_ref().filter(|_| !unreachable) {
            for (group, agents) in rules.restrictive_groups() {
                for (signal, value) in [
                    ("search", group.content_signals.search),
                    ("ai-input", group.content_signals.ai_input),
                ] {
                    if value == Some(false) {
                        signals.entry(signal).or_default().extend(agents.iter());
                    }
                }
            }
        }
        for (signal, agents) in signals {
            let use_case = if signal == "search" {
                "search results"
            } else {
                "AI answers"
            };
            let agents: Vec<_> = agents.into_iter().collect();
            issues.push(
                Issue::new(
                    Code::ContentSignal,
                    Level::KeepsAgentsOut,
                    format!(
                        "robots.txt asks {} to keep the site out of {use_case} ({signal}=no).",
                        agents.join(", ")
                    ),
                )
                .about(signal),
            );
        }
        let crawlers = AGENTS
            .iter()
            .map(|agent| Crawler {
                agent: (*agent).into(),
                blocked: blocked
                    .iter()
                    .find(|(name, _)| name == agent)
                    .map_or(0, |(_, pages)| pages.len()),
                content_signals: rules
                    .as_ref()
                    .map(|rules| rules.crawler(agent, "/").content_signals)
                    .unwrap_or_default(),
            })
            .collect();

        // 2. llms.txt.
        if !llms.found() {
            issues.push(Issue::new(
                Code::MissingLlmsTxt,
                Level::Info,
                "The site has no /llms.txt: a Markdown page telling agents what the site is and where to look.",
            ));
        } else if llms.title.is_none() {
            issues.push(Issue::new(
                Code::InvalidLlmsTxt,
                Level::Fix,
                "/llms.txt does not open with an H1 title.",
            ));
        }
        if !llms.broken.is_empty() {
            issues.push(
                Issue::new(
                    Code::DeadLlmsTxtLinks,
                    Level::Fix,
                    format!(
                        "{} of the first {} links in /llms.txt answer 404 or 410.",
                        llms.broken.len(),
                        links.len()
                    ),
                )
                .on(llms.broken.len(), llms.broken.iter().map(String::as_str)),
            );
        }

        // 3. Sitemaps.
        match &default_read {
            Some(Some(problem)) if !named_any && sitemaps.answered(&default_sitemap) => issues
                .push(Issue::new(
                    Code::MissingSitemap,
                    Level::Fix,
                    format!("No sitemap: robots.txt names none and /sitemap.xml {problem}."),
                )),
            Some(None) if !named_any => issues.push(Issue::new(
                Code::SitemapNotInRobots,
                Level::Info,
                "robots.txt names no sitemap; add a Sitemap: line for /sitemap.xml.",
            )),
            _ => {}
        }
        for (url, problem) in &unreadable {
            issues.push(
                Issue::new(
                    Code::UnreadableSitemap,
                    Level::Fix,
                    format!("The sitemap {url} {problem}."),
                )
                .about(url.as_str()),
            );
        }

        // 4. Link headers.
        if links_found.is_empty() {
            issues.push(Issue::new(
                Code::MissingAgentLinks,
                Level::Info,
                "The home page sends no Link header pointing agents at an API catalog, API description, docs or Markdown copy.",
            ));
        }

        // 5 to 7. The sample pages.
        let read = samples.iter().filter(|sample| sample.ok()).count();
        let answered = samples
            .iter()
            .filter(|sample| sample.status.is_some())
            .count();
        let statuses: BTreeSet<u16> = samples
            .iter()
            .filter(|sample| !sample.ok())
            .filter_map(|sample| sample.status)
            .collect();
        let not_ok = format!(
            "sampled pages answer {} instead of 200; crawlers index a page only where it answers 200 at the URL listed.",
            statuses
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        );
        let mut check = |code, level, affected: &dyn Fn(&Sample) -> bool, message: &str| {
            let of = if code == Code::PageNotOk {
                answered
            } else {
                read
            };
            let hit: Vec<&str> = samples
                .iter()
                .filter(|sample| affected(sample))
                .map(|sample| sample.url.as_str())
                .collect();
            if !hit.is_empty() {
                issues.push(
                    Issue::new(code, level, format!("{} of {of} {message}", hit.len()))
                        .on(hit.len(), hit.iter().copied()),
                );
            }
        };
        check(
            Code::PageNotOk,
            Level::KeepsAgentsOut,
            &|sample| sample.status.is_some() && !sample.ok(),
            &not_ok,
        );
        check(
            Code::ContentNeedsJavaScript,
            Level::KeepsAgentsOut,
            &|sample| {
                sample.text.is_some_and(|text| text < SHELL_TEXT)
                    && sample.scripts.is_some_and(|scripts| scripts > 0)
            },
            "sampled pages fill their content in with JavaScript; crawlers that run none read next to nothing. Render the text on the server.",
        );
        check(
            Code::Noindex,
            Level::KeepsAgentsOut,
            &|sample| sample.noindex,
            "sampled pages ask to be left out of the index (noindex).",
        );
        check(
            Code::CanonicalElsewhere,
            Level::Fix,
            &|sample| sample.canonical_elsewhere(),
            "sampled pages name another URL as their canonical, so engines cite that one.",
        );
        check(
            Code::NoMarkdown,
            Level::Info,
            &|sample| sample.ok() && !sample.markdown,
            "sampled pages answer Accept: text/markdown with HTML. Serve a Markdown copy for agents at the same URL.",
        );
        check(
            Code::MarkdownWithoutVary,
            Level::Fix,
            &|sample| sample.markdown && !sample.vary_accept,
            "sampled pages answer Markdown without Vary: Accept, so a shared cache can serve it to browsers.",
        );

        // 8. Discovery files, and 9. an MCP server.
        let discovery: Vec<Discovered> = DISCOVERY
            .iter()
            .zip(&files)
            .map(|((name, path, json), answer)| {
                Discovered::read(name, &at(path), *json, answer.as_ref())
            })
            .collect();
        for file in discovery.iter().filter(|file| file.state == State::Invalid) {
            issues.push(
                Issue::new(
                    Code::InvalidDiscoveryFile,
                    Level::Fix,
                    format!(
                        "{} answers at {} but is not valid JSON.",
                        file.name, file.url
                    ),
                )
                .about(file.name.as_str()),
            );
        }
        let mcp = Mcp::read(card_probe.as_ref())
            .or_else(|| probes.iter().find_map(|probe| Mcp::read(probe.as_ref())));
        if !discovery.iter().any(|file| file.state == State::Found) {
            issues.push(Issue::new(
                Code::NoDiscoveryFiles,
                Level::Info,
                "The site publishes none of the agent discovery files: an API catalog, MCP Server Card, Agent Skills index, A2A agent card, OAuth protected resource metadata, auth.md or AI catalog.",
            ));
        }
        if mcp.is_none() {
            issues.push(Issue::new(
                Code::NoMcpServer,
                Level::Info,
                "No MCP server answers at mcp.<domain>, <domain>/mcp or where an MCP Server Card says.",
            ));
        }

        issues.sort_by_key(|issue| (issue.level, issue.code, std::cmp::Reverse(issue.pages)));
        let mut checks: Vec<Check> = CheckName::ALL
            .iter()
            .map(|&check| Check {
                check,
                passed: true,
                severity: None,
                issues: Vec::new(),
            })
            .collect();
        for issue in issues {
            let check = &mut checks[issue.code.check() as usize];
            check.passed = false;
            check.severity = Some(
                check
                    .severity
                    .map_or(issue.level, |level| level.min(issue.level)),
            );
            check.issues.push(issue);
        }
        Ok(Self {
            site: home_url.to_string(),
            domain: domain(&home_url),
            audited_at: now,
            cached: false,
            score: Score {
                passed: checks.iter().filter(|check| check.passed).count() as u8,
                of: checks.len() as u8,
            },
            checks,
            evidence: Evidence {
                icon: Some(icon.to_string()),
                robots: robots_status,
                crawlers,
                pages: sitemaps.listed.len(),
                sitemaps: sitemaps.files,
                llms,
                links: links_found,
                samples,
                discovery,
                mcp,
            },
        })
    }
}

/// The host a report is stored and ranked by: `url`'s, without `www.`.
pub(crate) fn domain(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    host.strip_prefix("www.").unwrap_or(host).to_owned()
}

/// The home page of `site`, given as a domain or a URL.
pub(crate) fn home(site: &str) -> Result<Url> {
    let site = site.trim();
    let given = if site.contains("://") {
        site.to_owned()
    } else {
        format!("https://{site}")
    };
    let url = Url::parse(&given)
        .ok()
        .filter(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
        })
        .ok_or("Give the site as a domain or an HTTP or HTTPS URL, without credentials")?;
    Ok(url.join("/").expect("an HTTP URL has a root"))
}
