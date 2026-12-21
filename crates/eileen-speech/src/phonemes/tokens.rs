//! Kokoro v1.0's phoneme table, and how much of it one run of the model takes.

#[cfg(test)]
mod tests;

/// The most phoneme ids in one run. The model has 512 positions and wants a pad at each end.
pub(crate) const MAX_IDS: usize = 510;

/// A phoneme's id in the model's table (`config.json` of hexgrad/Kokoro-82M, Apache-2.0). Only
/// what this front end writes is here: English phonemes, stress marks, spaces and marks.
pub(super) const fn id(phoneme: char) -> Option<i64> {
    Some(match phoneme {
        ';' => 1,
        ':' => 2,
        ',' => 3,
        '.' => 4,
        '!' => 5,
        '?' => 6,
        '\u{2014}' => 9,
        '\u{2026}' => 10,
        '(' => 12,
        ')' => 13,
        '\u{201c}' => 14,
        '\u{201d}' => 15,
        ' ' => 16,
        'A' => 24,
        'I' => 25,
        'O' => 31,
        'T' => 36,
        'W' => 39,
        'Y' => 41,
        'ᵊ' => 42,
        'b' => 44,
        'd' => 46,
        'f' => 48,
        'h' => 50,
        'i' => 51,
        'j' => 52,
        'k' => 53,
        'l' => 54,
        'm' => 55,
        'n' => 56,
        'p' => 58,
        's' => 61,
        't' => 62,
        'u' => 63,
        'v' => 64,
        'w' => 65,
        'z' => 68,
        'ɑ' => 69,
        'ɐ' => 70,
        'æ' => 72,
        'ɔ' => 76,
        'ð' => 81,
        'ʤ' => 82,
        'ə' => 83,
        'ɛ' => 86,
        'ɜ' => 87,
        'ɡ' => 92,
        'ɪ' => 102,
        'ŋ' => 112,
        'θ' => 119,
        'ɹ' => 123,
        'ʃ' => 131,
        'ʧ' => 133,
        'ʊ' => 135,
        'ʌ' => 138,
        'ʒ' => 147,
        'ˈ' => 156,
        'ˌ' => 157,
        'ᵻ' => 177,
        _ => return None,
    })
}

/// Whether a phoneme is a vowel, for the words whose sound depends on what follows.
pub(super) const fn is_vowel(phoneme: char) -> bool {
    matches!(
        phoneme,
        'A' | 'I'
            | 'O'
            | 'W'
            | 'Y'
            | 'i'
            | 'u'
            | 'æ'
            | 'ɐ'
            | 'ɑ'
            | 'ɔ'
            | 'ə'
            | 'ɛ'
            | 'ɜ'
            | 'ɪ'
            | 'ʊ'
            | 'ʌ'
            | 'ᵊ'
            | 'ᵻ'
    )
}

/// `phonemes` as the ids of one or more runs of the model, each at most [`MAX_IDS`] long and cut
/// after a mark where there is one, or else at a space.
pub(super) fn runs(phonemes: &str) -> Vec<Vec<i64>> {
    let symbols: Vec<char> = phonemes.chars().filter(|&c| id(c).is_some()).collect();
    let mut runs = Vec::new();
    let mut rest = symbols.as_slice();
    while !rest.is_empty() {
        let full = rest.get(..MAX_IDS).filter(|full| full.len() < rest.len());
        let (run, after) =
            rest.split_at_checked(full.map_or(rest.len(), cut)).unwrap_or((rest, &[]));
        // Marks alone make no sound.
        if run.iter().any(|&c| c.is_alphabetic()) {
            let end = run.iter().rposition(|&c| c != ' ').map_or(0, |last| last + 1);
            let said = run.iter().take(end).skip_while(|&&c| c == ' ');
            runs.push(said.copied().filter_map(id).collect());
        }
        rest = after;
    }
    runs
}

/// How much of a full run to take: to its last pause, in the second half so that no run is
/// tiny, or to its last space, or all of it.
fn cut(full: &[char]) -> usize {
    let after = |mark: fn(&char) -> bool| {
        full.iter().rposition(mark).map(|at| at + 1).filter(|&at| at > full.len() / 2)
    };
    after(|c| matches!(c, '.' | '!' | '?' | ',' | ';' | ':' | '\u{2026}' | '\u{2014}'))
        .or_else(|| after(|c| *c == ' '))
        .unwrap_or(full.len())
}
