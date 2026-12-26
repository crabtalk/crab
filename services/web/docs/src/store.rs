//! The pages read and their sections, in `docs_pages`, `docs_sections` and
//! the full-text index `docs_search`. Only pages the site's sitemaps still
//! list are answered.

use berm_lang::{CallError, Schema, rows, serde::Serialize, serde_json};
use crabkit::webpage::section::Section;

/// The most hits `search` answers.
const HITS: u64 = 10;

/// How many times a word in a section's heading counts as one in its body, in
/// a search's ranking.
const HEADING: f64 = 10.0;

/// Words a question is phrased with that say nothing about what it asks.
const STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "can", "do", "does", "for", "how", "i", "in", "is", "it", "many",
    "much", "my", "of", "on", "or", "the", "to", "what", "when", "where", "which", "why", "with",
];

/// The sections a run writes or drops, each up to five rows written with its
/// index and its search entries.
const SECTIONS: usize = 150;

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

/// One indexed page, for the status summary.
#[derive(Schema)]
pub struct IndexedPage {
    pub url: String,
    pub title: String,
    pub sections: u64,
    pub bytes: u64,
    /// When the page was last read, in Unix milliseconds.
    pub read: u64,
}

/// Index status of the docs service.
#[derive(Schema)]
pub struct Status {
    /// Configured docs root URL.
    pub site: String,
    /// URLs the site's sitemaps currently list under `site` or `pages`.
    pub listed: u64,
    /// Pages indexed and searchable.
    pub pages: u64,
    /// Sections across indexed pages.
    pub sections: u64,
    /// Total Markdown bytes stored across indexed pages.
    pub bytes: u64,
    /// Listed pages whose last fetch failed.
    pub failed: u64,
    /// Most recent page read timestamp in Unix milliseconds; 0 before first crawl.
    pub crawled_at: u64,
    /// Indexed pages, ordered by URL.
    pub items: Vec<IndexedPage>,
}

fn exec(statement: &str, params: &impl Serialize) -> Result<(), CallError> {
    let params = serde_json::to_string(params)
        .map_err(|error| CallError::Failed(format!("encoding SQL parameters: {error}")))?;
    berm_lang::sql(statement, &params).map(|_| ())
}

/// Keep `url`'s page as `markdown`, its sections cut by [`cut`]. Answers the
/// bytes kept.
pub fn save(url: &str, title: &str, markdown: &str, now: u64) -> Result<usize, CallError> {
    exec(
        "INSERT INTO docs_pages (url, title, markdown, read, cut) VALUES (?, ?, ?, ?, 0)
         ON CONFLICT (url) DO UPDATE SET title = excluded.title, markdown = excluded.markdown, read = excluded.read,
           cut = CASE WHEN title = excluded.title AND markdown = excluded.markdown THEN cut ELSE 0 END",
        &(url, title, markdown, now),
    )?;
    Ok(markdown.len())
}

/// Cut up to [`SECTIONS`] sections of the pages whose sections are not all of
/// their Markdown's, in place of those cut from the Markdown before. Answers
/// whether there was any such page.
pub fn cut() -> Result<bool, CallError> {
    let mut room = SECTIONS;
    let mut any = false;
    while room > 0 {
        let Some((url, title, markdown, from)) = rows::<(String, String, String, usize)>(
            "SELECT url, title, markdown, cut FROM docs_pages WHERE cut IS NOT NULL LIMIT 1",
            &[(); 0],
        )?
        .pop() else {
            break;
        };
        any = true;
        let sections: Vec<(String, String, String)> = Section::split(&title, &markdown)
            .into_iter()
            .skip(from)
            .take(room)
            .map(|section| (section.anchor, section.heading, section.body))
            .collect();
        let next = from + sections.len();
        // Those past the page's last section go once it is cut.
        let last = sections.len() < room;
        let dropped = rows::<(u8,)>(
            "DELETE FROM docs_sections WHERE id IN (
               SELECT id FROM docs_sections WHERE url = ?1 AND position >= ?2 AND (?3 OR position < ?4)
                ORDER BY position LIMIT ?5)
             RETURNING 1",
            &(&url, from, last, next, room),
        )?
        .len();
        if !sections.is_empty() {
            exec(
                "INSERT INTO docs_sections (url, position, anchor, heading, body)
                 SELECT ?1, ?2 + key, value ->> 0, value ->> 1, value ->> 2 FROM json_each(?3) ORDER BY key",
                &(&url, from, &sections),
            )?;
        }
        let done = last && dropped < room;
        exec(
            "UPDATE docs_pages SET cut = ? WHERE url = ?",
            &((!done).then_some(next), &url),
        )?;
        room -= sections.len().max(dropped);
    }
    Ok(any)
}

