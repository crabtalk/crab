//! The pages read and their sections, in `docs_pages`, `docs_sections` and
//! the full-text index `docs_search`. Only pages the site's sitemaps still
//! list are answered.

use crate::section::Section;
use berm_lang::{CallError, Schema, rows, serde::Serialize, serde_json};

/// The most hits `search` answers.
const HITS: u64 = 10;

/// Words a question is phrased with that say nothing about what it asks.
const STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "can", "do", "does", "for", "how", "i", "in", "is", "it", "my", "of",
    "on", "or", "the", "to", "what", "when", "where", "which", "why", "with",
];

/// The most lines `grep` answers.
const LINES: usize = 50;

/// A section that matched a search, best first.
#[derive(Schema)]
pub struct Hit {
    pub url: String,
    pub title: String,
    pub heading: String,
    /// The section's fragment, empty for a page's opening text.
    pub anchor: String,
    pub excerpt: String,
}

/// A line that holds the text a `grep` asked for.
#[derive(Schema)]
pub struct Line {
    pub url: String,
    pub heading: String,
    pub anchor: String,
    pub line: String,
}

/// A page, or a section of one, in Markdown.
#[derive(Schema)]
pub struct Document {
    pub url: String,
    pub title: String,
    pub markdown: String,
}

fn exec(statement: &str, params: &impl Serialize) -> Result<(), CallError> {
    let params = serde_json::to_string(params)
        .map_err(|error| CallError::Failed(format!("encoding SQL parameters: {error}")))?;
    berm_lang::sql(statement, &params).map(|_| ())
}

/// Keep `url`'s page as `markdown`, cut into its sections. Answers the bytes
/// kept.
pub fn save(url: &str, title: &str, markdown: &str, now: u64) -> Result<usize, CallError> {
    exec("DELETE FROM docs_sections WHERE url = ?", &(url,))?;
    exec(
        "INSERT INTO docs_pages (url, title, markdown, read) VALUES (?, ?, ?, ?)
         ON CONFLICT (url) DO UPDATE SET title = excluded.title, markdown = excluded.markdown, read = excluded.read",
        &(url, title, markdown, now),
    )?;
    for (position, section) in Section::split(title, markdown).iter().enumerate() {
        exec(
            "INSERT INTO docs_sections (url, position, anchor, heading, body) VALUES (?, ?, ?, ?, ?)",
            &(
                url,
                position,
                &section.anchor,
                &section.heading,
                &section.body,
            ),
        )?;
    }
    Ok(markdown.len())
}

/// The sections that match every word of `query` but its stopwords, else any
/// of them, best first.
pub fn search(query: &str) -> Result<Vec<Hit>, CallError> {
    let words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .map(str::to_lowercase)
        .filter(|word| !word.is_empty() && !STOPWORDS.contains(&word.as_str()))
        .map(|word| format!("\"{word}\""))
        .collect();
    if words.is_empty() {
        return Ok(Vec::new());
    }
    for joined in [words.join(" "), words.join(" OR ")] {
        let found = rows::<(String, String, String, String, String)>(
            "SELECT s.url, p.title, s.heading, s.anchor, snippet(docs_search, 1, '', '', '…', 24)
               FROM docs_search
               JOIN docs_sections s ON s.id = docs_search.rowid
               JOIN docs_pages p ON p.url = s.url
              WHERE docs_search MATCH ? AND s.url IN (SELECT url FROM crawl_urls)
              ORDER BY rank LIMIT ?",
            &(&joined, HITS),
        )?;
        if !found.is_empty() {
            return Ok(found
                .into_iter()
                .map(|(url, title, heading, anchor, excerpt)| Hit {
                    url,
                    title,
                    heading,
                    anchor,
                    excerpt,
                })
                .collect());
        }
    }
    Ok(Vec::new())
}

/// Each line that holds `text`, ignoring case, page by page.
pub fn grep(text: &str) -> Result<Vec<Line>, CallError> {
    let needle = text.to_lowercase();
    if needle.trim().is_empty() {
        return Ok(Vec::new());
    }
    let sections = rows::<(String, String, String, String)>(
        "SELECT url, heading, anchor, body FROM docs_sections
          WHERE instr(lower(body), ?) > 0 AND url IN (SELECT url FROM crawl_urls)
          ORDER BY url, position LIMIT 200",
        &(&needle,),
    )?;
    Ok(sections
        .into_iter()
        .flat_map(|(url, heading, anchor, body)| {
            body.lines()
                .filter(|line| line.to_lowercase().contains(&needle))
                .map(|line| Line {
                    url: url.clone(),
                    heading: heading.clone(),
                    anchor: anchor.clone(),
                    line: line.trim().to_owned(),
                })
                .collect::<Vec<_>>()
        })
        .take(LINES)
        .collect())
}

/// The page at `url`, or its section under `anchor`.
pub fn read(url: &str, anchor: Option<&str>) -> Result<Option<Document>, CallError> {
    let Some((title, markdown)) = rows::<(String, String)>(
        "SELECT title, markdown FROM docs_pages WHERE url = ? AND url IN (SELECT url FROM crawl_urls)",
        &(url,),
    )?
    .pop() else {
        return Ok(None);
    };
    let markdown = match anchor {
        None => markdown,
        Some(anchor) => match rows::<(String,)>(
            "SELECT body FROM docs_sections WHERE url = ? AND anchor = ?",
            &(url, anchor),
        )?
        .pop()
        {
            Some((body,)) => body,
            None => return Ok(None),
        },
    };
    Ok(Some(Document {
        url: url.to_owned(),
        title,
        markdown,
    }))
}

/// Every page kept, by URL, as a Markdown list of links.
pub fn pages() -> Result<String, CallError> {
    let pages = rows::<(String, String)>(
        "SELECT url, title FROM docs_pages WHERE url IN (SELECT url FROM crawl_urls) ORDER BY url",
        &[(); 0],
    )?;
    Ok(pages
        .iter()
        .map(|(url, title)| format!("- [{title}]({url})\n"))
        .collect())
}
