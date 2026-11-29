//! A docs page's Markdown, cut at its headings.

/// The text under one heading of a page, its heading line included. The text
/// before a page's first heading has no anchor and takes the page's title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub anchor: String,
    pub heading: String,
    pub body: String,
}

impl Section {
    /// `markdown` cut at each heading of level one to three outside a fenced
    /// code block, in order. Empty sections are left out.
    pub fn split(title: &str, markdown: &str) -> Vec<Self> {
        let mut sections = Vec::new();
        let mut current = Section {
            anchor: String::new(),
            heading: title.to_owned(),
            body: String::new(),
        };
        let mut fenced = false;
        for line in markdown.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                fenced = !fenced;
            }
            if let Some(heading) = (!fenced).then(|| heading(line)).flatten() {
                if !current.body.trim().is_empty() {
                    sections.push(current);
                }
                current = Section {
                    anchor: anchor(heading),
                    heading: heading.to_owned(),
                    body: String::new(),
                };
            }
            current.body.push_str(line);
            current.body.push('\n');
        }
        if !current.body.trim().is_empty() {
            sections.push(current);
        }
        sections
    }
}

/// The text of `line` when it is an ATX heading of level one to three.
fn heading(line: &str) -> Option<&str> {
    let level = line.bytes().take_while(|&byte| byte == b'#').count();
    let text = line[level..].strip_prefix(' ')?;
    (1..=3)
        .contains(&level)
        .then(|| text.trim().trim_end_matches('#').trim())
}

/// The fragment GitHub and most docs sites give `heading`: lowercase, spaces
/// as `-`, other punctuation dropped.
pub fn anchor(heading: &str) -> String {
    heading
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}
