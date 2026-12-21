//! The reading rules, one table for each kind of text. Words are shown in lower case, letters
//! said one by one in capitals, and marks on their own.

use super::*;

/// The words the rules ask the dictionary for in these tables.
const KNOWN: [&str; 11] = [
    "path",
    "javascript",
    "youtube",
    "mcdonald",
    "nasa",
    "warning",
    "important",
    "hm",
    "pc",
    "github",
    "kubernetes",
];

fn said(text: &str) -> String {
    let parts = normalize(text, &|word| KNOWN.contains(&word));
    let shown = parts.iter().map(|part| match part {
        Spoken::Word(word) => word.to_string(),
        Spoken::Letters { letters, plural } => {
            format!("{letters}{}", if *plural { "s" } else { "" })
        }
        Spoken::Mark(mark) => mark.to_string(),
    });
    shown.collect::<Vec<_>>().join(" ")
}

/// Every row's text and what it says, with all wrong rows shown at once.
fn check(rows: &[(&str, &str)]) {
    let wrong: Vec<String> = rows
        .iter()
        .filter(|(text, expected)| said(text) != *expected)
        .map(|(text, expected)| format!("{text:?}\n  gave {}\n  want {expected}", said(text)))
        .collect();
    assert!(wrong.is_empty(), "{} rows are wrong:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn plain_sentences_keep_their_words_and_pauses() {
    check(&[
        ("Hello, world.", "hello , world ."),
        ("I'm done; it's what you'd expect!", "i'm done ; it's what you'd expect !"),
        ("The users' files aren't John's.", "the users files aren't john's ."),
        ("Is it \"done\" (yet)?", "is it \u{201c} done \u{201d} ( yet ) ?"),
        ("Really?! Yes!!! Wait...", "really ? yes ! wait \u{2026}"),
        ("one,two and f(x)", "one , two and F ( X )"),
        ("a well-known state-of-the-art tool", "a well-known state-of-the-art tool"),
        ("One\nTwo:\nThree", "one . two : three"),
        (
            "Yes \u{2014} or no\u{2014}maybe - fine",
            "yes \u{2014} or no \u{2014} maybe \u{2014} fine",
        ),
        ("it\u{2019}s \u{201c}fine\u{201d}", "it's \u{201c} fine \u{201d}"),
        ("so) it goes", "so it goes"),
        ("run() it, f()x and f().", "run it , F X and F ."),
        ("Stop!Now what?!", "stop ! now what ?"),
        ("(Really?) Yes", "( really ? ) yes"),
        ("Wait..... what---or no", "wait \u{2026} what \u{2014} or no"),
        ("2 file(s) a -> b", "two files a to B"),
        ("Wait...what", "wait \u{2026} what"),
    ]);
}

#[test]
fn numbers_are_counted() {
    check(&[
        ("0 1 13 20 21 100", "zero one thirteen twenty twenty one one hundred"),
        ("105 files", "one hundred five files"),
        ("1,234,567", "one million two hundred thirty four thousand five hundred sixty seven"),
        ("3000000 rows", "three million rows"),
        ("3.14 and .5 and 10.05", "three point one four and point five and ten point zero five"),
        ("-5 or +3 or ~20", "minus five or plus three or about twenty"),
        ("007", "zero zero seven"),
        (
            "1st, 2nd, 3rd, 12th, 20th, 31st",
            "first , second , third , twelfth , twentieth , thirty first",
        ),
        ("100th", "one hundredth"),
        ("the 21st-century 5th/6th", "the twenty first century fifth sixth"),
        (
            "1/2 and 3/4 and 2/3 and 5/8",
            "one half and three quarters and two thirds and five eighths",
        ),
        ("12/15 passed", "twelve out of fifteen passed"),
        ("24/7, 50/50", "twenty four seven , fifty fifty"),
        ("2\u{bd} cups", "two and one half cups"),
        ("5-10 or 5\u{2013}10", "five to ten or five to ten"),
        (
            "12345678901234567",
            "one two three four five six seven eight nine zero one two three four five six seven",
        ),
        (
            "1234567890123456789012345",
            "one two three four five six seven eight nine zero one two three four five six seven eight nine zero and five more digits",
        ),
        ("10k runs, 5M users, 7B", "ten K runs , five million users , seven billion"),
        ("3x faster", "three times faster"),
        ("18+", "eighteen plus"),
        ("5 - 3 = 2", "five minus three equals two"),
        ("2*3", "two times three"),
        ("the 9th and the 1,000th", "the ninth and the one thousandth"),
        ("1/4 or 1/3 or 5/4", "one quarter or one third or five over four"),
        ("1,000+ in 1.5k", "one thousand plus in one point five K"),
    ]);
}

#[test]
fn years_codes_and_ports_are_read_as_people_say_them() {
    check(&[
        ("in 1984", "in nineteen eighty four"),
        ("2026", "twenty twenty six"),
        ("since 1900", "since nineteen hundred"),
        ("2005 and 2000", "two thousand five and two thousand"),
        ("in 1492", "in fourteen ninety two"),
        ("1500 files and 1,500", "fifteen hundred files and one thousand five hundred"),
        ("1204 files", "one thousand two hundred four files"),
        ("2,026 files", "two thousand twenty six files"),
        ("2019-2021", "twenty nineteen to twenty twenty one"),
        ("the 1990s", "the nineteen nineties"),
        ("the 90s", "the nineties"),
        ("'80s music", "eighties music"),
        ("(415) 555-1234", "( four one five ) five five five , one two three four"),
        ("+1-415-555-1234", "plus one , four one five , five five five , one two three four"),
        ("error 404", "error four oh four"),
        ("HTTP 500", "HTTP five hundred"),
        ("status 418", "status four eighteen"),
        ("port 8080", "port eighty eighty"),
        ("1080p", "ten eighty P"),
    ]);
}

#[test]
fn times_and_dates() {
    check(&[
        ("4:05 PM", "four oh five PM"),
        ("at 4:05pm.", "at four oh five PM ."),
        ("9am-5pm", "nine AM to five PM"),
        ("9 a.m. to 5 p.m.", "nine AM to five PM ."),
        ("12:00", "twelve o'clock"),
        ("12:00 AM", "twelve AM"),
        ("16:30", "sixteen thirty"),
        ("14:00", "fourteen hundred"),
        ("00:00", "midnight"),
        ("1:02:03", "one oh two oh three"),
        ("9:30-10:45", "nine thirty to ten forty five"),
        ("16:9", "sixteen to nine"),
        ("Dec 21, 2026", "december twenty first , twenty twenty six"),
        ("on Mar. 3rd", "on march third"),
        ("May 5", "may fifth"),
        ("I may 5", "i may five"),
        ("June 2026", "june twenty twenty six"),
        ("Mon, Tues and Fri", "monday , tuesday and friday"),
        ("2026-12-21", "december twenty first , twenty twenty six"),
        ("2026-12-21T04:05:00Z", "december twenty first , twenty twenty six four oh five"),
        ("12/21/2026", "december twenty first , twenty twenty six"),
        ("21/12/99", "december twenty first , nineteen ninety nine"),
        ("on 12/21", "on december twenty first"),
        ("4:05 p.m. Then 5pm. Then", "four oh five PM . then five PM . then"),
        ("13/14/2026", "thirteen out of fourteen out of twenty twenty six"),
        ("May I come in", "may i come in"),
        ("4:05 p.m. today, 5p.m. sharp", "four oh five PM today , five PM sharp"),
        ("in May. Then", "in may . then"),
    ]);
}

#[test]
fn money_percentages_and_units() {
    check(&[
        ("$5", "five dollars"),
        ("$1", "one dollar"),
        ("$5.99", "five dollars and ninety nine cents"),
        ("$0.50", "fifty cents"),
        ("$1.01", "one dollar and one cent"),
        ("$1,234.00", "one thousand two hundred thirty four dollars"),
        ("$1.5M", "one point five million dollars"),
        ("$5 million deal", "five million dollars deal"),
        ("$20/month", "twenty dollars per month"),
        ("-$5", "minus five dollars"),
        ("$20-$30", "twenty dollars to thirty dollars"),
        ("\u{a3}3.20", "three pounds and twenty pence"),
        ("\u{20ac}10", "ten euros"),
        ("50% and 3.5%", "fifty percent and three point five percent"),
        ("5-10%", "five to ten percent"),
        ("1 GB", "one gigabyte"),
        ("1.5GB", "one point five gigabytes"),
        ("250 MB/s", "two hundred fifty megabytes per second"),
        ("100 Mbps", "one hundred megabits per second"),
        ("60 km/h", "sixty kilometers per hour"),
        ("15ms", "fifteen milliseconds"),
        ("30s", "thirty seconds"),
        ("5m 30s", "five minutes thirty seconds"),
        ("5 m tall, 1.8m", "five meters tall , one point eight meters"),
        ("down from 5m", "down from five minutes"),
        ("12.4/16 GB", "twelve point four out of sixteen gigabytes"),
        ("$12.50/user/month", "twelve dollars and fifty cents per user per month"),
        ("$5-10", "five to ten dollars"),
        ("72\u{b0}F", "seventy two degrees fahrenheit"),
        ("3.2 GHz", "three point two gigahertz"),
        ("1920x1080", "one thousand nine hundred twenty by one thousand eighty"),
        ("a 5-minute walk", "a five minute walk"),
        ("100 requests/s", "one hundred requests S"),
        ("$5M/year and $20+", "five million dollars per year and twenty dollars plus"),
        ("60 km/h, 100/day", "sixty kilometers per hour , one hundred per day"),
        ("60km/h", "sixty kilometers per hour"),
    ]);
}

#[test]
fn versions_files_paths_and_links() {
    check(&[
        ("v1.2.3", "version one point two point three"),
        ("v2", "version two"),
        ("1.10.0-beta.2", "one point ten point zero beta two"),
        ("Python 3.12", "python three point twelve"),
        ("Ubuntu 24.04", "ubuntu twenty four point oh four"),
        (
            "192.168.0.1:8080",
            "one hundred ninety two dot one hundred sixty eight dot zero dot one port eighty eighty",
        ),
        ("main.rs", "main dot RS"),
        ("Open README.md.", "open read me dot MD ."),
        ("package.json", "package dot json"),
        ("report_final-2.pdf", "report final two dot PDF"),
        ("photo.JPG", "photo dot jpeg"),
        ("the .env file", "the dot env file"),
        ("node.js", "node dot JS"),
        ("main.rs:42", "main dot RS line forty two"),
        ("/usr/local/bin/cargo", "cargo"),
        ("~/Projects/notes.txt", "notes dot text"),
        ("C:\\Users\\me\\file.docx", "file dot docx"),
        ("crates/eileen-speech/src", "source"),
        ("https://www.example.com/a/b?c=d#e", "example dot com"),
        ("github.com/rust-lang/rust", "github dot com"),
        ("docs.rs", "docs dot RS"),
        ("http://localhost:3000/", "localhost port three thousand"),
        ("me@example.org", "me at example dot org"),
        ("[the docs](https://example.com/x)", "the docs"),
        ("http:// and a\\~", "HTTP and a"),
        ("done.Then go", "done . then go"),
        ("type /help a / b", "type slash help a slash B"),
        ("foo.bar.baz and @example.com", "foo dot bar dot baz and at example dot com"),
        (".gitignore", "dot gitignore"),
        ("`2026-12-21`", "december twenty first , twenty twenty six"),
    ]);
}

#[test]
fn names_in_capitals_and_mixed_case() {
    check(&[
        ("API APIs API's", "API APIs APIs"),
        ("NASA and JSON", "nasa and json"),
        ("DO NOT touch, WARNING", "do not touch , warning"),
        ("HTTPS", "HTTPS"),
        ("the US and us", "the US and us"),
        ("GPT-4o", "GPT four O"),
        ("UTF-8 utf-8", "UTF eight UTF eight"),
        ("mp3 H264 x86_64", "MP three H two hundred sixty four X eighty six sixty four"),
        ("VS Code", "VS code"),
        ("VSCode", "VS code"),
        ("JavaScript", "javascript"),
        ("PowerShell", "power-shell"),
        ("macOS iPhone", "mac OS i phone"),
        ("McDonald's", "mcdonald's"),
        ("npm html", "NPM HTML"),
        ("snake_case_name", "snake case name"),
        ("commit 74790861f652b15e4ac49015a90074ad62a27690", "commit seven four seven nine"),
        ("550e8400-e29b-41d4-a716-446655440000", "five five zero E"),
        ("plan A.", "plan A ."),
        ("A plan", "a plan"),
        ("--no-verify and -v", "dash dash no-verify and dash V"),
        ("#42 #tag @user", "number forty two hashtag tag at user"),
        ("C++ and C#", "C plus plus and C sharp"),
        ("$PATH", "path"),
        ("a >= b && c", "a greater than or equal to B and C"),
        ("R&D AT&T", "R and D AT and T"),
        ("getUserById", "get user by ID"),
        ("Wi-Fi and O'Brien-Smith", "wi-fi and o'brien smith"),
        ("MP3s and F-16s", "MP threes and F sixteens"),
        ("Ctrl+C", "control plus C"),
        ("hmmm sooo www", "hm so WWW"),
    ]);
}

#[test]
fn abbreviations() {
    check(&[
        ("Dr. Smith vs. Mr. Jones", "doctor smith versus mister jones"),
        ("St. Mary on Main St. today", "saint mary on main street today"),
        ("tea, e.g. green, i.e. hot", "tea , for example green , that is hot"),
        ("and so on, etc.", "and so on , et cetera ."),
        ("etc., and etc. or", "et cetera , and et cetera or"),
        ("tea etc. Then go", "tea et cetera . then go"),
        ("at 5 p.m. Then", "at five PM . then"),
        ("J. Smith met John F. Kennedy", "J smith met john F kennedy"),
        ("plan A. Then", "plan A . then"),
        ("I use C++. You", "i use C plus plus . you"),
        ("the U.S. Army", "the US army"),
        ("No. 5 on p. 3", "number five on page three"),
        ("No. That is all", "no . that is all"),
        ("w/o it", "without it"),
        ("rock 'n' roll", "rock and roll"),
        ("TODO: a README", "todo : a read me"),
        ("and/or, CI/CD", "and or , CI CD"),
        ("Dr. C++. Go. Dr. FIXME. Go", "doctor C plus plus . go . doctor fix me . go"),
    ]);
}

#[test]
fn markdown_is_not_said() {
    check(&[
        ("**bold** and *it* and `code`", "bold and it and code"),
        ("## Heading", "heading"),
        ("- item one", "item one"),
        ("* [x] done", "done"),
        ("1. First", "one . first"),
        ("> quoted", "quoted"),
        ("---", ""),
        ("```rust", "rust"),
        ("| a | b |", "a , B ,"),
        ("![a chart](x.png) here", "a chart here"),
        ("~~old~~ new", "old new"),
        ("Vec<String>", "vec string"),
        ("One\n***\nTwo\n|---|---|\nThree", "one . two . three"),
        ("see [the docs](x) or ![a chart](y) and a[0]", "see the docs or a chart and a ( zero )"),
        ("Title\n=====\nText", "title . text"),
    ]);
}

#[test]
fn characters_with_no_sound_are_dropped() {
    check(&[
        ("Done \u{2705}\u{1f389}!", "done !"),
        ("\u{1f600}", ""),
        ("...", ""),
        ("", ""),
        ("caf\u{e9} na\u{ef}ve cafe\u{301} Bj\u{f6}rk", "cafe naive cafe bjork"),
        ("zero\u{200b}width\u{ad}", "zerowidth"),
        ("x\u{b2} and H\u{2082}O", "X squared and H two O"),
        ("a\0b\u{7}c", "abc"),
        ("\u{4f60}\u{597d} world", "world"),
        ("\u{ff21}\u{ff22}\u{ff23} \u{ff11}", "ABC one"),
        ("\u{3c0} is about 3", "pi is about three"),
        ("x \u{2264} 5, A \u{2192} B", "X less than or equal to five , A to B"),
    ]);
}

#[test]
fn every_unit_is_said_in_full() {
    check(&[
        ("1 KB 2 TB 3 kbps", "one kilobyte two terabytes three kilobits per second"),
        ("4 Gbps 1 ns 2 us", "four gigabits per second one nanosecond two microseconds"),
        ("3 \u{b5}s 2 yrs 5 nm", "three microseconds two years five nanometers"),
        ("6 mm 7 cm 1 ft 2 ft", "six millimeters seven centimeters one foot two feet"),
        ("3 mi 60 mph 90 kph", "three miles sixty miles per hour ninety kilometers per hour"),
        ("1 mg 2 g 3 kg 4 oz", "one milligram two grams three kilograms four ounces"),
        ("5 lbs 1 tsp 2 tbsp 3 ml", "five pounds one teaspoon two tablespoons three milliliters"),
        ("5\u{b0} 6\u{b0}C", "five degrees six degrees celsius"),
        ("50 Hz 48 kHz 10 MHz", "fifty hertz forty eight kilohertz ten megahertz"),
        ("5 W 6 kW 7 kWh", "five watts six kilowatts seven kilowatt hours"),
        ("5000 mAh 9 V", "five thousand milliamp hours nine volts"),
        ("16 px 12 pt", "sixteen pixels twelve points"),
        ("60 fps 900 rpm", "sixty frames per second nine hundred revolutions per minute"),
        ("$1/d $2/wk $3/mo", "one dollar per day two dollars per week three dollars per month"),
        ("$1K $2T", "one thousand dollars two trillion dollars"),
        ("1\u{b0} 1\u{b0}C 1\u{b0}F", "one degree one degree celsius one degree fahrenheit"),
    ]);
}

#[test]
fn every_short_form_is_said_in_full() {
    check(&[
        ("Wed, Thurs", "wednesday , thursday"),
        ("c++ F# FIXME YoY w/ it", "C plus plus F sharp fix me year over year with it"),
        ("Mrs. Lee, Prof. Lee", "missus lee , professor lee"),
        ("approx. avg. appt. dept.", "approximately average appointment department ."),
        ("Lee Sr. and Lee Jr. x", "lee senior and lee junior X"),
        ("Inc. or Ltd. or Corp. or Co. x", "incorporated or limited or corporation or company X"),
        ("Main Ave. or Blvd. or Rd. x", "main avenue or boulevard or road X"),
        ("min. or max. or misc. or est. x", "minimum or maximum or miscellaneous or estimated X"),
        ("cmd esc img msg pkg std tmp", "command escape image message package standard temp"),
        ("pp. 3 Fig. 4 Vol. 5", "pages three figure four volume five"),
        ("Ch. 6 Sec. 7 ver. 8", "chapter six section seven version eight"),
        ("a.flac a.onnx a.vue a.wav", "a dot flack a dot onyx a dot view a dot wave"),
        ("a.yml a.toml a.JSON", "a dot yaml a dot toml a dot json"),
    ]);
    for ending in
        "app bat bin co com dev doc env gif go gov jar key log me net org tar zig zip".split(' ')
    {
        assert_eq!(said(&format!("site.{ending}")), format!("site dot {ending}"));
    }
}

#[test]
fn symbols_are_said_as_words() {
    check(&[
        ("5\u{2010}10 \u{2212}5", "five to ten minus five"),
        ("so\u{2026}no \u{2022} yes", "so \u{2026} no , yes"),
        ("\u{a5}5 \u{20b9}6 7\u{a2}", "five yen six rupees seven cents"),
        ("3\u{d7}4, x \u{d7} 2", "three by four , X times two"),
        ("6 \u{f7} 2 \u{b1} 1", "six divided by two plus or minus one"),
        (
            "5 \u{2265} 4 \u{2260} 3 \u{2248} 2",
            "five greater than or equal to four not equal to three about two",
        ),
        ("\u{221e} \u{a7}5 \u{2116}5 x\u{b3}", "infinity section five number five X cubed"),
    ]);
}

#[test]
fn a_clause_of_any_length_stays_within_its_maxima() {
    for text in [
        "9".repeat(9_000),
        "1 ".repeat(9_000),
        "a".repeat(9_000),
        "aB".repeat(9_000),
        "(".repeat(9_000),
        "[a](".repeat(3_000),
        "1-".repeat(5_000),
        "\u{e9}".repeat(5_000),
        ".a".repeat(5_000),
        "b".repeat(9_000),
        "$1/".repeat(3_000),
        "A-".repeat(5_000),
    ] {
        let parts = normalize(&text, &|_| false);
        assert!(parts.len() <= MAX_SPOKEN, "{} parts", parts.len());
        for part in parts {
            let length = match part {
                Spoken::Word(word) => word.len(),
                Spoken::Letters { letters, .. } => letters.len(),
                Spoken::Mark(mark) => mark.len_utf8(),
            };
            assert!((1..=names::MAX_WORD + 1).contains(&length), "a part of {length}");
        }
    }
}
