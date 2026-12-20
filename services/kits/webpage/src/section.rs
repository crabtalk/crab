//! A page's Markdown, cut at its headings.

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
        // The character and length of the open code fence.
        let mut fence: Option<(u8, usize)> = None;
        for line in markdown.lines() {
            let trimmed = line.trim_start();
            let marker = trimmed
                .bytes()
                .next()
                .filter(|&byte| byte == b'`' || byte == b'~');
            let run = marker.map_or(0, |marker| {
                trimmed.bytes().take_while(|&byte| byte == marker).count()
            });
            match (fence, marker) {
                (None, Some(marker)) if run >= 3 => fence = Some((marker, run)),
                (Some((open, length)), Some(marker))
                    if marker == open && run >= length && trimmed[run..].trim().is_empty() =>
                {
                    fence = None;
                }
                _ => {}
            }
            if let Some(heading) = fence.is_none().then(|| heading(line)).flatten() {
                if !current.body.trim().is_empty() {
                    sections.push(current);
                }
                let (text, fragment) = plain(heading);
                current = Section {
                    anchor: fragment.unwrap_or_else(|| anchor(&text)),
                    heading: text,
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

/// The text of `line` when it is an ATX heading of level one to three,
/// without a closing run of `#`s that follows a space.
fn heading(line: &str) -> Option<&str> {
    let level = line.bytes().take_while(|&byte| byte == b'#').count();
    let text = line[level..].strip_prefix(' ')?.trim();
    let open = text.trim_end_matches('#');
    let text = if open.is_empty() || open.ends_with([' ', '\t']) {
        open.trim_end()
    } else {
        text
    };
    (1..=3).contains(&level).then_some(text)
}

/// `heading` as plain text, and the fragment of the link it is wrapped in,
/// such as `[Limits](https://example.com/docs/domains#limits)`, which is the
/// site's own anchor for it. Code spans and emphasis lose their markers.
fn plain(heading: &str) -> (String, Option<String>) {
    let mut text = String::new();
    let mut fragment = None;
    let mut rest = heading;
    while let Some(open) = rest.find('[') {
        text.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some((label, tail)) = after.split_once("](").and_then(|(label, tail)| {
            tail.split_once(')')
                .map(|(target, tail)| (label, (target, tail)))
        }) else {
            text.push_str(&rest[open..]);
            rest = "";
            break;
        };
        let (target, tail) = tail;
        text.push_str(label);
        if fragment.is_none() {
            fragment = target
                .split_once('#')
                .map(|(_, fragment)| fragment.to_owned());
        }
        rest = tail;
    }
    text.push_str(rest);
    let text: String = text
        .chars()
        .filter(|c| !matches!(c, '`' | '*' | '\\'))
        .collect();
    (
        text.trim().to_owned(),
        fragment.filter(|fragment| !fragment.is_empty()),
    )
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
