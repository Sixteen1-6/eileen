//! What the dictionary cannot say: how small words sound inside a sentence, which of two
//! pronunciations a word has where it stands, and names newer than the dictionary.
//!
//! The sounds here were written for Eileen. The small words follow how the reference front end
//! says them, since the voice was trained on that.

use super::lexicon::Role;
use super::tokens;

/// What follows a word, as far as its own sound depends on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Next {
    /// A mark, or nothing more.
    Pause,
    Vowel,
    Consonant,
}

/// Where a word stands.
#[derive(Debug, Clone, Copy)]
pub(super) struct Around<'w> {
    /// The words before and after, empty at a mark or where letters are spelled.
    pub(super) before: &'w str,
    pub(super) after: &'w str,
    /// Whether nothing or a mark stands before.
    pub(super) starts: bool,
    pub(super) next: Next,
}

/// Small words, said without stress inside a sentence.
const SMALL: [(&str, &str); 83] = [
    ("am", "ɐm"),
    ("an", "ɐn"),
    ("and", "ænd"),
    ("are", "ɑɹ"),
    ("as", "æz"),
    ("at", "æt"),
    ("be", "bi"),
    ("been", "bɪn"),
    ("but", "bˌʌt"),
    ("by", "bI"),
    ("can", "kæn"),
    ("could", "kʊd"),
    ("down", "dˌWn"),
    ("for", "fɔɹ"),
    ("from", "fɹʌm"),
    ("get", "ɡɛt"),
    ("go", "ɡˌO"),
    ("got", "ɡɑt"),
    ("had", "hæd"),
    ("has", "hæz"),
    ("have", "hæv"),
    ("he", "hi"),
    ("he's", "hiz"),
    ("her", "hɜɹ"),
    ("him", "hˌɪm"),
    ("his", "hɪz"),
    ("how", "hˌW"),
    ("i", "ˌI"),
    ("i'd", "ˌId"),
    ("i'll", "ˌIl"),
    ("i'm", "ˌIm"),
    ("i've", "ˌIv"),
    ("if", "ɪf"),
    ("in", "ɪn"),
    ("is", "ɪz"),
    ("it", "ɪt"),
    ("it's", "ɪts"),
    ("its", "ɪts"),
    ("made", "mˌAd"),
    ("make", "mˌAk"),
    ("me", "mˌi"),
    ("might", "mˌIt"),
    ("my", "mI"),
    ("near", "nˌɪɹ"),
    ("not", "nˌɑt"),
    ("of", "ʌv"),
    ("on", "ˌɔn"),
    ("or", "ɔɹ"),
    ("our", "ˌWəɹ"),
    ("put", "pˌʊt"),
    ("shall", "ʃˌæl"),
    ("she", "ʃi"),
    ("she's", "ʃiz"),
    ("should", "ʃˌʊd"),
    ("so", "sˌO"),
    ("some", "sˌʌm"),
    ("than", "ðən"),
    ("their", "ðɛɹ"),
    ("them", "ðˌɛm"),
    ("there", "ðɛɹ"),
    ("there's", "ðɛɹz"),
    ("these", "ðiz"),
    ("they", "ðA"),
    ("this", "ðɪs"),
    ("those", "ðOz"),
    ("though", "ðˌO"),
    ("through", "θɹu"),
    ("up", "ˌʌp"),
    ("us", "ˌʌs"),
    ("was", "wʌz"),
    ("we", "wi"),
    ("were", "wɜɹ"),
    ("what", "wˌʌt"),
    ("when", "wˌɛn"),
    ("where", "wˌɛɹ"),
    ("which", "wˌɪʧ"),
    ("while", "wˌIl"),
    ("who", "hˌu"),
    ("whose", "hˌuz"),
    ("why", "wˌI"),
    ("will", "wɪl"),
    ("with", "wɪð"),
    ("would", "wʊd"),
];

/// Small words that stay unstressed even at the end: "I found it."
const ALWAYS_SMALL: &str = "am an and are as for he his is it it's of or she was we were with you";

