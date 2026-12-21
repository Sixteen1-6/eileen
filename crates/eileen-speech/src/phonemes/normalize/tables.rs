//! The fixed lists behind the reading rules: units, abbreviations, file name endings, and
//! which names in capitals are words.

pub(super) const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// The month a name or its short form stands for.
pub(super) fn month(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    let short = name.len() == 3 || name == "sept";
    let mut months = MONTHS.iter().copied();
    months.find(|month| *month == name || (short && month.starts_with(&name)))
}

/// Short forms of days that are no other word.
fn weekday(short: &str) -> Option<&'static str> {
    Some(match short {
        "Mon" => "monday",
        "Tue" | "Tues" => "tuesday",
        "Wed" => "wednesday",
        "Thu" | "Thur" | "Thurs" => "thursday",
        "Fri" => "friday",
        _ => return None,
    })
}

/// A currency's sign as its unit and hundredth, each for one and for more.
pub(super) const fn currency(sign: char) -> Option<[&'static str; 4]> {
    Some(match sign {
        '$' => ["dollar", "dollars", "cent", "cents"],
        '\u{20ac}' => ["euro", "euros", "cent", "cents"],
        '\u{a3}' => ["pound", "pounds", "penny", "pence"],
        '\u{a5}' => ["yen", "yen", "sen", "sen"],
        '\u{20b9}' => ["rupee", "rupees", "paisa", "paise"],
        _ => return None,
    })
}

/// The large number a letter or word after an amount stands for.
pub(super) fn scale(suffix: &str) -> Option<&'static str> {
    Some(match suffix {
        "k" | "K" | "thousand" => "thousand",
        "m" | "M" | "mm" | "MM" | "million" => "million",
        "b" | "B" | "bn" | "billion" => "billion",
        "t" | "T" | "tn" | "trillion" => "trillion",
        _ => return None,
    })
}

/// A unit after a number, said for one and for more.
pub(super) fn unit(symbol: &str) -> Option<(&'static str, &'static str)> {
    Some(match symbol {
        "KB" | "kB" | "KiB" => ("kilobyte", "kilobytes"),
        "MB" | "MiB" => ("megabyte", "megabytes"),
        "GB" | "GiB" => ("gigabyte", "gigabytes"),
        "TB" | "TiB" => ("terabyte", "terabytes"),
        "kbps" | "Kbps" => ("kilobit per second", "kilobits per second"),
        "Mbps" | "mbps" => ("megabit per second", "megabits per second"),
        "Gbps" => ("gigabit per second", "gigabits per second"),
        "ns" => ("nanosecond", "nanoseconds"),
        "us" | "\u{b5}s" => ("microsecond", "microseconds"),
        "ms" => ("millisecond", "milliseconds"),
        "s" | "sec" | "secs" => ("second", "seconds"),
        "min" | "mins" => ("minute", "minutes"),
        "h" | "hr" | "hrs" => ("hour", "hours"),
        "yr" | "yrs" => ("year", "years"),
        "nm" => ("nanometer", "nanometers"),
        "mm" => ("millimeter", "millimeters"),
        "cm" => ("centimeter", "centimeters"),
        "m" => ("meter", "meters"),
        "km" => ("kilometer", "kilometers"),
        "ft" => ("foot", "feet"),
        "mi" => ("mile", "miles"),
        "mph" => ("mile per hour", "miles per hour"),
        "kph" => ("kilometer per hour", "kilometers per hour"),
        "mg" => ("milligram", "milligrams"),
        "g" => ("gram", "grams"),
        "kg" => ("kilogram", "kilograms"),
        "oz" => ("ounce", "ounces"),
        "lb" | "lbs" => ("pound", "pounds"),
        "tsp" => ("teaspoon", "teaspoons"),
        "tbsp" => ("tablespoon", "tablespoons"),
        "ml" | "mL" => ("milliliter", "milliliters"),
        "\u{b0}" => ("degree", "degrees"),
        "\u{b0}C" => ("degree celsius", "degrees celsius"),
        "\u{b0}F" => ("degree fahrenheit", "degrees fahrenheit"),
        "Hz" => ("hertz", "hertz"),
        "kHz" => ("kilohertz", "kilohertz"),
        "MHz" => ("megahertz", "megahertz"),
        "GHz" => ("gigahertz", "gigahertz"),
        "W" => ("watt", "watts"),
        "kW" => ("kilowatt", "kilowatts"),
        "kWh" => ("kilowatt hour", "kilowatt hours"),
        "mAh" => ("milliamp hour", "milliamp hours"),
        "V" => ("volt", "volts"),
        "px" => ("pixel", "pixels"),
        "pt" => ("point", "points"),
        "fps" => ("frame per second", "frames per second"),
        "rpm" => ("revolution per minute", "revolutions per minute"),
        "%" => ("percent", "percent"),
        _ => return None,
    })
}

/// What an amount is counted by, after a slash: "$5/mo", "3 GB/s".
pub(super) fn per(symbol: &str) -> Option<&'static str> {
    Some(match symbol {
        "d" => "day",
        "wk" => "week",
        "mo" => "month",
        _ => unit(symbol)?.0,
    })
}

/// A name with signs or odd capitals, written out.
pub(super) fn written(name: &str) -> Option<&'static str> {
    Some(match name {
        "C#" => "C sharp",
        "F#" => "F sharp",
        "AT&T" => "AT and T",
        "FIXME" => "fix me",
        "TODO" => "todo",
        "YoY" => "year over year",
        "w/o" => "without",
        "w/" => "with",
        _ => return weekday(name),
    })
}

