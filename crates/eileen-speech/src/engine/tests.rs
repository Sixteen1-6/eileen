use eileen_contracts::ids::TraceCtx;
use eileen_contracts::speech::LanguageSupport;

use super::{EngineError, EngineManifest, Registry, Synth, SynthFuture, Synthesis};

const MANIFEST: &str = r#"
name = "drama-3"
runtime = "mlx"
model = "/models/drama 3"
platforms = ["macos"]
cloning = true
streaming = true
licence = "test only"
command = ["/opt/voice bridge", "--stdio"]
"#;

#[test]
fn registers_a_validated_manifest_once() {
    let mut registry = Registry::default();
    let manifest = EngineManifest::parse(MANIFEST).unwrap();
    registry.register(manifest).unwrap();
    let replacement = EngineManifest::parse(&MANIFEST.replace("mlx", "other")).unwrap();
    assert!(matches!(registry.register(replacement), Err(EngineError::Duplicate)));
    let original = registry.manifest("drama-3").unwrap();
    assert_eq!(original.runtime, "mlx");
    assert!(original.cloning && original.streaming, "both capabilities survived parsing");
    assert_eq!(original.licence, "test only");
    assert!(matches!(registry.build("unknown"), Err(EngineError::Unknown)));
}

#[test]
fn rejects_incomplete_or_ambiguous_manifests() {
    for bad in [
        format!("{MANIFEST}{}", " ".repeat(16 * 1024)),
        MANIFEST.replace("drama-3", "  "),
        MANIFEST.replace("mlx", ""),
        MANIFEST.replace("/models/drama 3", ""),
        MANIFEST.replace("test only", " "),
        MANIFEST.replace("\"macos\"", ""),
        MANIFEST.replace("macos", "unknown"),
        MANIFEST.replace("/opt/voice bridge", ""),
        MANIFEST.replace("[\"/opt/voice bridge\", \"--stdio\"]", "[]"),
        MANIFEST.replace("true", "1"),
        MANIFEST.replace("cloning = true", ""),
        MANIFEST.replace("--stdio", "\\u0000"),
        MANIFEST.replace("streaming", "steaming"),
        format!("{MANIFEST}name = 'again'"),
    ] {
        assert!(EngineManifest::parse(&bad).is_err(), "accepted {bad}");
    }
}

#[test]
fn checks_platform_before_starting_an_engine() {
    let other = if cfg!(windows) { "linux" } else { "windows" };
    let mut registry = Registry::default();
    registry.register(EngineManifest::parse(&MANIFEST.replace("macos", other)).unwrap()).unwrap();
    assert!(matches!(registry.build("drama-3"), Err(EngineError::Platform)));
}

struct Local(LanguageSupport);

impl Synth for Local {
    fn languages(&self) -> &LanguageSupport {
        &self.0
    }

    fn synthesize<'a>(
        &'a mut self,
        _ctx: TraceCtx,
        _voice: &'a str,
        _clause: &'a str,
        _emit: &'a mut (dyn FnMut(&[i16]) -> bool + Send),
    ) -> SynthFuture<'a> {
        Box::pin(async { Ok(Synthesis::Cancelled) })
    }
}

#[test]
fn builds_an_in_process_adapter_from_its_manifest() {
    let (metadata, _) = MANIFEST.split_once("command").unwrap();
    let entry =
        format!("{metadata}languages = ['en', 'fr']").replace("macos", std::env::consts::OS);
    let mut registry = Registry::default();
    registry
        .register_with(EngineManifest::parse(&entry).unwrap(), |manifest| {
            Ok(Box::new(Local(manifest.languages.clone())))
        })
        .unwrap();
    let synth = registry.build("drama-3").unwrap();
    assert_eq!(synth.languages(), &LanguageSupport::Listed(vec!["en".into(), "fr".into()]));
}
