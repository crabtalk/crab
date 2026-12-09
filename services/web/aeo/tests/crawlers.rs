use aeo::crawlers::{Robots, Rule};

#[test]
fn the_longest_pattern_wins_and_wildcards_and_anchors_match() {
    let robots = Robots::from(
        "User-agent: *\nDisallow: /*.pdf$\nAllow: /docs\nDisallow: /docs/private # staff\n",
    );
    let rule = |path| robots.crawler("GPTBot", path).rule;
    assert_eq!(rule("/a/b.pdf"), Rule::Blocked);
    assert_eq!(rule("/a/b.pdf?page=2"), Rule::Allowed);
    assert_eq!(rule("/docs/private/x"), Rule::Blocked);
    assert_eq!(rule("/docs/public"), Rule::Allowed);
    assert_eq!(rule("/"), Rule::Allowed);
}

#[test]
fn combines_signals_only_from_applicable_groups() {
    let robots = Robots::from(concat!(
        "Content-Signal: ai-input=no\n",
        "User-agent: ClaudeBot\nUser-agent: GPTBot\n",
        "Content-Signal: Search=yes, ai-input=invalid, unknown=no\nAllow: /\n",
        "User-agent: *\nContent-Signal: ai-input=no, ai-train=yes\nAllow: /\n",
        "User-agent: gptbot\nContent-Signal: search = NO, ai-train=no # comment\n",
    ));
    let gpt = robots.crawler("GPTBot", "/");
    assert_eq!(gpt.group.as_deref(), Some("GPTBot"));
    assert_eq!(gpt.content_signals.search, Some(false));
    assert_eq!(gpt.content_signals.ai_input, None);
    assert_eq!(gpt.content_signals.ai_train, Some(false));
    let claude = robots.crawler("ClaudeBot", "/");
    assert_eq!(claude.content_signals.search, Some(true));
    assert_eq!(claude.content_signals.ai_train, None);
    let fallback = robots.crawler("CCBot", "/");
    assert_eq!(fallback.group.as_deref(), Some("*"));
    assert_eq!(fallback.content_signals.ai_input, Some(false));
}

#[test]
fn content_signal_between_user_agents_preserves_the_group() {
    let robots =
        Robots::from("User-agent: A\nContent-Signal: ai-input=no\nUser-agent: B\nDisallow: /\n");
    for agent in ["A", "B"] {
        let crawler = robots.crawler(agent, "/");
        assert_eq!(crawler.rule, Rule::Blocked);
        assert_eq!(crawler.content_signals.ai_input, Some(false));
    }
}
