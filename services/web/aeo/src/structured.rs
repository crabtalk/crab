use crate::report::{Code, Finding, Level};
use webpage::{page::Page, structured::Block};

/// The page's JSON-LD blocks, with a finding when one is invalid.
pub(crate) fn inspect(page: &Page, findings: &mut Vec<Finding>) -> Vec<Block> {
    let blocks = Block::all(page);
    if blocks.iter().any(|block| block.error.is_some()) {
        findings.push(Finding::new(Code::InvalidStructuredData, Level::Warning, "A JSON-LD block has invalid JSON or an invalid root, @type or @graph shape; see its error."));
    }
    blocks
}
