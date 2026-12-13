use std::collections::BTreeMap;
use std::path::PathBuf;

use eileen_contracts::speech::LanguageSupport;

use super::{
    Cancel, EngineError, Needs, Pace, Registry, Sink, Synth, SynthFuture, Synthesis, Utterance,
    parse_manifest,
};

/// This operating system as a manifest names it.
const HERE: &str = if cfg!(windows) {
    "windows"
} else if cfg!(target_os = "macos") {
    "mac_os"
} else {
    "linux"
};

/// A command engine whose executable (this test binary) and model folder (this crate) exist.
/// Literal TOML strings keep Windows paths as they are.
fn manifest_for(os: &str, program: &str, model: &str) -> String {
    format!(
        "name = 'drama-3'
runtime = 'mlx'
model = '{model}'
platforms = ['{os}']
cloning = false
streaming = true
licence = 'test only'
command = ['{program}', '--stdio']
"
    )
}

fn program() -> String {
    std::env::current_exe().unwrap().display().to_string()
}

fn model() -> String {
    env!("CARGO_MANIFEST_DIR").to_owned()
}

fn manifest(os: &str) -> String {
    manifest_for(os, &program(), &model())
}

fn other_os() -> &'static str {
    if cfg!(windows) { "linux" } else { "windows" }
}

#[test]
fn registers_a_validated_manifest_once() {
    let mut registry = Registry::default();
    registry.register(parse_manifest(&manifest(HERE)).unwrap()).unwrap();
    let replacement = parse_manifest(&manifest(HERE).replace("mlx", "other")).unwrap();
    assert_eq!(registry.register(replacement), Err(EngineError::Duplicate), "names are unique");
    let original = registry.manifest("drama-3").unwrap();
    assert_eq!(original.runtime, "mlx", "the first registration stays");
    assert!(!original.cloning && original.streaming, "both capabilities survived parsing");
    assert_eq!(original.licence, "test only", "terms");
    assert_eq!(original.languages, LanguageSupport::Listed(Vec::new()), "no language claimed");
    assert!(registry.manifest("unknown").is_none(), "only registered names");
}

#[test]
fn rejects_incomplete_or_ambiguous_manifests() {
    let good = manifest(HERE);
    let program = format!("'{}'", program());
    for bad in [
        format!("{good}{}", " ".repeat(16 * 1024)),
        good.replace("'drama-3'", "'  '"),
        good.replace("drama-3", "Drama-3"),
        good.replace("drama-3", "drama 3"),
        good.replace("drama-3", "-drama"),
        good.replace("drama-3", &"d".repeat(65)),
        good.replace("'mlx'", "''"),
        good.replace("'test only'", "' '"),
        good.replace(&format!("'{HERE}'"), ""),
        good.replace(&format!("'{HERE}'"), "'plan9'"),
        good.replace(&format!("[{program}, '--stdio']"), "[]"),
        good.replace(&program, "'bridge'"),
        good.replace(&format!("'{}'", model()), "'models/drama'"),
        good.replace("'--stdio'", r#""\u0000""#),
        good.replace("cloning = false", "cloning = 1"),
        good.replace("cloning = false", ""),
        good.replace("streaming", "steaming"),
        format!("{good}languages = []"),
        format!("{good}languages = {{ listed = [''] }}"),
        format!("{good}languages = 'some'"),
        format!("{good}name = 'again'"),
    ] {
        assert!(parse_manifest(&bad).is_err(), "accepted {bad}");
    }
}

#[test]
fn reads_language_claims() {
    let any = parse_manifest(&format!("{}languages = 'any'", manifest(HERE))).unwrap();
    assert_eq!(any.languages, LanguageSupport::Any, "any language");
    let listed = parse_manifest(&format!("{}languages.listed = ['en', 'zh']", manifest(HERE)));
    let expected = LanguageSupport::Listed(vec!["en".to_owned(), "zh".to_owned()]);
    assert_eq!(listed.unwrap().languages, expected, "the publisher's tags");
}

#[test]
fn check_says_why_an_engine_cannot_serve_a_voice() {
    let mut registry = Registry::default();
    let entries = [
        ("elsewhere", manifest(other_os())),
        ("no-command", manifest_for(HERE, &format!("{}.missing", program()), &model())),
        ("no-model", manifest_for(HERE, &program(), &format!("{}.missing", model()))),
        ("ready", manifest(HERE)),
    ];
    for (name, text) in entries {
        let text = text.replace("drama-3", name);
        registry.register(parse_manifest(&text).unwrap()).unwrap();
    }
    let stock = Needs::default();
    assert_eq!(registry.check("absent", stock).err(), Some(EngineError::Unknown));
    assert_eq!(registry.check("elsewhere", stock).err(), Some(EngineError::Platform));
    assert_eq!(registry.check("no-command", stock).err(), Some(EngineError::CommandMissing));
    assert_eq!(registry.check("no-model", stock).err(), Some(EngineError::ModelMissing));
    assert_eq!(registry.check("ready", stock).map(|m| m.name.as_str()), Ok("ready"));
    assert_eq!(registry.build("no-model", stock).err(), Some(EngineError::ModelMissing));
}

#[test]
fn a_command_engine_cannot_serve_a_cloned_voice_yet() {
    // `Speak` carries no reference clip, so a command could not speak in the consented clone.
    let claims = manifest(HERE).replace("cloning = false", "cloning = true");
    assert_eq!(parse_manifest(&claims).err(), Some(EngineError::Invalid("cloning")));
    let mut registry = Registry::default();
    registry.register(parse_manifest(&manifest(HERE)).unwrap()).unwrap();
    let clone = Needs { cloning: true };
    assert_eq!(registry.check("drama-3", clone).err(), Some(EngineError::Capability));
    assert_eq!(registry.build("drama-3", clone).err(), Some(EngineError::Capability));
}

#[test]
fn a_voice_selects_only_a_registered_name() {
    let mut registry = Registry::default();
    let text = format!("{}languages.listed = ['en']", manifest(HERE));
    registry.register(parse_manifest(&text).unwrap()).unwrap();
    let engines = BTreeMap::from([
        ("sam".to_owned(), "drama-3".to_owned()),
        ("ana".to_owned(), "ming-3".to_owned()),
    ]);
    let stock = Needs::default();
    assert_eq!(registry.for_voice(&engines, "max", stock).err(), Some(EngineError::Unknown));
    assert_eq!(registry.for_voice(&engines, "ana", stock).err(), Some(EngineError::Unknown));
    // Building starts nothing, so no runtime is needed until the first utterance.
    let synth = registry.for_voice(&engines, "sam", stock).unwrap();
    assert_eq!(synth.languages(), &LanguageSupport::Listed(vec!["en".to_owned()]), "manifest");
}

struct Local(LanguageSupport);

impl Synth for Local {
    fn languages(&self) -> &LanguageSupport {
        &self.0
    }

    fn speak<'a>(
        &'a mut self,
        _utterance: Utterance<'a>,
        _cancel: Cancel,
        _sink: &'a mut Sink<'a>,
    ) -> SynthFuture<'a> {
        Box::pin(async { Ok(Synthesis::Cancelled) })
    }
}

