use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use eileen_contracts::core_io::EffectFamily;
use eileen_contracts::ids::TurnId;
use eileen_contracts::jobs::Route;
use eileen_contracts::speech::LanguageSupport;
use eileen_trace::Redactor;

use crate::{
    AnyWorker, BrainBackend, BrainSuite, DriverError, HarnessConfig, WorkerDriver, brain_benchmark,
    brain_for, component, worker_for,
};

/// The output of a future that is ready at once, as every stub driver's is.
fn at_once<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    match future.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("a stub driver answers at once"),
    }
}

#[test]
fn only_the_claude_route_has_a_worker_driver() {
    for route in Route::ALL {
        let driver = worker_for(route, &HarnessConfig::default(), &Arc::new(Redactor::new()));
        if route == Route::Claude {
            assert!(matches!(driver, Ok(AnyWorker::Claude(_))), "v0.1 builds Claude");
        } else {
            let refused = Some(DriverError::RouteUnavailable { route });
            assert_eq!(driver.err(), refused, "{route:?} is a designed slot");
        }
    }
}

#[test]
fn a_claude_worker_without_a_session_reports_any_language_and_no_events() {
    let mut worker =
        worker_for(Route::Claude, &HarnessConfig::default(), &Arc::new(Redactor::new())).unwrap();
    assert_eq!(worker.route(), Route::Claude, "its route");
    assert_eq!(worker.languages(), LanguageSupport::Any, "Claude reports any language");
    assert!(at_once(worker.next_event()).is_none(), "no session, so no event");
}

#[test]
fn the_claude_brain_needs_a_session_before_its_first_turn() {
    let mut brain = brain_for(Route::Claude, &HarnessConfig::default()).unwrap();
    assert_eq!(brain.route(), Route::Claude, "the selected route");
    assert_eq!(brain.languages(), LanguageSupport::Any, "Claude reports any language");
    let turn = brain.turn(TurnId::from_parts(1, 1), "Hello".to_owned());
    assert_eq!(at_once(turn), Err(DriverError::NoSession), "no session for the turn");
    assert_eq!(at_once(brain.interrupt()), Err(DriverError::NoSession), "nothing to interrupt");
    assert_eq!(at_once(brain.next_event()), None, "no event before start");
    let result = at_once(brain_benchmark(&mut brain, &BrainSuite::default()));
    assert_eq!(result.route, Route::Claude, "the benchmarked route");
    assert_eq!(result.first_word_p50_ms, None, "the stub measures nothing");
    for route in Route::ALL.into_iter().filter(|route| *route != Route::Claude) {
        let unavailable = brain_for(route, &HarnessConfig::default()).err();
        assert_eq!(unavailable, Some(DriverError::RouteUnavailable { route }), "a designed slot");
    }
}

#[test]
fn the_component_and_its_unwired_stand_in_take_the_brain_and_worker_families() {
    struct Closed;
    impl crate::SessionEndpoints for Closed {
        fn open(
            &self,
            _session: eileen_contracts::ids::WorkerSessionId,
            _role: eileen_contracts::core_io::ShimRole,
            _grounds: &crate::SessionGrounds,
        ) -> Result<
            (eileen_contracts::harness::HookEndpoint, eileen_contracts::harness::ShimEndpoint),
            crate::EndpointError,
        > {
            Err(crate::EndpointError::Role)
        }
        fn close(&self, _session: eileen_contracts::ids::WorkerSessionId) {}
    }
    let redactor = Arc::new(Redactor::new());
    let harness = component(&HarnessConfig::default(), Arc::new(Closed), redactor);
    for harness in [harness, crate::unwired()] {
        assert_eq!(harness.name(), "harness", "its name");
        let families = [EffectFamily::Brain, EffectFamily::Worker];
        assert_eq!(harness.accepts(), families, "its families");
    }
}
