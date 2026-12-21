//! What holds a number: money, dates, times, versions, ranges, measures and counts.

use super::numbers::{Number, all_digits, digits, within};
use super::tables::{self, MONTHS};
use super::{Place, Speaker, Spoken, Stop, split_while};

/// Words after which a four-digit number is a year even before 1600.
const YEAR_CUES: [&str; 10] =
    ["in", "since", "until", "before", "after", "by", "from", "to", "around", "year"];

/// Words after which a number with one point is a version: "Python 3.12" is not a decimal.
const VERSION_CUES: [&str; 18] = [
    "version", "release", "python", "node", "rust", "java", "go", "php", "ruby", "swift", "kotlin",
    "ubuntu", "macos", "ios", "android", "windows", "chrome", "kernel",
];

/// Words after which three digits are a code: "error four oh four".
const CODE_CUES: [&str; 4] = ["error", "status", "code", "http"];

/// Words after which "12/21" is a date.
const DATE_CUES: [&str; 8] = ["on", "by", "until", "before", "after", "since", "from", "due"];

fn cued(at: Place<'_>, cues: &[&str]) -> bool {
    cues.iter().any(|cue| cue.eq_ignore_ascii_case(at.before))
}

/// Whether `text` opens as a number or an amount of money.
fn is_amount(text: &str) -> bool {
    let bare = text.strip_prefix(|c| tables::currency(c).is_some()).unwrap_or(text);
    bare.strip_prefix('.').unwrap_or(bare).starts_with(|c: char| c.is_ascii_digit())
}

/// Whether `text` is AM or PM, in any of its spellings.
fn is_half_day(text: &str) -> bool {
    ["am", "pm", "a.m", "p.m"].iter().any(|half| half.eq_ignore_ascii_case(text))
}

