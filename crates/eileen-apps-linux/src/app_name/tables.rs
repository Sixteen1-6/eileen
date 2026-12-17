//! The Unicode 16.0 tables the `app_name` rule reads, each a list of inclusive ranges in order.
//! All but [`JOINING_SCRIPTS`] are Unicode's own properties as regex-syntax 0.8.11 has them,
//! which the tests check against proptest's patterns.

/// General category Cf (format).
pub(super) const FORMAT: [(char, char); 21] = [
    ('\u{ad}', '\u{ad}'),       // soft hyphen
    ('\u{600}', '\u{605}'),     // Arabic signs that span the digits after them
    ('\u{61c}', '\u{61c}'),     // Arabic letter mark
    ('\u{6dd}', '\u{6dd}'),     // Arabic end of ayah
    ('\u{70f}', '\u{70f}'),     // Syriac abbreviation mark
    ('\u{890}', '\u{891}'),     // Arabic pound and piastre marks above
    ('\u{8e2}', '\u{8e2}'),     // Arabic disputed end of ayah
    ('\u{180e}', '\u{180e}'),   // Mongolian vowel separator
    ('\u{200b}', '\u{200f}'),   // zero width space, non-joiner and joiner; LRM, RLM
    ('\u{202a}', '\u{202e}'),   // embeddings, pop directional formatting, overrides
    ('\u{2060}', '\u{2064}'),   // word joiner, invisible operators
    ('\u{2066}', '\u{206f}'),   // isolates; deprecated shaping controls
    ('\u{feff}', '\u{feff}'),   // byte order mark
    ('\u{fff9}', '\u{fffb}'),   // interlinear annotation marks
    ('\u{110bd}', '\u{110bd}'), // Kaithi number sign
    ('\u{110cd}', '\u{110cd}'), // Kaithi number sign above
    ('\u{13430}', '\u{1343f}'), // Egyptian hieroglyph format controls
    ('\u{1bca0}', '\u{1bca3}'), // shorthand format controls
    ('\u{1d173}', '\u{1d17a}'), // musical symbol format controls
    ('\u{e0001}', '\u{e0001}'), // language tag
    ('\u{e0020}', '\u{e007f}'), // tags
];

/// `Default_Ignorable_Code_Point`: what a renderer shows nothing for, unless it has a job.
pub(super) const IGNORABLE: [(char, char); 17] = [
    ('\u{ad}', '\u{ad}'),
    ('\u{34f}', '\u{34f}'),
    ('\u{61c}', '\u{61c}'),
    ('\u{115f}', '\u{1160}'),
    ('\u{17b4}', '\u{17b5}'),
    ('\u{180b}', '\u{180f}'),
    ('\u{200b}', '\u{200f}'),
    ('\u{202a}', '\u{202e}'),
    ('\u{2060}', '\u{206f}'),
    ('\u{3164}', '\u{3164}'),
    ('\u{fe00}', '\u{fe0f}'),
    ('\u{feff}', '\u{feff}'),
    ('\u{ffa0}', '\u{ffa0}'),
    ('\u{fff0}', '\u{fff8}'),
    ('\u{1bca0}', '\u{1bca3}'),
    ('\u{1d173}', '\u{1d17a}'),
    ('\u{e0000}', '\u{e0fff}'),
];

/// `Variation_Selector`, which picks one of a character's forms: the Mongolian free variation
/// selectors, U+FE00 to U+FE0F (U+FE0F asks for an emoji's colour form), and the ideographic
/// variation selectors.
pub(super) const VARIATION_SELECTORS: [(char, char); 4] = [
    ('\u{180b}', '\u{180d}'),
    ('\u{180f}', '\u{180f}'),
    ('\u{fe00}', '\u{fe0f}'),
    ('\u{e0100}', '\u{e01ef}'),
];

