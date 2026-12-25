//! Which versions of a package another one takes, in the ranges npm packages use, such as
//! `^1.2.0 || >=3 <3.4`.
//!
//! A range is read as npm reads it, but for two things, so that none is refused that npm takes. Of
//! the versions before a release, such as `2.0.0-rc.1`, npm goes by the order too, and takes one
//! only where the range names another of the same release; here more of them will do. And a range
//! that npm reads only in part, such as `1.x.3 || 2`, is none here.

/// The three numbers of a version.
type Numbers = [u64; 3];

/// What can stand before a version.
const OPERATORS: [char; 5] = ['<', '>', '=', '~', '^'];
/// Numbers from here on are too large for npm: 2^53 - 1, the last whole number that JavaScript
/// counts right.
const TOO_LARGE: u64 = (1 << 53) - 1;

/// Whether `range` takes `version`. `None` when one of the two is no such thing: a package can
/// also ask for a tag, such as `latest`.
pub(super) fn takes(range: &str, version: &str) -> Option<bool> {
    let version = Version::read(version)?;
    if version.given < 3 {
        return None;
    }
    let mut taken = false;
    for conditions in range.split("||") {
        taken |= all_hold(conditions, &version)?;
    }
    Some(taken)
}

/// Whether each condition of one part of a range holds. A part without any takes every version.
fn all_hold(conditions: &str, version: &Version<'_>) -> Option<bool> {
    if let Some((first, last)) = conditions.split_once(" - ") {
        return Some(holds(">=", first.trim(), version)? && holds("<=", last.trim(), version)?);
    }
    let mut all = true;
    let mut operator = "";
    for word in conditions.split_ascii_whitespace() {
        let number = word.trim_start_matches(OPERATORS);
        let before = word.strip_suffix(number)?;
        // The two can stand apart, as in `>= 1.2.0`.
        if !before.is_empty() && !operator.is_empty() {
            return None;
        }
        operator = if before.is_empty() { operator } else { before };
        if !number.is_empty() {
            all &= holds(operator, number, version)?;
            operator = "";
        }
    }
    operator.is_empty().then_some(all)
}

/// Whether a version is one that this condition takes.
fn holds(operator: &str, number: &str, version: &Version<'_>) -> Option<bool> {
    let own = Version::read(number)?;
    let (numbers, first) = (version.numbers, own.numbers);
    // The first version after all those that start with the parts given.
    let after = own.next(own.given.saturating_sub(1));
    let same = numbers == first;
    Some(match operator {
        // `1.2` takes every 1.2.x, and `*` everything.
        "" | "=" if own.given == 3 => same && version.before == own.before,
        "" | "=" | "~" | "~>" | "^" | "<=" | ">=" if own.given == 0 => true,
        "" | "=" => first <= numbers && numbers < after,
        "~" | "~>" => first <= numbers && numbers < own.next(own.given.min(2) - 1),
        "^" => {
            // The first number that is not zero must stay, or else the last one given.
            let leading = first.iter().position(|number| *number > 0);
            first <= numbers && numbers < own.next(leading.unwrap_or(own.given - 1))
        }
        ">=" => first <= numbers,
        "<" | ">" if own.given == 0 => false,
        "<" => numbers < first || same && version.before.is_some(),
        "<=" if own.before.is_some() => numbers < first || same && version.before.is_some(),
        "<=" => numbers < after,
        ">" => after <= numbers || same && own.before.is_some(),
        _ => return None,
    })
}

/// A version, or the start of one: `1.2` and `1.2.x` have two parts given.
struct Version<'a> {
    /// The parts given, and zeros after them.
    numbers: Numbers,
    given: usize,
    /// What says that it came before the release: the `rc.1` of `2.0.0-rc.1`.
    before: Option<&'a str>,
}