impl Speaker<'_> {
    /// Reads a piece that opens with a number, and tells how many pieces after it went with it.
    pub(super) fn quantity(&mut self, at: Place<'_>) -> Option<usize> {
        const SIGNS: [(&str, &str); 8] = [
            ("<=", "at most"),
            (">=", "at least"),
            ("<", "less than"),
            (">", "more than"),
            ("=", "equals"),
            ("~", "about"),
            ("-", "minus"),
            ("+", "plus"),
        ];
        let signed = SIGNS
            .iter()
            .find_map(|(sign, words)| Some((*words, at.core.strip_prefix(sign)?)))
            .filter(|(_, amount)| is_amount(amount));
        if let Some((words, amount)) = signed {
            self.say(words);
            return Some(self.amount(Place { core: amount, ..at }));
        }
        is_amount(at.core).then(|| self.amount(at))
    }

    fn amount(&mut self, at: Place<'_>) -> usize {
        let read = self
            .money(at)
            .or_else(|| self.date(at))
            .or_else(|| self.clock(at))
            .or_else(|| self.release(at.core).then_some(0))
            .or_else(|| self.range(at))
            .or_else(|| self.decades(at).then_some(0))
            .or_else(|| self.measure(at));
        read.unwrap_or_else(|| {
            self.name(at);
            0
        })
    }

    /// "$5.99", "$1.2M", "$5 million", "$20/month".
    fn money(&mut self, at: Place<'_>) -> Option<usize> {
        let sign = at.core.chars().next()?;
        let [one, more, cent, cents] = tables::currency(sign)?;
        let (mut number, rest) = Number::split(at.core.strip_prefix(sign)?)?;
        if rest.starts_with('-') {
            return None;
        }
        let (short, tail) = split_while(rest, |_, c| c.is_ascii_alphabetic());
        let attached = tables::scale(short);
        let apart = at.after.filter(|_| rest.is_empty()).and_then(tables::scale);
        if let Some(scale) = attached.or(apart) {
            self.number(&number);
            self.say(scale);
            self.say(more);
            self.counted(tail);
            return Some(usize::from(apart.is_some()));
        }
        let hundredths = number.fraction.filter(|f| f.len() == 2).and_then(|f| within(f, 0..=99));
        if hundredths.is_some() {
            number.fraction = None;
        }
        let small = hundredths.filter(|&hundredths| hundredths > 0);
        if small.is_none() || number.value() != Some(0) {
            self.number(&number);
            self.say(if number.is_one() { one } else { more });
            if small.is_some() {
                self.say("and");
            }
        }
        if let Some(small) = small {
            self.cardinal(small);
            self.say(if small == 1 { cent } else { cents });
        }
        self.counted(rest);
        Some(0)
    }

    /// What is left after an amount: "/month", "/user/month", "+".
    fn counted(&mut self, rest: &str) {
        let mut parts = rest.split('/');
        self.symbols(parts.next().unwrap_or_default());
        for per in parts.filter(|per| !per.is_empty()) {
            self.say("per");
            match tables::per(per) {
                Some(per) => self.say(per),
                None => self.symbols(per),
            }
        }
    }

    /// Dates in digits, common fractions, and telephone numbers: digits parted by dashes or
    /// slashes.
    fn date(&mut self, at: Place<'_>) -> Option<usize> {
        let (day, time) = at.core.split_once('T').unwrap_or((at.core, ""));
        if let &[year, month, date] = day.split('-').collect::<Vec<_>>().as_slice()
            && year.len() == 4
            && let Some(year) = within(year, 0..=9_999)
        {
            let (month, date) = (within(month, 1..=12)?, within(date, 1..=31)?);
            self.day(month, date, Some(year));
            if let Some(time) = time.get(..5) {
                self.clock(at.alone(time));
            }
            return Some(0);
        }
        let read = match *at.core.split('/').collect::<Vec<_>>().as_slice() {
            [first, second, year] => self.slashed_date(first, second, year),
            [first, second] => self.slashed(at, first, second),
            _ => self.telephone(at.core),
        };
        read.then_some(0)
    }

    /// "December twenty first, twenty twenty six".
    fn day(&mut self, month: u64, date: u64, year: Option<u64>) {
        let name = month.checked_sub(1).and_then(|m| MONTHS.get(usize::try_from(m).ok()?));
        self.say(name.copied().unwrap_or_default());
        self.ordinal(date);
        if let Some(year) = year {
            self.pause(',');
            self.pairs(year);
        }
    }

    /// "12/21/2026" the American way, or with the day first where only that is a date.
    fn slashed_date(&mut self, first: &str, second: &str, year: &str) -> bool {
        let parts = (within(first, 1..=31), within(second, 1..=31), within(year, 0..=9_999));
        let (Some(first), Some(second), Some(value)) = parts else { return false };
        let value = match year.len() {
            4 => value,
            2 if value < 70 => 2_000 + value,
            2 => 1_900 + value,
            _ => return false,
        };
        let (month, date) = if first > 12 { (second, first) } else { (first, second) };
        if month > 12 {
            return false;
        }
        self.day(month, date, Some(value));
        true
    }

    /// Two numbers with a slash between them: a date after a word that wants one, a common
    /// fraction, "24/7", or so many out of so many.
    fn slashed(&mut self, at: Place<'_>, first: &str, second: &str) -> bool {
        let parts = (within(first, 0..=u64::MAX), within(second, 0..=u64::MAX));
        let (Some(first), Some(second)) = parts else { return false };
        if cued(at, &DATE_CUES) && (1..=12).contains(&first) && (1..=31).contains(&second) {
            self.day(first, second, None);
            return true;
        }
        self.cardinal(first);
        match second {
            2 | 3 | 4 | 8 if (1..second).contains(&first) => match (second, first) {
                (2, _) => self.say("half"),
                (4, 1) => self.say("quarter"),
                (4, _) => self.say("quarters"),
                (_, 1) => self.ordinal(second),
                _ => self.fractions(second),
            },
            _ => {
                if !matches!((first, second), (24, 7) | (50, 50)) {
                    self.say(if first <= second { "out of" } else { "over" });
                }
                self.cardinal(second);
            }
        }
        true
    }

    /// "thirds", "eighths".
    fn fractions(&mut self, value: u64) {
        self.ordinal(value);
        if let Some(Spoken::Word(last)) = self.out.last_mut() {
            last.to_mut().push('s');
        }
    }

    /// Digits in the groups of a telephone number, each group followed by a pause.
    fn telephone(&mut self, core: &str) -> bool {
        let groups: Vec<&str> = core.split('-').collect();
        let sizes: Vec<usize> = groups.iter().map(|group| group.len()).collect();
        let shape = matches!(sizes.as_slice(), [1, 3, 3, 4] | [3, 3, 4] | [3, 4]);
        // "100-2000" is a range.
        let round = groups.first().is_some_and(|first| first.ends_with("00")) && groups.len() == 2;
        if !shape || round || !groups.iter().all(|group| all_digits(group)) {
            return false;
        }
        for (index, group) in groups.iter().enumerate() {
            if index > 0 {
                self.pause(',');
            }
            self.each_digit(group);
        }
        true
    }

    /// "4:05 PM", "16:30", "1:02:03", and "16:9" as a ratio.
    fn clock(&mut self, at: Place<'_>) -> Option<usize> {
        let letters = at.core.trim_start_matches(|c: char| c.is_ascii_digit() || c == ':');
        let core = at.core.strip_suffix(letters)?;
        let half = Some(letters).filter(|half| is_half_day(half));
        if half.is_none() && !matches!(letters, "" | "Z") {
            return None;
        }
        let fields: Vec<&str> = core.split(':').collect();
        let &[hour, minute, ref seconds @ ..] = fields.as_slice() else { return None };
        if minute.len() != 2 || seconds.len() > 1 {
            // Not a time: a ratio, when both sides are numbers.
            let ratio = seconds.is_empty() && all_digits(minute) && letters.is_empty();
            return ratio.then(|| {
                self.digit_string(hour);
                self.say("to");
                self.digit_string(minute);
                0
            });
        }
        let (hour, minute) = (within(hour, 0..=24)?, within(minute, 0..=59)?);
        if let Some(second) = seconds.first() {
            let second = within(second, 0..=59)?;
            self.cardinal(hour);
            self.two_digits(minute);
            self.two_digits(second);
            return Some(0);
        }
        let apart = at.after.filter(|_| letters.is_empty()).filter(|after| is_half_day(after));
        self.time(hour, minute, half.or(apart));
        Some(usize::from(apart.is_some()))
    }

    fn time(&mut self, hour: u64, minute: u64, half: Option<&str>) {
        match (hour, minute, half) {
            (0 | 24, 0, None) => self.say("midnight"),
            (13..=23, 0, None) => {
                self.cardinal(hour);
                self.say("hundred");
            }
            (_, 0, None) => {
                self.cardinal(hour);
                self.say("o'clock");
            }
            (_, 0, Some(_)) => self.cardinal(hour),
            _ => {
                self.cardinal(hour);
                self.two_digits(minute);
            }
        }
        if let Some(half) = half {
            self.letters(half, false);
            self.stop = Stop::Either;
        }
    }

    /// "1.2.3", "v2", "1.4.0-beta.1" and "192.168.0.1".
    pub(super) fn release(&mut self, core: &str) -> bool {
        /// No version has more parts than this.
        const MAX: usize = 6;
        let named = core.strip_prefix('v');
        let mut parts = Vec::new();
        let mut rest = named.unwrap_or(core);
        while let (part, tail) = digits(rest)
            && !part.is_empty()
        {
            parts.push(part);
            let next =
                tail.strip_prefix('.').filter(|t| t.starts_with(|c: char| c.is_ascii_digit()));
            rest = next.unwrap_or(tail);
            if next.is_none() {
                break;
            }
        }
        let enough = if named.is_some() { 1 } else { 3 };
        if !(enough..=MAX).contains(&parts.len()) || rest.starts_with('_') {
            return false;
        }
        let address = parts.len() == 4 && parts.iter().all(|part| within(part, 0..=255).is_some());
        if named.is_some() {
            self.say("version");
        }
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                self.say(if address { "dot" } else { "point" });
            }
            self.version_part(part);
        }
        if let Some(port) = rest.strip_prefix(':').filter(|_| address) {
            self.port(port);
            return true;
        }
        for part in rest.split(['.', '-', '+']) {
            self.symbols(part);
        }
        true
    }

    /// "twelve", and "oh four" for the 04 of Ubuntu 24.04.
    fn version_part(&mut self, part: &str) {
        match part.strip_prefix('0').and_then(|low| within(low, 1..=9)) {
            Some(low) if part.len() == 2 => self.two_digits(low),
            Some(_) | None => self.digit_string(part),
        }
    }

    /// "port eighty eighty".
    pub(super) fn port(&mut self, port: &str) {
        self.say("port");
        match within(port, 1..=65_535) {
            Some(port) => self.pairs(port),
            None => self.symbols(port),
        }
    }

    /// "5-10%", "$20-$30", "9am-5pm": two amounts with one dash.
    fn range(&mut self, at: Place<'_>) -> Option<usize> {
        let (from, to) = at.core.split_once('-')?;
        if !is_amount(to) || to.contains('-') {
            return None;
        }
        // "$5-10" is five to ten dollars.
        let sign = from.chars().next().filter(|&sign| tables::currency(sign).is_some());
        let shared = sign.filter(|_| !to.starts_with(|c| tables::currency(c).is_some()));
        if let Some(sign) = shared {
            self.amount(at.alone(from.strip_prefix(sign)?));
            self.say("to");
            return Some(self.amount(Place { core: &format!("{sign}{to}"), ..at }));
        }
        self.amount(at.alone(from));
        self.say("to");
        Some(self.amount(Place { core: to, ..at }))
    }

    /// A number and what it counts.
    fn measure(&mut self, at: Place<'_>) -> Option<usize> {
        let (number, rest) = Number::split(at.core)?;
        if rest.is_empty() {
            return Some(self.count(&number, at));
        }
        let (short, tail) = split_while(rest, |_, c| c != '/');
        if let Some((one, more)) = unit(short, at) {
            self.number(&number);
            self.say(if number.is_one() { one } else { more });
            self.counted(tail);
            return Some(0);
        }
        let value = number.value().filter(|_| number.fraction.is_none());
        match (rest, value) {
            ("st" | "nd" | "rd" | "th", Some(value)) => self.ordinal(value),
            ("+", _) => {
                self.number(&number);
                self.say("plus");
            }
            ("x" | "X", _) => {
                self.number(&number);
                self.say("times");
            }
            ("p", Some(lines)) => {
                self.pairs(lines);
                self.letters(rest, false);
            }
            ("k" | "K", _) => {
                self.number(&number);
                self.letters(rest, false);
            }
            ("M" | "B" | "bn", _) => {
                self.number(&number);
                self.say(tables::scale(rest).unwrap_or_default());
            }
            _ if is_half_day(rest) => {
                self.number(&number);
                self.letters(rest, false);
                self.stop = Stop::Either;
            }
            _ => return self.joined(&number, rest, at),
        }
        Some(0)
    }

    /// A number joined to something that is no unit: "1920x1080", "5-minute", "100/day".
    fn joined(&mut self, number: &Number<'_>, rest: &str, at: Place<'_>) -> Option<usize> {
        let side = rest.strip_prefix(['x', 'X']).filter(|side| is_amount(side));
        let word = |c: char| c.is_ascii_alphabetic();
        if let Some(side) = side {
            self.number(number);
            self.say("by");
            return self.measure(Place { core: side, ..at });
        }
        if let Some(noun) = rest.strip_prefix('-').filter(|noun| noun.starts_with(word)) {
            self.number(number);
            self.symbols(noun);
            return Some(0);
        }
        let other = rest.strip_prefix('/')?;
        self.number(number);
        if is_amount(other) {
            self.say("out of");
            return self.measure(Place { core: other, ..at });
        }
        self.counted(rest);
        Some(0)
    }

    /// A number alone, read by what stands around it.
    fn count(&mut self, number: &Number<'_>, at: Place<'_>) -> usize {
        if let Some(after) = at.after {
            let (short, tail) = split_while(after, |_, c| c != '/');
            if let Some((one, more)) = unit(short, at) {
                self.number(number);
                self.say(if number.is_one() { one } else { more });
                self.counted(tail);
                return 1;
            }
            if is_half_day(after) {
                self.number(number);
                self.letters(after, false);
                self.stop = Stop::Either;
                return 1;
            }
        }
        self.bare(number, at);
        0
    }

    fn bare(&mut self, number: &Number<'_>, at: Place<'_>) {
        let length = number.whole.len();
        let value = number.value().filter(|_| !number.grouped && !number.whole.starts_with('0'));
        let (area, line) = at.beyond.split_once('-').unwrap_or_default();
        match (value, number.fraction) {
            // "(415) 555-1234"
            _ if at.lead == "(" && length == 3 && area.len() == 3 && line.len() == 4 => {
                self.each_digit(&number.whole);
            }
            (Some(value), Some(minor)) if cued(at, &VERSION_CUES) => {
                self.cardinal(value);
                self.say("point");
                self.version_part(minor);
            }
            (Some(value), None) if at.before.eq_ignore_ascii_case("port") => self.pairs(value),
            (Some(value @ 100..=999), None) if value % 100 != 0 && cued(at, &CODE_CUES) => {
                self.cardinal(value / 100);
                self.two_digits(value % 100);
            }
            (Some(value), None)
                if (1_600..2_100).contains(&value)
                    || (1_100..1_600).contains(&value)
                        && (value % 100 == 0 || cued(at, &YEAR_CUES)) =>
            {
                self.pairs(value);
            }
            _ => self.number(number),
        }
    }

    /// "1990s", "the 90s", "'90s".
    pub(super) fn decades(&mut self, at: Place<'_>) -> bool {
        let value = at.core.strip_suffix('s').and_then(|years| within(years, 10..=9_990));
        let decade = value.filter(|_| is_decade(at));
        if let Some(value) = decade {
            self.decade(value);
        }
        decade.is_some()
    }
}

/// Whether a number with an "s" is a decade and not seconds.
fn is_decade(at: Place<'_>) -> bool {
    let Some(years) = at.core.strip_suffix('s') else { return false };
    let short =
        years.len() == 2 && (at.lead.ends_with('\'') || cued(at, &["the", "early", "mid", "late"]));
    within(years, 10..=9_990).is_some_and(|years| years % 10 == 0) && (years.len() == 4 || short)
}

/// The unit a number is given in. An "s" after a round number may be a decade, and a whole
/// number with an "m" at once after it, or with other times around it, is minutes.
fn unit(symbol: &str, at: Place<'_>) -> Option<(&'static str, &'static str)> {
    let clock =
        |text: &str| text.starts_with(|c: char| c.is_ascii_digit()) && text.ends_with(['h', 's']);
    let near = at.after.is_some_and(clock) || clock(at.before);
    if symbol == "m" && (near || (at.core.ends_with('m') && !at.core.contains('.'))) {
        return tables::unit("min");
    }
    let decade = symbol == "s" && is_decade(at);
    tables::unit(symbol).filter(|_| !decade)
}
