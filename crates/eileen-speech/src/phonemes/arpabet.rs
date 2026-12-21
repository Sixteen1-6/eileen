//! `CMUdict`'s phones as the phonemes Kokoro was trained on.
//!
//! The dictionary writes careful speech in `ARPAbet`. Kokoro learned from misaki's notation, which
//! writes connected speech: a stress mark stands right before its vowel, "ty" in "city" is a tap
//! (`T`), an unstressed vowel before l or n shrinks to `ᵊ`, and the endings -ed and -es have a
//! vowel of their own (`ᵻ`). The rules below were kept because each brings the dictionary closer
//! to misaki's own output on its published test texts, measured one at a time
//! (`docs/wp/WP4-voice.md` has the numbers).

#[cfg(test)]
mod tests;

/// One sound of American English, as `CMUdict` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(super) enum Sound {
    Aa,
    Ae,
    Ah,
    Ao,
    Aw,
    Ay,
    Eh,
    Er,
    Ey,
    Ih,
    Iy,
    Ow,
    Oy,
    Uh,
    Uw,
    B,
    Ch,
    D,
    Dh,
    F,
    G,
    Hh,
    Jh,
    K,
    L,
    M,
    N,
    Ng,
    P,
    R,
    S,
    Sh,
    T,
    Th,
    V,
    W,
    Y,
    Z,
    Zh,
}

/// Every sound with its name in the dictionary and its Kokoro phoneme, vowels first.
const SOUNDS: [(&str, Sound, &str); 39] = [
    ("AA", Sound::Aa, "ɑ"),
    ("AE", Sound::Ae, "æ"),
    ("AH", Sound::Ah, "ʌ"),
    ("AO", Sound::Ao, "ɔ"),
    ("AW", Sound::Aw, "W"),
    ("AY", Sound::Ay, "I"),
    ("EH", Sound::Eh, "ɛ"),
    ("ER", Sound::Er, "ɜɹ"),
    ("EY", Sound::Ey, "A"),
    ("IH", Sound::Ih, "ɪ"),
    ("IY", Sound::Iy, "i"),
    ("OW", Sound::Ow, "O"),
    ("OY", Sound::Oy, "Y"),
    ("UH", Sound::Uh, "ʊ"),
    ("UW", Sound::Uw, "u"),
    ("B", Sound::B, "b"),
    ("CH", Sound::Ch, "ʧ"),
    ("D", Sound::D, "d"),
    ("DH", Sound::Dh, "ð"),
    ("F", Sound::F, "f"),
    ("G", Sound::G, "ɡ"),
    ("HH", Sound::Hh, "h"),
    ("JH", Sound::Jh, "ʤ"),
    ("K", Sound::K, "k"),
    ("L", Sound::L, "l"),
    ("M", Sound::M, "m"),
    ("N", Sound::N, "n"),
    ("NG", Sound::Ng, "ŋ"),
    ("P", Sound::P, "p"),
    ("R", Sound::R, "ɹ"),
    ("S", Sound::S, "s"),
    ("SH", Sound::Sh, "ʃ"),
    ("T", Sound::T, "t"),
    ("TH", Sound::Th, "θ"),
    ("V", Sound::V, "v"),
    ("W", Sound::W, "w"),
    ("Y", Sound::Y, "j"),
    ("Z", Sound::Z, "z"),
    ("ZH", Sound::Zh, "ʒ"),
];

impl Sound {
    /// Every sound.
    pub(super) fn all() -> impl Iterator<Item = Self> {
        SOUNDS.iter().map(|(_, sound, _)| *sound)
    }

    pub(super) const fn is_vowel(self) -> bool {
        (self as u8) < Self::B as u8
    }

    fn symbol(self) -> &'static str {
        SOUNDS.get(usize::from(self as u8)).map_or("", |(_, _, symbol)| symbol)
    }
}

/// How strongly a vowel is said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Stress {
    /// Not at all, which is also what every consonant has.
    None,
    Primary,
    Secondary,
}

/// A sound and its stress.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Phone {
    pub(super) sound: Sound,
    pub(super) stress: Stress,
}

