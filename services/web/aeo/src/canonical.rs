use crate::report::{Code, Finding, Level};
use std::collections::BTreeSet;
use webpage::{
    canonical::{Canonical, LinkHeader, Source},
    page::Page,
};

/// The page's canonical declarations, with findings for missing, invalid,
/// misplaced, repeated and conflicting ones.
pub(crate) fn inspect(
    page: &Page,
    findings: &mut Vec<Finding>,
) -> (Vec<Canonical>, Vec<LinkHeader>) {
    let (declarations, headers) = Canonical::declared(page);
    if headers.iter().any(|header| header.error.is_some()) {
        findings.push(Finding::new(
            Code::InvalidLinkHeader,
            Level::Warning,
            "A Link response header could not be parsed; its declarations are not included.",
        ));
    }
    let applicable: Vec<_> = declarations
        .iter()
        .filter(|item| item.applies_to(page))
        .collect();
    if applicable.is_empty() {
        findings.push(Finding::new(
            Code::MissingCanonical,
            Level::Info,
            "No canonical link applicable to this page was found.",
        ));
    }
    if declarations.iter().any(|item| item.target.is_none()) {
        findings.push(Finding::new(
            Code::InvalidCanonical,
            Level::Warning,
            "A canonical link has no valid HTTP or HTTPS target.",
        ));
    }
    if declarations
        .iter()
        .any(|item| matches!(item.source, Source::HtmlBody))
    {
        findings.push(Finding::new(
            Code::CanonicalOutsideHead,
            Level::Warning,
            "A canonical HTML link is outside the head and is not used by this report.",
        ));
    }
    if applicable.len() > 1 {
        findings.push(Finding::new(
            Code::MultipleCanonicals,
            Level::Warning,
            "Multiple canonical links apply to this page; the report uses the first declaration.",
        ));
    }
    let targets: BTreeSet<_> = applicable
        .iter()
        .filter_map(|item| item.target.as_deref())
        .collect();
    if targets.len() > 1 {
        findings.push(Finding::new(
            Code::ConflictingCanonicals,
            Level::Warning,
            "Canonical declarations identify different targets.",
        ));
    }
    (declarations, headers)
}
