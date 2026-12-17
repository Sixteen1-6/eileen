//! The voice engine manifest (BUILD.md section 2.8, decision D94).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::LanguageSupport;
use crate::connectors::Platform;
use crate::ids::Personal;

/// One voice engine's manifest (BUILD.md section 2.8, decision D94): the small TOML file the user
/// installs on this machine for an engine that runs as a local command, or the entry a built-in
/// engine registers in code. `eileen-speech` validates it, registers the engine under its name,
/// and starts nothing until a voice speaks with it. A command engine described in TOML:
///
/// ```toml
/// name = "ming-3"
/// runtime = "mlx"
/// model = "/Users/me/models/ming-3"
/// platforms = ["mac_os"]
/// languages = { listed = ["en", "zh"] }
/// cloning = false
/// streaming = true
/// licence = "MIT"
/// command = ["/Users/me/voice/ming-bridge", "--stdio"]
/// ```
///
/// A command engine speaks the speech pipe's frames over its standard input and output, and its
/// `Speak` names the voice but carries no reference clip, so a command engine cannot speak in a
/// cloned voice until that protocol carries the consented reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EngineManifest {
    /// The name `voice.engines.<voice>` selects: 1 to 64 bytes of lowercase ASCII letters,
    /// digits, `-`, `.` and `_`, starting with a letter or digit, unique on the machine.
    pub name: String,
    /// The runtime that loads the model, for example `mlx` or `ort`.
    pub runtime: String,
    /// For a command engine, the model's absolute path, which the command receives in
    /// `EILEEN_VOICE_MODEL`; for a built-in engine, its entry in `models.toml`.
    pub model: Personal<String>,
    /// The operating systems it runs on.
    pub platforms: Vec<Platform>,
    /// The languages its model's publisher lists. Omitted, the manifest claims none.
    #[serde(default = "no_language")]
    pub languages: LanguageSupport,
    /// Whether it can speak in a consented, cloned voice.
    pub cloning: bool,
    /// Whether it can hand over audio before it finishes a clause.
    pub streaming: bool,
    /// The model's terms.
    pub licence: String,
    /// For an engine that runs as a local command, the absolute path of its executable, then its
    /// arguments, passed as written with no shell. Absent for a built-in engine.
    pub command: Option<Personal<Vec<String>>>,
}

/// The languages of a manifest that lists none.
const fn no_language() -> LanguageSupport {
    LanguageSupport::Listed(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::{EngineManifest, LanguageSupport, Personal, Platform};

    const COMMAND_ENGINE: &str = r#"
name = "ming-3"
runtime = "mlx"
model = "/Users/me/models/ming-3"
platforms = ["mac_os"]
languages = { listed = ["en", "zh"] }
cloning = false
streaming = true
licence = "MIT"
command = ["/Users/me/voice/ming-bridge", "--stdio"]
"#;

    #[test]
    fn a_manifest_reads_from_its_toml_file_and_back() {
        let manifest: EngineManifest = toml::from_str(COMMAND_ENGINE).unwrap();
        let expected = EngineManifest {
            name: "ming-3".to_owned(),
            runtime: "mlx".to_owned(),
            model: Personal::new("/Users/me/models/ming-3".to_owned()),
            platforms: vec![Platform::MacOs],
            languages: LanguageSupport::Listed(vec!["en".to_owned(), "zh".to_owned()]),
            cloning: false,
            streaming: true,
            licence: "MIT".to_owned(),
            command: Some(Personal::new(vec![
                "/Users/me/voice/ming-bridge".to_owned(),
                "--stdio".to_owned(),
            ])),
        };
        assert_eq!(manifest, expected, "every field of the documented example");
        let written = toml::to_string(&manifest).unwrap();
        assert_eq!(toml::from_str::<EngineManifest>(&written).unwrap(), manifest, "round trip");
    }

    #[test]
    fn a_built_in_entry_omits_its_command_and_may_omit_its_languages() {
        let entry = "name = 'kokoro'\nruntime = 'ort'\nmodel = 'kokoro-v1'\nplatforms = \
                     ['windows', 'linux']\ncloning = false\nstreaming = true\nlicence = \
                     'Apache-2.0'\n";
        let manifest: EngineManifest = toml::from_str(entry).unwrap();
        assert_eq!(manifest.command, None, "no command");
        assert_eq!(manifest.languages, LanguageSupport::Listed(Vec::new()), "no language claimed");
        let any: EngineManifest = toml::from_str(&format!("{entry}languages = 'any'")).unwrap();
        assert_eq!(any.languages, LanguageSupport::Any, "any language");
    }

    #[test]
    fn an_unknown_or_missing_field_is_refused() {
        let unknown = format!("{COMMAND_ENGINE}shell = true");
        assert!(toml::from_str::<EngineManifest>(&unknown).is_err(), "unknown field");
        let missing = COMMAND_ENGINE.replace("licence = \"MIT\"\n", "");
        assert!(toml::from_str::<EngineManifest>(&missing).is_err(), "no licence");
        let platform = COMMAND_ENGINE.replace("mac_os", "plan9");
        assert!(toml::from_str::<EngineManifest>(&platform).is_err(), "unknown platform");
    }
}