impl Phone {
    /// Reads one phone of the dictionary: "AH0", "NG". A vowel has a stress and a consonant none.
    pub(super) fn read(name: &str) -> Option<Self> {
        let sound = name.trim_end_matches(['0', '1', '2']);
        let digit = name.strip_prefix(sound)?;
        let stress = match digit {
            "" | "0" => Stress::None,
            "1" => Stress::Primary,
            "2" => Stress::Secondary,
            _ => return None,
        };
        let (_, sound, _) = SOUNDS.iter().find(|(known, _, _)| *known == sound)?;
        (sound.is_vowel() != digit.is_empty()).then_some(Self { sound: *sound, stress })
    }

    pub(super) const fn is_vowel(self) -> bool {
        self.sound.is_vowel()
    }

    /// A vowel that is said, but not stressed.
    fn is_weak(self) -> bool {
        self.is_vowel() && self.stress == Stress::None
    }
}

/// A phone and the ones around it.
#[derive(Clone, Copy)]
struct Near {
    phone: Phone,
    first: bool,
    before: [Option<Phone>; 2],
    after: [Option<Phone>; 3],
}

impl Near {
    fn of(phones: &[Phone], index: usize) -> Option<Self> {
        let at = |index: Option<usize>| index.and_then(|index| phones.get(index)).copied();
        Some(Self {
            phone: *phones.get(index)?,
            first: index == 0,
            before: [at(index.checked_sub(1)), at(index.checked_sub(2))],
            after: [at(Some(index + 1)), at(Some(index + 2)), at(Some(index + 3))],
        })
    }

    fn next(&self) -> Option<Sound> {
        self.after[0].map(|phone| phone.sound)
    }

    fn previous(&self) -> Option<Sound> {
        self.before[0].map(|phone| phone.sound)
    }

    /// Whether the word ends after the next phone.
    const fn before_last(&self) -> bool {
        self.after[0].is_some() && self.after[1].is_none()
    }

    /// Whether the next phone, a consonant, ends its syllable.
    fn closes(&self) -> bool {
        !self.after[1].is_some_and(Phone::is_vowel)
    }
}

/// The phonemes of `phones`, which spell `word`.
pub(super) fn phonemes(phones: &[Phone], word: &str) -> String {
    let phones = settled(phones);
    let first_stressed = phones.iter().filter(|phone| phone.is_vowel()).nth(1).copied();
    let mut out = String::with_capacity(phones.len() * 3);
    for near in (0..phones.len()).filter_map(|index| Near::of(&phones, index)) {
        let Phone { sound, stress } = near.phone;
        // "in" and "im" right before the stressed syllable: "important", "include".
        let prefix = near.first
            && sound == Sound::Ih
            && matches!(near.next(), Some(Sound::N | Sound::M))
            && first_stressed.is_some_and(|second| second.stress == Stress::Primary);
        match stress {
            Stress::Primary => out.push('ˈ'),
            Stress::Secondary if !prefix => out.push('ˌ'),
            Stress::Secondary | Stress::None => {}
        }
        out.push_str(symbol(&near, word));
    }
    out
}

/// The dictionary marks the last vowel of "taxi" and "bodies" as half stressed; it is not.
fn settled(phones: &[Phone]) -> Vec<Phone> {
    let mut phones = phones.to_vec();
    let plural = phones.last().is_some_and(|last| matches!(last.sound, Sound::Z | Sound::D));
    let end = phones.len().saturating_sub(if plural { 2 } else { 1 });
    if let Some(last) = phones.get_mut(end).filter(|_| end > 0)
        && last.sound == Sound::Iy
        && last.stress == Stress::Secondary
    {
        last.stress = Stress::None;
    }
    phones
}

