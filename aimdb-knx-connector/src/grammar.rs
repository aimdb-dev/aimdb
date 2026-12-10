//! Inbound filters for canonical three-level KNX group addresses.
use aimdb_core::{ExactGrammar, PatternPart, Spans, TopicFilter, TopicGrammar, TopicPattern};
use alloc::{
    boxed::Box,
    format,
    string::{String, ToString},
    vec::Vec,
};

/// Each level accepts a literal, `*`, or `{name}`. A lone `{name..}`
/// captures the entire group address.
#[derive(Debug, Clone, Copy, Default)]
pub struct KnxGrammar;

const LIMITS: [u8; 3] = [31, 7, 255];

/// One canonical level: decimal digits, no leading zero, at most `max`.
fn level(s: &str, max: u8) -> Option<u8> {
    let canonical = (s == "0" || !s.starts_with('0')) && s.bytes().all(|b| b.is_ascii_digit());
    canonical
        .then(|| s.parse().ok())
        .flatten()
        .filter(|&n| n <= max)
}

/// The levels of a canonical `main/middle/sub` address, with their spans.
fn address(topic: &str) -> Option<[(u8, (u16, u16)); 3]> {
    let mut out = [(0, (0, 0)); 3];
    let mut fields = topic.split('/');
    let mut start = 0;
    for (slot, max) in out.iter_mut().zip(LIMITS) {
        let field = fields.next()?;
        let end = start + field.len();
        *slot = (level(field, max)?, (start as u16, end as u16));
        start = end + 1;
    }
    fields.next().is_none().then_some(out)
}

#[derive(Debug, Clone, Copy)]
enum Rule {
    Any,
    Exact(u8),
    /// Writes the level to capture `i`.
    Capture(usize),
}

enum KnxFilter {
    /// `{name..}`: any valid address, captured whole.
    WholeAddress,
    Levels {
        filter: String,
        rules: [Rule; 3],
    },
}

fn put(rules: &mut [Option<Rule>; 3], i: usize, rule: Rule, topic: &str) -> Result<(), String> {
    match rules.get_mut(i) {
        Some(slot @ None) => {
            *slot = Some(rule);
            Ok(())
        }
        Some(Some(_)) => Err(format!(
            "'{topic}': expected one literal, '*' or capture per level"
        )),
        None => Err(format!("'{topic}': expected main/middle/sub")),
    }
}

impl TopicGrammar for KnxGrammar {
    fn compile(&self, pattern: &TopicPattern<'_>) -> Result<Box<dyn TopicFilter>, String> {
        let topic = pattern.as_str();
        if let [PatternPart::Capture { name, multi }] = pattern.parts() {
            return if *multi {
                Ok(Box::new(KnxFilter::WholeAddress))
            } else {
                Err(format!(
                    "'{topic}': capture the whole address with '{{{name}..}}'"
                ))
            };
        }
        let mut rules = [None; 3];
        let mut i = 0;
        let mut captures = 0;
        for part in pattern.parts() {
            match part {
                PatternPart::Text(text) => {
                    for (n, field) in text.split('/').enumerate() {
                        if n > 0 {
                            i += 1;
                        }
                        if field.is_empty() {
                            continue;
                        }
                        let rule = match LIMITS.get(i) {
                            Some(_) if field == "*" => Rule::Any,
                            Some(&max) => Rule::Exact(level(field, max).ok_or_else(|| {
                                format!("'{field}': expected 0..={max}, '*' or a capture")
                            })?),
                            None => return Err(format!("'{topic}': expected main/middle/sub")),
                        };
                        put(&mut rules, i, rule, topic)?;
                    }
                }
                PatternPart::Capture { multi: true, .. } => {
                    return Err(format!(
                        "'{topic}': a '..' capture must be the whole address"
                    ));
                }
                PatternPart::Capture { .. } => {
                    put(&mut rules, i, Rule::Capture(captures), topic)?;
                    captures += 1;
                }
            }
        }
        let (2, [Some(main), Some(middle), Some(sub)]) = (i, rules) else {
            return Err(format!("'{topic}': expected main/middle/sub"));
        };
        let rules = [main, middle, sub];
        // Validated literal addresses route exactly.
        if rules.iter().all(|r| matches!(r, Rule::Exact(_))) {
            return ExactGrammar.compile(pattern);
        }
        let filter = rules
            .iter()
            .map(|r| match r {
                Rule::Exact(n) => n.to_string(),
                _ => "*".into(),
            })
            .collect::<Vec<_>>()
            .join("/");
        Ok(Box::new(KnxFilter::Levels { filter, rules }))
    }
}

impl TopicFilter for KnxFilter {
    fn filter(&self) -> &str {
        match self {
            Self::WholeAddress => "*/*/*",
            Self::Levels { filter, .. } => filter,
        }
    }
    fn is_literal(&self) -> bool {
        false
    }

    fn matches(&self, topic: &str, spans: &mut Spans) -> bool {
        let Some(address) = address(topic) else {
            return false;
        };
        let Self::Levels { rules, .. } = self else {
            spans[0] = (0, topic.len() as u16);
            return true;
        };
        for (rule, (value, span)) in rules.iter().zip(address) {
            match *rule {
                Rule::Exact(n) if n != value => return false,
                Rule::Capture(c) => spans[c] = span,
                _ => {}
            }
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
        let wildcard = compile("*/*/*").unwrap();
        assert!(!wildcard.is_literal());
        assert!(wildcard.matches("31/7/255", &mut spans));
        assert!(!wildcard.matches("1/8/0", &mut spans));
        assert!(compile("{address}").err().unwrap().contains("{address..}"));
        for s in [
            "32/0/0",
            "1/8/0",
            "1/0/256",
            "1/0/07",
            "01/0/7",
            "1/7",
            "1/0/7/1",
            "1/{sub}",
            "1/0/{sub..}",
            "1/{a}{b}/0",
            "1{a}/0/0",
            "1//7",
            "1/0/7/",
            "{a}/{b..}",
            "32/*/*",
            "*/8/*",
            "*/*/256",
        ] {
            assert!(compile(s).is_err());
        }
    }
}