/// A title, whose full stop never ends a sentence. `stopped` tells whether one follows, which
/// some need to be told from a word.
pub(super) fn title(short: &str, stopped: bool) -> Option<&'static str> {
    Some(match short {
        "Mr" => "mister",
        "Mrs" => "missus",
        "Dr" => "doctor",
        "vs" => "versus",
        "Prof" if stopped => "professor",
        _ => return None,
    })
}

/// Another abbreviation written out. `stopped` is as for [`title`].
pub(super) fn expansion(short: &str, stopped: bool) -> Option<&'static str> {
    Some(match short {
        "etc" => "et cetera",
        "approx" => "approximately",
        "appt" | "Appt" => "appointment",
        "dept" | "Dept" => "department",
        "avg" => "average",
        "Sr" if stopped => "senior",
        "Jr" if stopped => "junior",
        "Inc" if stopped => "incorporated",
        "Ltd" if stopped => "limited",
        "Corp" if stopped => "corporation",
        "Co" if stopped => "company",
        "Ave" if stopped => "avenue",
        "Blvd" if stopped => "boulevard",
        "Rd" if stopped => "road",
        "min" if stopped => "minimum",
        "max" if stopped => "maximum",
        "misc" if stopped => "miscellaneous",
        "est" if stopped => "estimated",
        _ => return None,
    })
}

/// A short form in names and commands, as people say it.
pub(super) fn in_full(short: &str) -> Option<&'static str> {
    Some(match short {
        "cmd" => "command",
        "ctrl" => "control",
        "esc" => "escape",
        "img" => "image",
        "msg" => "message",
        "pkg" => "package",
        "readme" => "read me",
        "src" => "source",
        "std" => "standard",
        "tmp" => "temp",
        _ => return None,
    })
}

/// An abbreviation that is one only before a number.
pub(super) fn numbered(short: &str) -> Option<&'static str> {
    Some(match short {
        "No" | "no" | "Nr" => "number",
        "p" => "page",
        "pp" => "pages",
        "Fig" | "fig" => "figure",
        "Vol" | "vol" => "volume",
        "Ch" | "ch" => "chapter",
        "Sec" | "sec" => "section",
        "v" | "ver" => "version",
        _ => return None,
    })
}

/// Whether a list of words with spaces between them has `word`.
fn lists(list: &str, word: &str) -> bool {
    list.split(' ').any(|listed| listed == word)
}

/// The endings of file names and hosts, which make "name.ending" a name and not two sentences.
pub(super) fn is_ending(ending: &str) -> bool {
    lists(FILES, ending) || is_domain(ending)
}

const FILES: &str = "app avi bat bin bmp c cc cfg conf cpp cs css csv db dll dmg doc docx env exe flac gif go \
    gz h hpp htm html ico ini ipynb iso jar java jpeg jpg js json jsx key kt lnk lock log \
    lua m4a md mjs mkv mov mp3 mp4 msi odt onnx pdf php pkg plist png ppt pptx ps1 psd py rb \
    rs rtf scss sh sql sqlite svg swift tar toml ts tsv tsx ttf txt vue wasm wav webm webp \
    xls xlsx xml yaml yml zig zip";

/// The endings of hosts an assistant names.
pub(super) fn is_domain(ending: &str) -> bool {
    lists(HOSTS, ending)
}

const HOSTS: &str = "ai app ca co com de dev edu eu fr gg gov info io me net org sh tv uk us xyz";

/// How an ending is said that is not said as it is written: short ones that are words and not
/// spelled, and others by the word they stand for.
pub(super) fn said_ending(ending: &str) -> Option<&'static str> {
    Some(match ending {
        "flac" => "flack",
        "jpg" => "jpeg",
        "onnx" => "onyx",
        "txt" => "text",
        "vue" => "view",
        "wav" => "wave",
        "yml" => "yaml",
        _ => return SHORT.split(' ').find(|word| *word == ending),
    })
}

const SHORT: &str = "app bat bin co com dev doc env gif go gov jar key log me net org tar zig zip";

/// Names in capitals that are said as words, and short words that are often shouted. Any other
/// name of two or three letters is spelled.
pub(super) fn is_said(capitals: &str) -> bool {
    lists(ACRONYMS, capitals) || lists(SHOUTED, capitals)
}

const ACRONYMS: &str = "ASCII BIOS CORS COVID CRUD DOS GIF GUI JIT JPEG JSON LAN NASA NATO PIN RAM ROM SIM SOAP \
    TOML WAN WASM YAML";

const SHOUTED: &str = "ALL AN AND ANY ARE AS AT BE BUT BY CAN DID DO END FOR GET HAS IF IN IS MAY MY NEW NO NOT \
    NOW OF OFF OK OLD ON ONE OR OUT PUT RUN SET SO THE TO TWO UP USE WE YES YOU";

/// Names written small and spelled all the same, although they have a vowel.
pub(super) fn is_spelled(word: &str) -> bool {
    lists(SPELLED, word)
}

const SPELLED: &str = "ai aka api apis aws cpu cpus diy eof eta eu faq fyi gpu gpus id ids io ip ips iso llm \
    llms os ui uid uk uri url urls usb utc utf uuid ux";
