//! Inbound filters for canonical three-level KNX group addresses.
use aimdb_core::{ExactGrammar, Spans, TopicFilter, TopicGrammar, TopicPattern};
use alloc::{boxed::Box, format, string::String};

/// Each level accepts a literal, `*`, or `{name}`. A lone `{name..}`
/// captures the entire group address.
#[derive(Debug, Clone, Copy, Default)]
pub struct KnxGrammar;

const LIMITS: [u8; 3] = [31, 7, 255];

fn levels(s: &str) -> Option<[&str; 3]> {
    let mut parts = s.split('/');
    let fields = [parts.next()?, parts.next()?, parts.next()?];
    parts.next().is_none().then_some(fields)
}

fn valid_level(s: &str, max: u8) -> bool {
    (s == "0" || !s.starts_with('0'))
        && s.bytes().all(|b| b.is_ascii_digit())
        && s.parse::<u8>().is_ok_and(|n| n <= max)
}

struct KnxFilter {
    filter: String,
    captures: [Option<usize>; 3],
    whole_address: bool,
}

impl TopicGrammar for KnxGrammar {
    fn compile(&self, pattern: &TopicPattern<'_>) -> Result<Box<dyn TopicFilter>, String> {
        let topic = pattern.as_str();
        if !pattern.has_captures() && !topic.contains('*') {
            return ExactGrammar.compile(pattern);
        }
        let whole_address = matches!(
            pattern.parts(),
            [aimdb_core::PatternPart::Capture { multi: true, .. }]
        );
        let fields = if whole_address {
            ["*"; 3]
        } else {
            levels(topic).ok_or_else(|| format!("'{topic}': expected main/middle/sub"))?
        };
        let mut normalized = fields;
        let mut captures = [None; 3];
        let mut next = 0;
        for (i, field) in fields.into_iter().enumerate() {
            if let Some(name) = field.strip_prefix('{').and_then(|f| f.strip_suffix('}')) {
                // Core validated the names. Require exactly one single-level capture.
                if name.contains(['{', '}', '.']) {
                    return Err(format!("'{field}': expected one capture per level"));
                }
                captures[i] = Some(next);
                next += 1;
                normalized[i] = "*";
            } else if field != "*" && !valid_level(field, LIMITS[i]) {
                return Err(format!(
                    "'{field}': expected 0..={}, '*' or a capture",
                    LIMITS[i]
                ));
            }
        }
        Ok(Box::new(KnxFilter {
            filter: normalized.join("/"),
            captures,
            whole_address,
        }))
    }

    fn covers(&self, a: &str, b: &str) -> bool {
        if a == b {
            return true;
        }
        let (Some(a), Some(b)) = (levels(a), levels(b)) else {
            return false;
        };
        (0..3).all(|i| a[i] == b[i] || (a[i] == "*" && valid_level(b[i], LIMITS[i])))
    }
}

impl TopicFilter for KnxFilter {
    fn filter(&self) -> &str {
        &self.filter
    }
    fn is_literal(&self) -> bool {
        false
    }

    fn matches(&self, topic: &str, spans: &mut Spans) -> bool {
        let Some(fields) = levels(topic) else {
            return false;
        };
        let mut start = 0;
        for (i, (field, rule)) in fields.into_iter().zip(self.filter.split('/')).enumerate() {
            if !valid_level(field, LIMITS[i]) || (rule != "*" && rule != field) {
                return false;
            }
            let end = start + field.len();
            if let Some(index) = self.captures[i] {
                spans[index] = (start as u16, end as u16);
            }
            start = end + 1;
        }
        if self.whole_address {
            spans[0] = (0, topic.len() as u16);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn compile(s: &str) -> Result<Box<dyn TopicFilter>, String> {
        KnxGrammar.compile(&TopicPattern::parse(s).unwrap())
    }

    #[test]
    fn matches_and_captures_canonical_addresses() {
        let f = compile("{main}/7/{sub}").unwrap();
        let mut spans = [(0, 0); aimdb_core::MAX_CAPTURES];
        assert_eq!(f.filter(), "*/7/*");
        assert!(f.matches("31/7/255", &mut spans));
        assert_eq!(&spans[..2], &[(0, 2), (5, 8)]);
        for s in [
            "32/7/0", "0/8/0", "0/7/256", "0/0/0", "01/7/2", "0/7", "0/7/1/2",
        ] {
            assert!(!f.matches(s, &mut spans));
        }
        let all = compile("{main}/{middle}/{sub}").unwrap();
        assert_eq!(all.filter(), "*/*/*");
        assert!(all.matches("0/0/0", &mut spans));
        assert_eq!(&spans[..3], &[(0, 1), (2, 3), (4, 5)]);
        assert!(compile("{address..}").unwrap().matches("1/0/7", &mut spans));
        assert_eq!(spans[0], (0, 5));
        assert!(compile("1/0/7").unwrap().is_literal());
        for s in [
            "1/{sub}",
            "1/0/{sub..}",
            "1/{a}{b}/0",
            "32/*/*",
            "*/8/*",
            "*/*/256",
        ] {
            assert!(compile(s).is_err());
        }
    }

    #[test]
    fn coverage_respects_ranges_and_fixed_levels() {
        assert!(KnxGrammar.covers("*/*/*", "1/*/2"));
        assert!(KnxGrammar.covers("1/*/*", "1/7/255"));
        assert!(!KnxGrammar.covers("1/*/*", "*/*/*"));
        assert!(!KnxGrammar.covers("*/*/*", "1/8/0"));
        assert!(!KnxGrammar.covers("*/*/*", "1/7"));
    }
}