/// Names and words the dictionary lacks, or has with a sound the voice was not trained on.
const HOUSE: [(&str, &str); 121] = [
    ("already", "ˌɔlɹˈɛdi"),
    ("anthropic", "ænθɹˈɑpɪk"),
    ("async", "ˈAsˌɪŋk"),
    ("backend", "bˈækˌɛnd"),
    ("because", "bəkˈʌz"),
    ("cannot", "kænˈɑt"),
    ("changelog", "ʧˈAnʤlˌɔɡ"),
    ("chatbot", "ʧˈætbˌɑt"),
    ("chatgpt", "ʧˈæt ʤˌipˌitˈi"),
    ("checkbox", "ʧˈɛkbˌɑks"),
    ("chromebook", "kɹˈOmbˌʊk"),
    ("cloudflare", "klˈWdflˌɛɹ"),
    ("codec", "kˈOdˌɛk"),
    ("codex", "kˈOdˌɛks"),
    ("config", "kˈɑnfˌɪɡ"),
    ("const", "kˈɑnst"),
    ("cors", "kˈɔɹz"),
    ("covid", "kˈOvɪd"),
    ("debounce", "dibˈWns"),
    ("docx", "dˈɑk ˈɛks"),
    ("dropdown", "dɹˈɑpdˌWn"),
    ("eighteen", "ˌAtˈin"),
    ("eileen", "Ilˈin"),
    ("email", "ˈimˌAl"),
    ("emoji", "ɪmˈOʤi"),
    ("enum", "ˈinˌʌm"),
    ("everything", "ˈɛvɹiθˌɪŋ"),
    ("ffmpeg", "ˌɛfˌɛf ˈɛmpˌɛɡ"),
    ("fifteen", "fˌɪftˈin"),
    ("figma", "fˈɪɡmə"),
    ("fourteen", "fˌɔɹtˈin"),
    ("frontend", "fɹˈʌntˌɛnd"),
    ("gif", "ɡˈɪf"),
    ("gigabit", "ɡˈɪɡəbˌɪt"),
    ("gigahertz", "ɡˈɪɡəhˌɜɹts"),
    ("github", "ɡˈɪthˌʌb"),
    ("gitlab", "ɡˈɪtlˌæb"),
    ("grok", "ɡɹˈɑk"),
    ("hertz", "hˈɜɹts"),
    ("himself", "hɪmsˈɛlf"),
    ("hotkey", "hˈɑtkˌi"),
    ("however", "hˌWˈɛvəɹ"),
    ("invalid", "ɪnvˈælɪd"),
    ("ios", "ˌIˌOˈɛs"),
    ("itself", "ɪtsˈɛlf"),
    ("jpeg", "ʤˈApˌɛɡ"),
    ("json", "ʤˈAsᵊn"),
    ("kilobit", "kˈɪləbˌɪt"),
    ("kilohertz", "kˈɪləhˌɜɹts"),
    ("kokoro", "kˈOkəɹO"),
    ("kubectl", "kjˈub kəntɹˈOl"),
    ("kubernetes", "kˌubəɹnˈɛTiz"),
    ("localhost", "lˈOkᵊlhˌOst"),
    ("megabit", "mˈɛɡəbˌɪt"),
    ("metadata", "mˈɛTədˌATə"),
    ("microsecond", "mˈIkɹOsˌɛkənd"),
    ("milliamp", "mˈɪliˌæmp"),
    ("missus", "mˈɪsɪz"),
    ("mongodb", "mˈɑŋɡO dˌibˈi"),
    ("monorepo", "mˈɑnOɹˌipO"),
    ("myself", "mIsˈɛlf"),
    ("mysql", "mˌI ˌɛskjˌuˈɛl"),
    ("nginx", "ˈɛnʤən ˈɛks"),
    ("nineteen", "nˌIntˈin"),
    ("numpy", "nˈʌmpˌI"),
    ("nvim", "ˈɛn vˈɪm"),
    ("often", "ˈɔfᵊn"),
    ("ollama", "Olˈɑmə"),
    ("openai", "ˈOpᵊn ˌAˈI"),
    ("paise", "pˈIsˌA"),
    ("postgres", "pˈOstɡɹˌɛs"),
    ("postgresql", "pˈOstɡɹˌɛs kjˌuˈɛl"),
    ("powershell", "pˈWəɹʃˌɛl"),
    ("psst", "pˈɪst"),
    ("pytorch", "pˈItˌɔɹʧ"),
    ("question", "kwˈɛsʧᵊn"),
    ("qwen", "kwˈɛn"),
    ("re", "ɹˌi"),
    ("real", "ɹˈiᵊl"),
    ("really", "ɹˈiᵊli"),
    ("redis", "ɹˈɛdɪs"),
    ("refactor", "ɹifˈæktəɹ"),
    ("regex", "ɹˈɛʤˌɛks"),
    ("runtime", "ɹˈʌntˌIm"),
    ("rustfmt", "ɹˈʌst fˈɔɹmˌæt"),
    ("seventeen", "sˌɛvəntˈin"),
    ("several", "sˈɛvəɹəl"),
    ("sixteen", "sˌɪkstˈin"),
    ("something", "sˈʌmθˌɪŋ"),
    ("sometimes", "sˈʌmtˌImz"),
    ("sqlite", "ˌɛskjˌuˈɛl lˈIt"),
    ("stderr", "stˈændəɹd ˈɛɹəɹ"),
    ("stdin", "stˈændəɹd ˈɪn"),
    ("stdout", "stˈændəɹd ˈWt"),
    ("subagent", "sˈʌbˌAʤᵊnt"),
    ("sudo", "sˈudu"),
    ("systemd", "sˈɪstəm dˈi"),
    ("terraform", "tˈɛɹəfˌɔɹm"),
    ("themselves", "ðəmsˈɛlvz"),
    ("thirteen", "θˌɜɹtˈin"),
    ("thirty", "θˈɜɹTi"),
    ("tiktok", "tˈɪktˌɑk"),
    ("timestamp", "tˈImstˌæmp"),
    ("tmux", "tˈimˌʌks"),
    ("tokio", "tˈOkiO"),
    ("toml", "tˈɑmᵊl"),
    ("toolchain", "tˈulʧˌAn"),
    ("tooltip", "tˈultˌɪp"),
    ("toward", "tˈɔɹd"),
    ("towards", "tˈɔɹdz"),
    ("typescript", "tˈIpskɹˌɪpt"),
    ("ubuntu", "ʊbˈʊntu"),
    ("vite", "vˈit"),
    ("wasm", "wˈɑzəm"),
    ("webhook", "wˈɛbhˌʊk"),
    ("websocket", "wˈɛbsˌɑkət"),
    ("within", "wɪðˈɪn"),
    ("without", "wɪðˈWt"),
    ("worktree", "wˈɜɹktɹˌi"),
    ("yaml", "jˈæmᵊl"),
    ("zig", "zˈɪɡ"),
];