/// One phone's symbol where it stands.
fn symbol(near: &Near, word: &str) -> &'static str {
    use Sound::{Ae, Ah, Eh, Er, G, Ih, Iy, K, M, N, R, T, Uw};
    let Phone { sound, stress } = near.phone;
    let weak = stress == Stress::None;
    let next = near.next();
    match (sound, next) {
        (Ah | Ih, _) if weak => reduced(near, word),
        (Er, _) if weak => "əɹ",
        // "enough", "exam"
        (Eh, Some(N | M | K | G)) if weak && near.first => "ɪ",
        // "advice"
        (Ae, Some(Sound::D)) if weak && near.first => "ə",
        // "carry", "near"
        (Ae, Some(R)) => "ɛ",
        (Iy, Some(R)) if !weak => "ɪ",
        // "situation"
        (Uw, Some(next)) if weak && next.is_vowel() => "əw",
        (T, _) if is_tap(near) => "T",
        _ => sound.symbol(),
    }
}

/// Whether a T is the quick tap of "city" and "party". Before "-en" it is not: "button".
fn is_tap(near: &Near) -> bool {
    let after_vowel = near.before[0].is_some_and(|b| b.is_vowel() || b.sound == Sound::R);
    let weak = near.after[0].is_some_and(Phone::is_weak);
    let schwa = matches!(near.next(), Some(Sound::Ah | Sound::Ih));
    let en = schwa
        && near.after[1].is_some_and(|phone| phone.sound == Sound::N)
        && !near.after[2].is_some_and(Phone::is_vowel);
    after_vowel && weak && !en
}

/// The unstressed vowels the dictionary writes AH0 and IH0, which speech has four of.
fn reduced(near: &Near, word: &str) -> &'static str {
    use Sound::{Ah, Ch, D, F, Ih, Iy, Jh, K, L, M, N, Ng, P, R, S, Sh, T, V, W, Y, Z, Zh};
    let ah = near.phone.sound == Ah;
    let (before, next) = (near.previous(), near.next());
    let after_vowel = near.before[1].is_some_and(Phone::is_vowel);
    let second = near.after[1].map(|phone| phone.sound);
    let third = near.after[2].map(|phone| phone.sound);
    let last = near.before_last();
    // At most one consonant follows the next phone.
    let near_end = third.is_none() && near.closes() && next.is_some();
    match next {
        Some(N) if ah && near.first && word.starts_with("un") => "ˌʌ",
        // "wanted"
        Some(D) if last && matches!(before, Some(T | D)) && word.ends_with("ed") => "ᵻ",
        // "boxes"
        Some(Z) if last && matches!(before, Some(S | Z | Sh | Zh | Ch | Jh)) => "ᵻ",
        // "fastest"
        Some(S) if second == Some(T) && third.is_none() && word.ends_with("est") => "ᵻ",
        // "button", then "important" and "listen", then "moment"
        Some(N)
            if near.closes()
                && before == Some(T)
                && (after_vowel || is_r(near.before[1]))
                && matches!(second, None | Some(Z | L)) =>
        {
            ""
        }
        Some(N) if near.closes() && matches!(before, Some(S | Z | T | D | P)) => "ᵊ",
        Some(N) if second == Some(T) && before == Some(M) => "ᵊ",
        // "little", "careful"
        Some(L) if near_end && near.before[0].is_some_and(|b| !b.is_vowel()) => {
            if matches!(before, Some(R | W | Y)) { "ə" } else { "ᵊ" }
        }
        // "quickly"
        Some(L)
            if second == Some(Iy)
                && third.is_none()
                && matches!(before, Some(K | N | Z | M | F)) =>
        {
            "ᵊ"
        }
        Some(Ng | Sh) => "ɪ",
        Some(K) if ah && !word.trim_end_matches('s').ends_with("ic") => "ə",
        Some(Jh | K | V) if near_end => "ɪ",
        // "invite", "artist"
        _ if near.phone.sound == Ih && near.first => "ɪ",
        Some(S) if !ah && second == Some(T) && matches!(third, None | Some(S)) => "ɪ",
        Some(S | N | T) => "ə",
        _ if !ah && (last || next.is_none()) => "ɪ",
        _ => "ə",
    }
}

fn is_r(phone: Option<Phone>) -> bool {
    phone.is_some_and(|phone| phone.sound == Sound::R)
}
