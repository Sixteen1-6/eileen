//! Numbers as words, the American way without "and": "one hundred five".

use super::{Speaker, Spoken};

/// The most digits read as one number; a longer one is read digit by digit.
const MAX_CARDINAL: usize = 15;

/// The most digits read one by one. The rest are counted, not read.
const MAX_DIGITS: usize = 20;

const SMALL: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] =
    ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
const SCALES: [(u64, &str); 5] = [
    (1_000_000_000_000, "trillion"),
    (1_000_000_000, "billion"),
    (1_000_000, "million"),
    (1_000, "thousand"),
    (1, ""),
];

/// A number as written: its whole part's digits without commas, and the digits after its point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Number<'t> {
    pub(super) whole: String,
    pub(super) fraction: Option<&'t str>,
    /// Whether commas group the whole part, which a year never has.
    pub(super) grouped: bool,
}

impl<'t> Number<'t> {
    /// The number `text` opens with, and what follows it.
    pub(super) fn split(text: &'t str) -> Option<(Self, &'t str)> {
        let (digits, mut rest) = digits(text);
        let mut whole = digits.to_owned();
        let mut grouped = false;
        while !whole.is_empty()
            && let Some((group, tail)) = rest.strip_prefix(',').map(self::digits)
            && group.len() == 3
        {
            whole.push_str(group);
            rest = tail;
            grouped = true;
        }
        let fraction = rest.strip_prefix('.').map(self::digits).filter(|(f, _)| !f.is_empty());
        if let Some((_, tail)) = fraction {
            rest = tail;
        }
        let fraction = fraction.map(|(fraction, _)| fraction);
        (!whole.is_empty() || fraction.is_some())
            .then_some((Self { whole, fraction, grouped }, rest))
    }

    /// The whole part, when it fits.
    pub(super) fn value(&self) -> Option<u64> {
        self.whole.parse().ok()
    }

    /// Whether exactly one is counted, so its unit is singular.
    pub(super) fn is_one(&self) -> bool {
        self.fraction.is_none() && self.value() == Some(1)
    }
}

/// `text` as its leading digits and what follows them.
pub(super) fn digits(text: &str) -> (&str, &str) {
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    (text.strip_suffix(rest).unwrap_or(text), rest)
}

/// Whether `text` is digits alone, and at least one.
pub(super) fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// The value of `text`, when it is digits within `range`.
pub(super) fn within(text: &str, range: std::ops::RangeInclusive<u64>) -> Option<u64> {
    let value = all_digits(text).then(|| text.parse().ok()).flatten()?;
    range.contains(&value).then_some(value)
}

fn small(n: u64) -> &'static str {
    usize::try_from(n).ok().and_then(|n| SMALL.get(n)).copied().unwrap_or_default()
}

fn tens(n: u64) -> &'static str {
    usize::try_from(n / 10).ok().and_then(|n| TENS.get(n)).copied().unwrap_or_default()
}

impl Speaker<'_> {
    /// A number with its decimals: "three point one four".
    pub(super) fn number(&mut self, number: &Number<'_>) {
        if !number.whole.is_empty() {
            self.digit_string(&number.whole);
        }
        if let Some(fraction) = number.fraction {
            self.say("point");
            self.each_digit(fraction);
        }
    }

    /// Digits read as a number, or one by one when they are a code: a leading zero, or more of
    /// them than anyone reads as a number.
    pub(super) fn digit_string(&mut self, digits: &str) {
        let code = digits.len() > MAX_CARDINAL || (digits.len() > 1 && digits.starts_with('0'));
        match digits.parse() {
            Ok(value) if !code => self.cardinal(value),
            _ => self.each_digit(digits),
        }
    }

    pub(super) fn each_digit(&mut self, digits: &str) {
        for digit in digits.chars().take(MAX_DIGITS).filter_map(|c| c.to_digit(10)) {
            self.say(small(digit.into()));
        }
        if let Some(left @ 1..) = digits.len().checked_sub(MAX_DIGITS) {
            self.say("and");
            self.cardinal(u64::try_from(left).unwrap_or(u64::MAX));
            self.say("more digits");
        }
    }

    pub(super) fn cardinal(&mut self, value: u64) {
        if value == 0 {
            return self.say("zero");
        }
        for (size, scale) in SCALES {
            let group = value / size % 1_000;
            if group > 0 {
                self.below_thousand(group);
                self.say(scale);
            }
        }
    }

    fn below_thousand(&mut self, value: u64) {
        if value >= 100 {
            self.say(small(value / 100));
            self.say("hundred");
        }
        self.below_hundred(value % 100);
    }

    /// Two digits as a number; zero says nothing.
    fn below_hundred(&mut self, value: u64) {
        if value >= 20 {
            self.say(tens(value));
            self.below_hundred(value % 10);
        } else if value > 0 {
            self.say(small(value));
        }
    }

    /// Two digits after an hour or a century: "oh five", "thirty".
    pub(super) fn two_digits(&mut self, value: u64) {
        if value < 10 {
            self.say("oh");
        }
        self.cardinal(value);
    }

    /// "twenty first".
    pub(super) fn ordinal(&mut self, value: u64) {
        self.cardinal(value);
        self.make_ordinal();
    }

    /// Makes the number just said an ordinal: "twenty one" is "twenty first".
    pub(super) fn make_ordinal(&mut self) {
        self.reword_last(|last| match last {
            "one" => "first".into(),
            "two" => "second".into(),
            "three" => "third".into(),
            "five" => "fifth".into(),
            "eight" => "eighth".into(),
            "nine" => "ninth".into(),
            "twelve" => "twelfth".into(),
            _ => last
                .strip_suffix('y')
                .map_or_else(|| format!("{last}th"), |ten| format!("{ten}ieth")),
        });
    }

    /// A year, or another four digits read in pairs: "nineteen eighty four", "twenty oh five",
    /// "eighty eighty".
    pub(super) fn pairs(&mut self, value: u64) {
        let (century, rest) = (value / 100, value % 100);
        if value % 1_000 < 10 || !(1_000..10_000).contains(&value) {
            return self.cardinal(value);
        }
        self.cardinal(century);
        if rest == 0 {
            self.say("hundred");
        } else {
            self.two_digits(rest);
        }
    }

    /// "nineteen nineties", "two thousands".
    pub(super) fn decade(&mut self, value: u64) {
        self.pairs(value);
        self.more_of_last();
    }

    /// Makes the last number word plural: "nineties", "sixes".
    pub(super) fn more_of_last(&mut self) {
        self.reword_last(|last| match last.strip_suffix('y') {
            Some(ten) => format!("{ten}ies"),
            None if last.ends_with('x') => format!("{last}es"),
            None => format!("{last}s"),
        });
    }

    fn reword_last(&mut self, reword: impl FnOnce(&str) -> String) {
        if let Some(Spoken::Word(last)) = self.out.last_mut() {
            *last = reword(last).into();
        }
    }
}