impl<'a> Version<'a> {
    fn read(text: &'a str) -> Option<Self> {
        let split = |text: &'a str, at| match text.split_once(at) {
            Some((text, words)) => (text, Some(words)),
            None => (text, None),
        };
        // A build, as in `1.2.3+5`, makes no difference.
        let (text, build) = split(text.trim_start_matches('v'), '+');
        let (parts, before) = split(text, '-');
        let mut version = Self { numbers: [0; 3], given: 0, before };
        for (at, part) in parts.split('.').enumerate() {
            let number = version.numbers.get_mut(at)?;
            if matches!(part, "x" | "X" | "*") {
                continue;
            }
            // No number can follow a part that may be anything.
            let read = part.parse().ok().filter(|read| *read < TOO_LARGE && at == version.given);
            (*number, version.given) = (read?, at + 1);
        }
        let words_ok = |words: &str| {
            words.split('.').all(|word| {
                !word.is_empty() && word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        };
        let known = build.is_none_or(words_ok)
            && before.is_none_or(|before| version.given == 3 && words_ok(before));
        known.then_some(version)
    }

    /// The first version after all those with the same parts up to this one.
    fn next(&self, last: usize) -> Numbers {
        let mut next = [0; 3];
        for (at, (next, own)) in next.iter_mut().zip(self.numbers).enumerate() {
            if at <= last {
                *next = own + u64::from(at == last);
            }
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::takes;

    /// Each row was read by npm's own code too.
    #[test]
    fn a_range_takes_the_versions_that_npm_takes() {
        for (range, taken, refused) in [
            ("1.2.3", &["1.2.3", "1.2.3+build.5"][..], &["1.2.4", "1.2.2", "1.2.3-rc.1"][..]),
            ("=v1.2.3", &["1.2.3"], &["1.2.4"]),
            ("^1.2.3", &["1.2.3", "1.9.0"], &["1.2.2", "2.0.0", "0.9.0", "2.0.0-rc.1"]),
            ("^0.2.3", &["0.2.3", "0.2.9"], &["0.3.0", "0.2.2", "1.0.0"]),
            ("^0.0.3", &["0.0.3"], &["0.0.4", "0.0.2"]),
            ("^0.0.0", &["0.0.0"], &["0.0.1"]),
            ("^0.0", &["0.0.0", "0.0.9"], &["0.1.0"]),
            ("^0", &["0.0.0", "0.9.9"], &["1.0.0"]),
            ("^1.x", &["1.0.0", "1.9.9"], &["2.0.0", "0.9.9"]),
            ("^*", &["0.0.0", "9.9.9"], &[]),
            ("~1.2.3", &["1.2.3", "1.2.9"], &["1.3.0", "1.2.2"]),
            ("~1.2", &["1.2.0", "1.2.9"], &["1.3.0", "1.1.9"]),
            ("~1", &["1.0.0", "1.9.9"], &["2.0.0", "0.9.9"]),
            ("~>2.1.0", &["2.1.0", "2.1.4"], &["2.2.0"]),
            ("1.2", &["1.2.0", "1.2.9"], &["1.3.0", "1.1.9"]),
            ("1.x", &["1.0.0", "1.9.9"], &["2.0.0"]),
            ("1.2.X", &["1.2.7"], &["1.3.0"]),
            ("1.x.x", &["1.0.0", "1.9.9"], &["2.0.0"]),
            ("=1", &["1.5.0"], &["2.0.0"]),
            ("", &["0.0.0", "9.9.9"], &[]),
            ("*", &["0.0.0", "9.9.9"], &[]),
            ("x", &["3.0.0"], &[]),
            (">=1.2.3", &["1.2.3", "9.0.0"], &["1.2.2"]),
            (">=1.2", &["1.2.0"], &["1.1.9"]),
            (">=*", &["0.0.0"], &[]),
            (">1.2.3", &["1.2.4"], &["1.2.3"]),
            (">1.2", &["1.3.0"], &["1.2.9"]),
            (">1", &["2.0.0"], &["1.9.9"]),
            (">*", &[], &["0.0.0", "9.9.9"]),
            ("<1.2.3", &["1.2.2"], &["1.2.3"]),
            ("<1.2", &["1.1.9"], &["1.2.0"]),
            ("<*", &[], &["0.0.0"]),
            ("<=1.2.3", &["1.2.3"], &["1.2.4"]),
            ("<=1.2", &["1.2.9"], &["1.3.0"]),
            ("<=1", &["1.9.9"], &["2.0.0"]),
            ("<=*", &["9.9.9"], &[]),
            (">= 2.1.2 < 3.0.0", &["2.1.2", "2.9.0"], &["3.0.0", "2.1.1"]),
            (">=1.0.0 <1.10.0", &["1.9.0"], &["1.10.0"]),
            ("1.2.3 - 2.3.4", &["1.2.3", "2.3.4"], &["1.2.2", "2.3.5"]),
            ("1.2 - 2", &["1.2.0", "2.9.9"], &["1.1.9", "3.0.0"]),
            ("^3.25.28 || ^4", &["3.25.28", "4.6.7"], &["3.25.27", "5.0.0"]),
            ("^1||~2.4", &["1.0.0", "2.4.9"], &["2.5.0", "3.0.0"]),
            ("^4 || ^5.0.0-0", &["4.1.0", "5.0.0-beta.2", "5.3.0"], &["6.0.0", "3.0.0"]),
            (">=1.0.0-rc.2", &["1.0.0-rc.2", "1.0.0-rc.3", "1.0.0"], &["0.9.0"]),
            ("<2.0.0-rc.2", &["2.0.0-rc.1", "1.9.0"], &["2.0.0"]),
            ("<=2.0.0-rc.2", &["2.0.0-rc.2", "1.9.0"], &["2.0.0"]),
            (">=1.0.0-rc.1 <1.0.0", &["1.0.0-rc.2"], &["1.0.0"]),
            ("1.0.0-rc.1", &["1.0.0-rc.1"], &["1.0.0", "1.0.0-rc.2"]),
            ("1.0.0-rc-1+a-b", &["1.0.0-rc-1"], &["1.0.0", "1.0.0-rc-2"]),
        ] {
            for (versions, expected) in [(taken, true), (refused, false)] {
                for version in versions {
                    assert_eq!(takes(range, version), Some(expected), "{range:?} and {version}");
                }
            }
        }
    }

    #[test]
    fn a_few_more_versions_before_a_release_are_taken_than_by_npm() {
        for range in ["^1.0.0", "1.x", ">1.4.0", "<=1.5.0", "<1.5.0", ">1.5.0-rc.9", "<1.5.0-beta"]
        {
            assert_eq!(takes(range, "1.5.0-rc.1"), Some(true), "{range}");
        }
        for range in ["^1.6.0", ">1.5.0", "<1.4.9", "1.5.0", "1.5.0-rc.2"] {
            assert_eq!(takes(range, "1.5.0-rc.1"), Some(false), "{range}");
        }
    }

    #[test]
    fn a_tag_or_an_address_is_no_range() {
        for range in [
            "latest",
            "next-11",
            "1.2.3.4",
            "1..2",
            ">",
            ">= <2",
            "=>1.0.0",
            "1.2.3beta",
            "+1.0.0",
            "1.2.3+",
            "2-",
            "1-0",
            "1.2-rc.1",
            "1.2.3-rc..1",
            "1.2.3-rc_1",
            "x.1",
            "1.x.3",
            "1.*.3",
            "9007199254740991.0.0",
            "123456789012345678901.0.0",
            "npm:zod@^3",
            "github:someone/zod",
            "https://example.com/zod.tgz",
        ] {
            assert_eq!(takes(range, "1.0.0"), None, "{range}");
        }
        assert_eq!(takes("<=9007199254740990.0.0", "9007199254740990.0.0"), Some(true));
        for version in ["", "1.0", "1.0.x", "latest", "-1.0.0", "1.0.0-", "1.0.0-rc..1"] {
            assert_eq!(takes("*", version), None, "{version:?}");
        }
    }

    /// npm reads these too: it leaves out what it does not know, or does not look at it.
    #[test]
    fn a_range_that_npm_reads_only_in_part_is_none() {
        for range in ["1.x.3 || 2", "^1 next", "^1.x.3", "1.x.3 - 2", "1.2.x-rc.1", "<=1.2.x-rc.1"]
        {
            assert_eq!(takes(range, "3.0.0"), None, "{range}");
        }
    }
}