/// Letters by name, from A.
const LETTERS: [&str; 26] = [
    "ˌA",
    "bˌi",
    "sˌi",
    "dˌi",
    "ˌi",
    "ˌɛf",
    "ʤˌi",
    "ˌAʧ",
    "ˌI",
    "ʤˌA",
    "kˌA",
    "ˌɛl",
    "ˌɛm",
    "ˌɛn",
    "ˌO",
    "pˌi",
    "kjˌu",
    "ˌɑɹ",
    "ˌɛs",
    "tˌi",
    "jˌu",
    "vˌi",
    "dˌʌbᵊlju",
    "ˌɛks",
    "wˌI",
    "zˌi",
];

fn find(table: &[(&'static str, &'static str)], word: &str) -> Option<&'static str> {
    let at = table.binary_search_by(|(entry, _)| (*entry).cmp(word)).ok()?;
    table.get(at).map(|(_, phonemes)| *phonemes)
}

/// Whether one of `words`, which spaces keep apart, is `word`.
fn among(words: &str, word: &str) -> bool {
    words.split(' ').any(|listed| listed == word)
}

/// The sound of a name or word the dictionary does not say right.
pub(super) fn house(word: &str) -> Option<&'static str> {
    find(&HOUSE, word)
}

/// The sound of a small word where it stands: "the" before a vowel, "to" at the end.
pub(super) fn small(word: &str, around: Around<'_>) -> Option<String> {
    let end = around.next == Next::Pause;
    let fixed = match (word, around.next) {
        ("a", _) => "ɐ",
        ("the", Next::Vowel) => "ði",
        ("the", _) => "ðə",
        ("to", Next::Pause) => "tu",
        ("to", Next::Vowel) => "tʊ",
        ("to", Next::Consonant) => "tə",
        ("that", _) if around.starts || end => "ðˈæt",
        ("that", _) => "ðæt",
        ("you", _) => "ju",
        ("you're" | "your", _) => "jʊɹ",
        ("used", _) if around.after == "to" && !among(BEINGS, around.before) => "jˈust",
        _ => find(&SMALL, word)?,
    };
    let stressed = fixed.contains(['ˈ', 'ˌ']);
    if !end || stressed || among(ALWAYS_SMALL, word) || matches!(word, "a" | "the" | "to") {
        return Some(fixed.to_owned());
    }
    // At the end of a phrase the others are said in full: "there it is, over there."
    let vowel = fixed.find(tokens::is_vowel).unwrap_or(0);
    let (onset, rest) = fixed.split_at_checked(vowel)?;
    Some(format!("{onset}ˈ{rest}"))
}

/// Letters said one after another, the last one strongest: "API".
pub(super) fn spelled(letters: &str) -> String {
    let name = |letter: char| {
        let at = u32::from(letter.to_ascii_uppercase()).checked_sub(u32::from('A'))?;
        LETTERS.get(usize::try_from(at).ok()?).copied()
    };
    let names: String = letters.chars().filter_map(name).collect();
    match names.rsplit_once('ˌ') {
        Some((before, last)) => format!("{before}ˈ{last}"),
        None => names,
    }
}