#[test]
fn builds_an_in_process_adapter_from_its_manifest() {
    let text = manifest(HERE);
    let (metadata, _) = text.split_once("\ncommand = ").unwrap();
    // A built-in cloner, such as Pocket TTS, receives the reference in its own process.
    let entry = format!("{metadata}\nlanguages.listed = ['en', 'fr']")
        .replace(&model(), "kokoro-v1")
        .replace("cloning = false", "cloning = true");
    let mut registry = Registry::default();
    let local: super::Factory = |manifest| Ok(Box::new(Local(manifest.languages.clone())));
    let command = parse_manifest(&manifest(HERE)).unwrap();
    assert_eq!(registry.register_with(command, local), Err(EngineError::Invalid("command")));
    let built_in = parse_manifest(&entry).unwrap();
    assert_eq!(built_in.model.get(), "kokoro-v1", "a models.toml entry, not a path");
    registry.register_with(built_in, local).unwrap();
    let synth = registry.build("drama-3", Needs { cloning: true }).unwrap();
    let tags = LanguageSupport::Listed(vec!["en".into(), "fr".into()]);
    assert_eq!(synth.languages(), &tags, "the adapter came from its manifest");
    let without_command = parse_manifest(&entry.replace("drama-3", "other")).unwrap();
    assert_eq!(registry.register(without_command), Err(EngineError::Invalid("command")));
}

#[test]
fn the_pace_follows_the_real_time_thresholds() {
    for (rtf, pace) in [
        (0, Pace::Live),
        (800, Pace::Live),
        (801, Pace::Announcements),
        (900, Pace::Announcements),
        (901, Pace::WholeLine),
        (u16::MAX, Pace::WholeLine),
    ] {
        assert_eq!(Pace::at(rtf), pace, "{rtf} per mille");
    }
}

#[test]
fn a_manifest_hides_its_paths_from_debug() {
    let manifest = parse_manifest(&manifest(HERE)).unwrap();
    let shown = format!("{manifest:?}");
    let model = PathBuf::from(model());
    assert!(!shown.contains(&model.display().to_string()), "{shown}");
    assert!(!shown.contains("--stdio"), "{shown}");
}
