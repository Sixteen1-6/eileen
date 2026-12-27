//! How the console sees the core's screen. The driver gives each effect family to one component,
//! and refuses a run where two claim the same (`RunError::FamilyClaimedTwice`), so the view cannot
//! claim the HUD's state or the speech commands beside the part that carries them out. Instead it
//! wraps that part: [`Tee`] copies what it is told to the [`Screen`] and passes every effect on
//! unchanged, and the part keeps its name and its families. Where no part takes the HUD's state,
//! as while the HUD is not built, [`Shown`] takes it; speech commands no part takes stay unserved.
//!
//! The copy goes over a `watch` channel, whose sender never waits for the console to print: the
//! newest screen replaces the one before.

use std::future::Future;
use std::pin::Pin;

use eileen_contracts::core_io::{Effect, EffectFamily};
use eileen_contracts::ids::Envelope;
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, EffectSource};
use tokio::sync::watch;

use crate::console::Screen;

/// The families the console reads.
const READ: [EffectFamily; 2] = [EffectFamily::Hud, EffectFamily::Speech];

/// Lets the console see what `components` are told to show and say.
pub(super) fn watch(components: &mut Vec<Box<dyn Component>>) -> watch::Receiver<Screen> {
    let (screen, seen) = watch::channel(Screen::default());
    let shown = components.iter().any(|part| part.accepts().contains(&EffectFamily::Hud));
    let parts = std::mem::take(components).into_iter().map(|inner| {
        if inner.accepts().iter().any(|family| READ.contains(family)) {
            Box::new(Tee { inner, screen: screen.clone() })
        } else {
            inner
        }
    });
    components.extend(parts);
    if !shown {
        components.push(Box::new(Tee { inner: Box::new(Shown), screen }));
    }
    seen
}

/// A component whose effects the console sees too.
struct Tee {
    inner: Box<dyn Component>,
    screen: watch::Sender<Screen>,
}

impl Component for Tee {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        self.inner.accepts()
    }

    fn start(
        self: Box<Self>,
        mut ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        let Self { inner, screen } = *self;
        ctx.effects = Box::new(Copied { effects: ctx.effects, screen });
        inner.start(ctx)
    }
}

struct Copied {
    effects: Box<dyn EffectSource>,
    screen: watch::Sender<Screen>,
}

impl EffectSource for Copied {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(async {
            let effect = self.effects.recv().await?;
            self.screen.send_if_modified(|screen| screen.see(&effect.body));
            Some(effect)
        })
    }
}

/// Takes the HUD's state where no HUD does, so that it reaches the console.
struct Shown;

impl Component for Shown {
    fn name(&self) -> &'static str {
        super::NAME
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[EffectFamily::Hud]
    }

    fn start(
        self: Box<Self>,
        mut ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(async move {
            while ctx.effects.recv().await.is_some() {}
            Ok(())
        })
    }
}