const BEINGS: &str = "is are was were am be been being get gets got i'm it's you're they're we're";

/// Words before a noun or an adjective.
const BEFORE_NAMES: &str = "the a an this these my your his her its our their no any some each \
    every one two first last next new old of in for with on by from as other another";

/// Words before a verb.
const BEFORE_ACTS: &str = "to will would can could should may might must shall don't doesn't \
    didn't won't can't cannot not please i you we they i'll you'll we'll they'll let's who never \
    always just";

/// Words that follow a verb which opens a sentence: "Record the call."
const OBJECTS: &str = "the a an this that these those my your his her its our their it them all \
    every each both any me us";

/// Two-way words that are mostly nouns or adjectives.
const NAMES: &str = "abuse address advocate affiliate aggregate alternate appropriate approximate \
    associate attribute combat compact compound conflict console contest contract contrast \
    decrease defect deliberate desert detail digest discount duplicate elaborate escort estimate \
    excuses exploit export finance graduate impact import increase initiate insult intimate \
    moderate object offset perfect permit predicate present progress project protest rebel recap \
    record refund research segment separate subject survey transfer transport update upgrade";

/// Two-way words that are mostly verbs.
const ACTS: &str = "animate articulate combine compress conduct construct convert coordinate \
    convict delegate excuse extract insert produce recall refill reject reset reuse rewrite \
    suspect torment upset use uses";

/// Which way a word that is said in two is meant. The words around it decide: what can only
/// stand before a noun or a verb, or a sentence that opens with an order. Otherwise it is what
/// the word mostly is.
pub(super) fn role(word: &str, around: Around<'_>) -> Option<Role> {
    let mostly = if among(NAMES, word) {
        Role::Name
    } else if among(ACTS, word) {
        Role::Act
    } else {
        return None;
    };
    let order = around.starts && among(OBJECTS, around.after);
    let quality = "appropriate compact perfect present separate";
    let name = among(BEFORE_NAMES, around.before)
        || matches!(around.after, "case" | "cases")
        || (around.before == "not" && among(quality, word));
    Some(if name {
        Role::Name
    } else if order || among(BEFORE_ACTS, around.before) {
        Role::Act
    } else {
        mostly
    })
}

/// Words said in two ways that need more than [`role`] to tell apart.
pub(super) fn heteronym(word: &str, around: Around<'_>) -> Option<&'static str> {
    let Around { before, after, starts, .. } = around;
    let act = among(BEFORE_ACTS, before);
    let name = among(BEFORE_NAMES, before);
    let being = among(BEINGS, before);
    let up = among("up down around", after);
    let choose = |first: bool, yes, no| Some(if first { yes } else { no });
    match word {
        // What was read is past after "have", and after a person: an assistant tells what it did.
        "read" => {
            let past = "have has had having i've you've we've they've already was were been being \
                i he she we they";
            choose(among(past, before) && !starts, "ɹˈɛd", "ɹˈid")
        }
        "live" => {
            let going = among("go goes going went is are now", before);
            choose(act || (!going && among("in with near on at", after)), "lˈɪv", "lˈIv")
        }
        "lives" => {
            let counted = among("two three four five six seven eight nine many people's", before);
            choose(name || counted, "lˈIvz", "lˈɪvz")
        }
        "lead" => choose(among("pipe pipes paint poisoning acid", after), "lˈɛd", "lˈid"),
        "wind" => choose(!name && (up || act), "wˈInd", "wˈɪnd"),
        "tear" => choose(among("gas drop drops", after), "tˈɪɹ", "tˈɛɹ"),
        "tears" => choose(among("up down it apart off", after), "tˈɛɹz", "tˈɪɹz"),
        "wound" => choose(up || among("he she it they i", before), "wˈWnd", "wˈund"),
        "close" => {
            let near = among("to enough by together call friend friends", after) && !act;
            let adverb = among("very so too pretty how as come came", before);
            choose(near || adverb || being || name, "klˈOs", "klˈOz")
        }
        "content" => choose(being && after == "with", "kəntˈɛnt", "kˈɑntˌɛnt"),
        // The point of a number is light: "three point five".
        "point" => {
            let digits = "zero oh one two three four five six seven eight nine";
            among(digits, after).then_some("pYnt")
        }
        "resume" => choose(name, "ɹˈɛzəmˌA", "ɹəzˈum"),
        _ => None,
    }
}

/// Every table that is searched by halves, for the test that they are in order.
#[cfg(test)]
pub(super) fn tables() -> impl Iterator<Item = &'static [(&'static str, &'static str)]> {
    [SMALL.as_slice(), HOUSE.as_slice()].into_iter()
}