/// The viramas: canonical combining class 9, which `Grapheme_Link` is. A joiner after one asks
/// for a conjunct's form, as RFC 5892's rules for the joiners (appendix A.1 and A.2) have it.
pub(super) const VIRAMAS: [(char, char); 58] = [
    ('\u{94d}', '\u{94d}'),
    ('\u{9cd}', '\u{9cd}'),
    ('\u{a4d}', '\u{a4d}'),
    ('\u{acd}', '\u{acd}'),
    ('\u{b4d}', '\u{b4d}'),
    ('\u{bcd}', '\u{bcd}'),
    ('\u{c4d}', '\u{c4d}'),
    ('\u{ccd}', '\u{ccd}'),
    ('\u{d3b}', '\u{d3c}'),
    ('\u{d4d}', '\u{d4d}'),
    ('\u{dca}', '\u{dca}'),
    ('\u{e3a}', '\u{e3a}'),
    ('\u{eba}', '\u{eba}'),
    ('\u{f84}', '\u{f84}'),
    ('\u{1039}', '\u{103a}'),
    ('\u{1714}', '\u{1715}'),
    ('\u{1734}', '\u{1734}'),
    ('\u{17d2}', '\u{17d2}'),
    ('\u{1a60}', '\u{1a60}'),
    ('\u{1b44}', '\u{1b44}'),
    ('\u{1baa}', '\u{1bab}'),
    ('\u{1bf2}', '\u{1bf3}'),
    ('\u{2d7f}', '\u{2d7f}'),
    ('\u{a806}', '\u{a806}'),
    ('\u{a82c}', '\u{a82c}'),
    ('\u{a8c4}', '\u{a8c4}'),
    ('\u{a953}', '\u{a953}'),
    ('\u{a9c0}', '\u{a9c0}'),
    ('\u{aaf6}', '\u{aaf6}'),
    ('\u{abed}', '\u{abed}'),
    ('\u{10a3f}', '\u{10a3f}'),
    ('\u{11046}', '\u{11046}'),
    ('\u{11070}', '\u{11070}'),
    ('\u{1107f}', '\u{1107f}'),
    ('\u{110b9}', '\u{110b9}'),
    ('\u{11133}', '\u{11134}'),
    ('\u{111c0}', '\u{111c0}'),
    ('\u{11235}', '\u{11235}'),
    ('\u{112ea}', '\u{112ea}'),
    ('\u{1134d}', '\u{1134d}'),
    ('\u{113ce}', '\u{113d0}'),
    ('\u{11442}', '\u{11442}'),
    ('\u{114c2}', '\u{114c2}'),
    ('\u{115bf}', '\u{115bf}'),
    ('\u{1163f}', '\u{1163f}'),
    ('\u{116b6}', '\u{116b6}'),
    ('\u{1172b}', '\u{1172b}'),
    ('\u{11839}', '\u{11839}'),
    ('\u{1193d}', '\u{1193e}'),
    ('\u{119e0}', '\u{119e0}'),
    ('\u{11a34}', '\u{11a34}'),
    ('\u{11a47}', '\u{11a47}'),
    ('\u{11a99}', '\u{11a99}'),
    ('\u{11c3f}', '\u{11c3f}'),
    ('\u{11d44}', '\u{11d45}'),
    ('\u{11d97}', '\u{11d97}'),
    ('\u{11f41}', '\u{11f42}'),
    ('\u{1612f}', '\u{1612f}'),
];