/// Whether some page's sections are not all of its Markdown's.
pub fn uncut() -> Result<bool, CallError> {
    Ok(!rows::<(u8,)>(
        "SELECT 1 FROM docs_pages WHERE cut IS NOT NULL LIMIT 1",
        &[(); 0],
    )?
    .is_empty())
}

/// Drop pages the site's sitemaps no longer list, and their sections,
/// [`SECTIONS`] of each at most. Answers whether some may be left.
pub fn prune() -> Result<bool, CallError> {
    let sections = rows::<(u8,)>(
        "DELETE FROM docs_sections WHERE id IN (
           SELECT id FROM docs_sections WHERE url NOT IN (SELECT url FROM crawl_urls) LIMIT ?)
         RETURNING 1",
        &(SECTIONS,),
    )?;
    if sections.len() == SECTIONS {
        return Ok(true);
    }
    let pages = rows::<(u8,)>(
        "DELETE FROM docs_pages WHERE url IN (
           SELECT url FROM docs_pages WHERE url NOT IN (SELECT url FROM crawl_urls) LIMIT ?)
         RETURNING 1",
        &(SECTIONS,),
    )?;
    Ok(pages.len() == SECTIONS)
}

/// The sections that match any word of `query` but its stopwords, best first:
/// those matching more of its words, and in their headings, rank higher.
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
    Ok(rows::<(String, String, String, String, String)>(
        "SELECT s.url, (SELECT title FROM docs_pages WHERE url = s.url), s.heading, s.anchor, snippet(docs_search, 1, '', '', '…', 24)
           FROM docs_search
           JOIN docs_sections s ON s.id = docs_search.rowid
          WHERE docs_search MATCH ? AND s.url IN (SELECT url FROM crawl_urls)
          ORDER BY bm25(docs_search, ?, 1.0) LIMIT ?",
        &(words.join(" OR "), HEADING, HITS),
    )?
    .into_iter()
    .map(|(url, title, heading, anchor, excerpt)| Hit {
        url,
        title,
        heading,
        anchor,
        excerpt,
    })
    .collect())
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
    let mut lines = Vec::new();
    for (url, heading, anchor, body) in sections {
        for line in body
            .lines()
            .filter(|line| line.to_lowercase().contains(&needle))
        {
            if lines.len() == LINES {
                return Ok(lines);
            }
            lines.push(Line {
                url: url.clone(),
                heading: heading.clone(),
                anchor: anchor.clone(),
                line: line.trim().to_owned(),
            });
        }
    }
    Ok(lines)
}

/// The page at `url`, or its section under `anchor`.
pub fn read(url: &str, anchor: Option<&str>) -> Result<Option<Document>, CallError> {
    let mut found = match anchor {
        None => rows::<(String, String)>(
            "SELECT title, markdown FROM docs_pages
              WHERE url = ? AND url IN (SELECT url FROM crawl_urls)",
            &(url,),
        )?,
        Some(anchor) => rows::<(String, String)>(
            "SELECT p.title, s.body FROM docs_pages p
                    JOIN docs_sections s ON s.url = p.url AND s.anchor = ?2
              WHERE p.url = ?1 AND p.url IN (SELECT url FROM crawl_urls)
              ORDER BY s.position",
            &(url, anchor),
        )?,
    };
    Ok(found.pop().map(|(title, markdown)| Document {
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

/// Current index status and the list of indexed pages.
pub fn status(site: String) -> Result<Status, CallError> {
    let (listed,) = rows::<(u64,)>("SELECT count(*) FROM crawl_urls", &[(); 0])?
        .pop()
        .unwrap_or((0,));
    let (failed,) = rows::<(u64,)>(
        "SELECT count(*) FROM crawl_pages
          WHERE url IN (SELECT url FROM crawl_urls) AND (status < 200 OR status >= 300)",
        &[(); 0],
    )?
    .pop()
    .unwrap_or((0,));
    let items: Vec<IndexedPage> = rows::<(String, String, u64, u64, u64)>(
        "SELECT p.url, p.title, count(s.id), length(CAST(p.markdown AS BLOB)), p.read
           FROM docs_pages p
           LEFT JOIN docs_sections s ON s.url = p.url
          WHERE p.url IN (SELECT url FROM crawl_urls)
          GROUP BY p.url
          ORDER BY p.url",
        &[(); 0],
    )?
    .into_iter()
    .map(|(url, title, sections, bytes, read)| IndexedPage {
        url,
        title,
        sections,
        bytes,
        read,
    })
    .collect();
    let pages = items.len() as u64;
    let sections = items.iter().map(|p| p.sections).sum();
    let bytes = items.iter().map(|p| p.bytes).sum();
    let crawled_at = items.iter().map(|p| p.read).max().unwrap_or(0);
    Ok(Status {
        site,
        listed,
        pages,
        sections,
        bytes,
        failed,
        crawled_at,
        items,
    })
}