/// `Extended_Pictographic`, the characters a zero width joiner joins into one emoji (UAX #29's
/// rule GB11).
pub(super) const PICTOGRAPHS: [(char, char); 78] = [
    ('\u{a9}', '\u{a9}'),
    ('\u{ae}', '\u{ae}'),
    ('\u{203c}', '\u{203c}'),
    ('\u{2049}', '\u{2049}'),
    ('\u{2122}', '\u{2122}'),
    ('\u{2139}', '\u{2139}'),
    ('\u{2194}', '\u{2199}'),
    ('\u{21a9}', '\u{21aa}'),
    ('\u{231a}', '\u{231b}'),
    ('\u{2328}', '\u{2328}'),
    ('\u{2388}', '\u{2388}'),
    ('\u{23cf}', '\u{23cf}'),
    ('\u{23e9}', '\u{23f3}'),
    ('\u{23f8}', '\u{23fa}'),
    ('\u{24c2}', '\u{24c2}'),
    ('\u{25aa}', '\u{25ab}'),
    ('\u{25b6}', '\u{25b6}'),
    ('\u{25c0}', '\u{25c0}'),
    ('\u{25fb}', '\u{25fe}'),
    ('\u{2600}', '\u{2605}'),
    ('\u{2607}', '\u{2612}'),
    ('\u{2614}', '\u{2685}'),
    ('\u{2690}', '\u{2705}'),
    ('\u{2708}', '\u{2712}'),
    ('\u{2714}', '\u{2714}'),
    ('\u{2716}', '\u{2716}'),
    ('\u{271d}', '\u{271d}'),
    ('\u{2721}', '\u{2721}'),
    ('\u{2728}', '\u{2728}'),
    ('\u{2733}', '\u{2734}'),
    ('\u{2744}', '\u{2744}'),
    ('\u{2747}', '\u{2747}'),
    ('\u{274c}', '\u{274c}'),
    ('\u{274e}', '\u{274e}'),
    ('\u{2753}', '\u{2755}'),
    ('\u{2757}', '\u{2757}'),
    ('\u{2763}', '\u{2767}'),
    ('\u{2795}', '\u{2797}'),
    ('\u{27a1}', '\u{27a1}'),
    ('\u{27b0}', '\u{27b0}'),
    ('\u{27bf}', '\u{27bf}'),
    ('\u{2934}', '\u{2935}'),
    ('\u{2b05}', '\u{2b07}'),
    ('\u{2b1b}', '\u{2b1c}'),
    ('\u{2b50}', '\u{2b50}'),
    ('\u{2b55}', '\u{2b55}'),
    ('\u{3030}', '\u{3030}'),
    ('\u{303d}', '\u{303d}'),
    ('\u{3297}', '\u{3297}'),
    ('\u{3299}', '\u{3299}'),
    ('\u{1f000}', '\u{1f0ff}'),
    ('\u{1f10d}', '\u{1f10f}'),
    ('\u{1f12f}', '\u{1f12f}'),
    ('\u{1f16c}', '\u{1f171}'),
    ('\u{1f17e}', '\u{1f17f}'),
    ('\u{1f18e}', '\u{1f18e}'),
    ('\u{1f191}', '\u{1f19a}'),
    ('\u{1f1ad}', '\u{1f1e5}'),
    ('\u{1f201}', '\u{1f20f}'),
    ('\u{1f21a}', '\u{1f21a}'),
    ('\u{1f22f}', '\u{1f22f}'),
    ('\u{1f232}', '\u{1f23a}'),
    ('\u{1f23c}', '\u{1f23f}'),
    ('\u{1f249}', '\u{1f3fa}'),
    ('\u{1f400}', '\u{1f53d}'),
    ('\u{1f546}', '\u{1f64f}'),
    ('\u{1f680}', '\u{1f6ff}'),
    ('\u{1f774}', '\u{1f77f}'),
    ('\u{1f7d5}', '\u{1f7ff}'),
    ('\u{1f80c}', '\u{1f80f}'),
    ('\u{1f848}', '\u{1f84f}'),
    ('\u{1f85a}', '\u{1f85f}'),
    ('\u{1f888}', '\u{1f88f}'),
    ('\u{1f8ae}', '\u{1f8ff}'),
    ('\u{1f90c}', '\u{1f93a}'),
    ('\u{1f93c}', '\u{1f945}'),
    ('\u{1f947}', '\u{1faff}'),
    ('\u{1fc00}', '\u{1fffd}'),
];

/// The blocks of the scripts whose letters join one another, where a zero width non-joiner
/// keeps two letters apart. RFC 5892's appendix A.1 asks for the letters' joining types; these
/// blocks hold every letter Unicode 16.0's `ArabicShaping.txt` gives one.
pub(super) const JOINING_SCRIPTS: [(char, char); 11] = [
    ('\u{600}', '\u{77f}'),     // Arabic, Syriac, Arabic Supplement
    ('\u{7c0}', '\u{7ff}'),     // NKo
    ('\u{840}', '\u{8ff}'),     // Mandaic, Syriac Supplement, Arabic Extended-B and -A
    ('\u{1800}', '\u{18af}'),   // Mongolian
    ('\u{a840}', '\u{a87f}'),   // Phags-pa
    ('\u{10ac0}', '\u{10aff}'), // Manichaean
    ('\u{10b80}', '\u{10baf}'), // Psalter Pahlavi
    ('\u{10d00}', '\u{10d3f}'), // Hanifi Rohingya
    ('\u{10ec0}', '\u{10eff}'), // Arabic Extended-C
    ('\u{10f30}', '\u{10fdf}'), // Sogdian, Old Uyghur, Chorasmian
    ('\u{1e900}', '\u{1e95f}'), // Adlam
];
