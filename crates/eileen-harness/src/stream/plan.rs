//! The plan's windows, each as the last `rate_limit_event` about it says: how much of it is used,
//! when it resets, and whether calls are refused for it or paid with usage credits (BUILD.md
//! sections 2.3 and 3.3.8).

use eileen_contracts::harness::ServiceProblem;
use eileen_contracts::ids::WallTime;
use eileen_contracts::jobs::PlanUsage;
use serde_json::Value;

use super::{Line, MAX_KIND_BYTES, cut, str_at};

/// A window of the plan that a `rate_limit_event` reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanWindow {
    /// `five_hour`.
    FiveHour,
    /// `seven_day`, the whole plan's.
    SevenDay,
    /// `seven_day_opus` or `seven_day_sonnet`, which count the calls to one model family alone, a
    /// quantity that [`PlanUsage`] has no field for. A session has one model, so it hears of one.
    OneModel,
}

/// One `rate_limit_event`: one window's use and reset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimit {
    /// The window.
    pub window: PlanWindow,
    /// How much of it is used, in percent; 100 when the CLI says the plan refused a request.
    pub pct: Option<u8>,
    /// When it resets.
    pub resets_at: Option<WallTime>,
    /// Whether the plan refuses calls for it.
    pub rejected: bool,
    /// Whether usage credits pay for calls that the plan refuses.
    pub on_credits: bool,
}

/// The plan's windows as the rate-limit events last reported them. Each event reports one
/// window, and the contract's [`PlanUsage`] holds both with the nearer reset, so the driver keeps
/// one of these for the account and sends what [`PlanWindows::update`] gives. A session keeps one
/// of its own, which says why its calls are refused.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlanWindows {
    five_hour: Option<RateLimit>,
    seven_day: Option<RateLimit>,
    one_model: Option<RateLimit>,
}

impl PlanWindows {
    /// Takes in one event and gives the plan's usage at `now`: each window's last percent and
    /// the nearer of their resets. A window whose reset is not after `now` has started again,
    /// so its old percent and reset are left out until an event reports it again.
    pub fn update(&mut self, limit: RateLimit, now: WallTime) -> PlanUsage {
        self.note(limit);
        let [five_hour, seven_day, one_model] = self.current(now);
        PlanUsage {
            five_hour_pct: five_hour.and_then(|window| window.pct),
            seven_day_pct: seven_day.and_then(|window| window.pct),
            resets_at: [five_hour, seven_day]
                .into_iter()
                .filter_map(|window| window?.resets_at)
                .min(),
            on_credits: [five_hour, seven_day, one_model]
                .into_iter()
                .flatten()
                .any(|window| window.on_credits),
        }
    }

    /// Takes in one event.
    pub(super) const fn note(&mut self, limit: RateLimit) {
        match limit.window {
            PlanWindow::FiveHour => self.five_hour = Some(limit),
            PlanWindow::SevenDay => self.seven_day = Some(limit),
            PlanWindow::OneModel => self.one_model = Some(limit),
        }
    }

    /// The limit that refuses calls at `now`, if one does. None passes before the last of the
    /// windows that refuse it resets, so the time is that one's, and there is none when any of them
    /// came without its own.
    pub(super) fn used_up(&self, now: WallTime) -> Option<ServiceProblem> {
        self.current(now)
            .into_iter()
            .flatten()
            .filter(|window| window.rejected && !window.on_credits)
            .map(|window| (window.window == PlanWindow::OneModel, window.resets_at))
            .reduce(|(one_model, last), (also, resets_at)| {
                (one_model && also, last.zip(resets_at).map(|(last, next)| last.max(next)))
            })
            .map(|(model_only, resets_at)| ServiceProblem::LimitReached { model_only, resets_at })
    }

    /// Each window as it stands at `now`: none once it has started again.
    fn current(&self, now: WallTime) -> [Option<RateLimit>; 3] {
        [self.five_hour, self.seven_day, self.one_model].map(|window| {
            window.filter(|window| window.resets_at.is_none_or(|resets_at| resets_at > now))
        })
    }
}

/// A `rate_limit_event`: `rate_limit_info` with `status`, `rateLimitType`, `utilization` (a
/// fraction), `resetsAt` (Unix seconds), `overageStatus` and `isUsingOverage`, as the Agent SDK has
/// them (`SDKRateLimitInfo`, 0.3.358). Any other window is [`Line::Unknown`].
pub(super) fn rate_limit(value: &Value) -> Result<Line, &'static str> {
    let info = value.get("rate_limit_info").ok_or("a rate_limit_event without rate_limit_info")?;
    let window = match str_at(info, "rateLimitType") {
        "five_hour" => PlanWindow::FiveHour,
        "seven_day" => PlanWindow::SevenDay,
        "seven_day_opus" | "seven_day_sonnet" => PlanWindow::OneModel,
        other => {
            let kind = format!("rate_limit_event/{}", cut(other, MAX_KIND_BYTES));
            return Ok(Line::Unknown { kind });
        }
    };
    let rejected = str_at(info, "status") == "rejected";
    let pct = info
        .get("utilization")
        .and_then(Value::as_f64)
        .and_then(percent)
        .or_else(|| rejected.then_some(100));
    let resets_at = info
        .get("resetsAt")
        .and_then(Value::as_i64)
        .and_then(|seconds| seconds.checked_mul(1_000_000))
        .map(WallTime);
    let allowed = matches!(str_at(info, "overageStatus"), "allowed" | "allowed_warning");
    let in_use = info.get("isUsingOverage").and_then(Value::as_bool).unwrap_or(false);
    let on_credits = in_use || (rejected && allowed);
    Ok(Line::RateLimit(RateLimit { window, pct, resets_at, rejected, on_credits }))
}

/// A fraction of the plan as a whole percent, rounded half up and held to 0 to 100.
fn percent(fraction: f64) -> Option<u8> {
    if !fraction.is_finite() {
        return None;
    }
    let pct = fraction * 100.0;
    Some((0..=100_u8).find(|&whole| f64::from(whole) + 0.5 > pct).unwrap_or(100))
}

#[cfg(test)]
mod tests {
    use eileen_contracts::harness::{BrainSlot, ServiceProblem};
    use eileen_contracts::ids::{TurnId, WallTime};
    use eileen_contracts::jobs::PlanUsage;
    use eileen_trace::Redactor;
    use serde_json::{Value, json};

    use super::{MAX_KIND_BYTES, PlanWindow, PlanWindows, RateLimit};
    use crate::stream::{BrainAt, Line, brain_events, parse, worker_events};

    const fn at(seconds: i64) -> WallTime {
        WallTime(seconds * 1_000_000)
    }

    /// A window that still takes calls.
    fn open(window: PlanWindow, pct: u8, resets_at: i64) -> RateLimit {
        let (pct, resets_at) = (Some(pct), Some(at(resets_at)));
        RateLimit { window, pct, resets_at, rejected: false, on_credits: false }
    }

    fn read(info: &Value) -> Line {
        let event = json!({ "type": "rate_limit_event", "rate_limit_info": info, "uuid": "u",
                            "session_id": "s" });
        parse(event.to_string().as_bytes(), &Redactor::new())
    }

    #[test]
    fn rate_limit_events_become_one_window_each() {
        let five = open(PlanWindow::FiveHour, 83, 1_761_055_200);
        let seven = open(PlanWindow::SevenDay, 40, 1_761_400_000);
        let full = RateLimit { pct: Some(100), rejected: true, ..five };
        for (info, limit) in [
            (json!({ "status": "allowed_warning", "utilization": 0.83 }), five),
            (
                json!({ "status": "allowed", "rateLimitType": "seven_day", "utilization": 0.4,
                     "resetsAt": 1_761_400_000 }),
                seven,
            ),
            (
                json!({ "rateLimitType": "seven_day_opus", "utilization": 0.83 }),
                RateLimit { window: PlanWindow::OneModel, ..five },
            ),
            (
                json!({ "rateLimitType": "seven_day_sonnet", "utilization": 0.83 }),
                RateLimit { window: PlanWindow::OneModel, ..five },
            ),
            (json!({ "status": "rejected" }), full),
            (
                json!({ "status": "rejected", "resetsAt": null }),
                RateLimit { resets_at: None, ..full },
            ),
            (
                json!({ "status": "rejected", "overageStatus": "rejected", "isUsingOverage": false }),
                full,
            ),
            (
                json!({ "status": "rejected", "overageStatus": "allowed" }),
                RateLimit { on_credits: true, ..full },
            ),
            (
                json!({ "status": "rejected", "overageStatus": "allowed_warning" }),
                RateLimit { on_credits: true, ..full },
            ),
            (json!({ "status": "allowed", "utilization": 0.83, "overageStatus": "allowed" }), five),
            (
                json!({ "status": "allowed", "utilization": 0.83, "isUsingOverage": true }),
                RateLimit { on_credits: true, ..five },
            ),
        ] {
            let mut whole = json!({ "resetsAt": 1_761_055_200, "rateLimitType": "five_hour" });
            whole.as_object_mut().unwrap().extend(info.as_object().unwrap().clone());
            assert_eq!(read(&whole), Line::RateLimit(limit), "{info}");
        }
        for window in ["overage", "seven_day_overage_included", ""] {
            let other = read(&json!({ "status": "allowed_warning", "resetsAt": 1_761_055_200,
                                      "rateLimitType": window, "utilization": 0.95 }));
            let kind = format!("rate_limit_event/{window}");
            assert_eq!(other, Line::Unknown { kind }, "{window:?} is no window of the plan");
        }
        let long = read(&json!({ "status": "allowed", "rateLimitType": "w".repeat(500) }));
        let Line::Unknown { kind } = long else { panic!("an unknown window") };
        assert_eq!(kind.len(), "rate_limit_event/".len() + MAX_KIND_BYTES, "its name is cut");
        assert_eq!(worker_events(Line::RateLimit(five)), [], "it goes through `PlanWindows` first");
        let turn = Some(TurnId::from_parts(1, 1));
        let brain = BrainAt { which: BrainSlot::Primary, instance: 3, turn };
        assert_eq!(brain_events(Line::RateLimit(five), brain), [], "and so does the brain's");
    }

    #[test]
    fn plan_windows_keep_each_window_and_the_nearer_reset() {
        let five = open(PlanWindow::FiveHour, 83, 5_000);
        let seven = open(PlanWindow::SevenDay, 40, 9_000);
        let mut plan = PlanWindows::default();
        let usage = |five_hour_pct, seven_day_pct, resets_at| PlanUsage {
            five_hour_pct,
            seven_day_pct,
            resets_at: Some(at(resets_at)),
            on_credits: false,
        };
        assert_eq!(plan.update(five, at(1_000)), usage(Some(83), None, 5_000), "one window");
        assert_eq!(
            plan.update(seven, at(1_000)),
            usage(Some(83), Some(40), 5_000),
            "a seven-day event keeps the five-hour figure and the nearer reset"
        );
        let soon = RateLimit { resets_at: Some(at(2_000)), ..seven };
        assert_eq!(
            plan.update(soon, at(1_000)),
            usage(Some(83), Some(40), 2_000),
            "the nearer one"
        );
        assert_eq!(
            plan.update(seven, at(5_000)),
            usage(None, Some(40), 9_000),
            "a window past its reset has started again"
        );
        let paid = RateLimit { on_credits: true, ..open(PlanWindow::OneModel, 100, 7_000) };
        let on_credits = PlanUsage { on_credits: true, ..usage(None, Some(40), 9_000) };
        assert_eq!(plan.update(paid, at(6_000)), on_credits, "for one model's calls, too");
        assert_eq!(plan.update(seven, at(7_000)), usage(None, Some(40), 9_000), "until its reset");
    }

    #[test]
    fn calls_are_refused_until_the_last_window_that_refuses_them_resets() {
        let full = |window, resets_at| RateLimit { rejected: true, ..open(window, 100, resets_at) };
        let five = |resets_at| full(PlanWindow::FiveHour, resets_at);
        let seven = |resets_at| full(PlanWindow::SevenDay, resets_at);
        let one = |resets_at| full(PlanWindow::OneModel, resets_at);
        let limit = |model_only, resets_at: Option<i64>| {
            Some(ServiceProblem::LimitReached { model_only, resets_at: resets_at.map(at) })
        };
        for (events, problem) in [
            (vec![], None),
            (vec![open(PlanWindow::FiveHour, 100, 20)], None),
            (vec![five(20)], limit(false, Some(20))),
            (vec![five(20), seven(30)], limit(false, Some(30))),
            (vec![five(30), seven(20)], limit(false, Some(30))),
            (vec![five(20), open(PlanWindow::SevenDay, 90, 30)], limit(false, Some(20))),
            (vec![one(20)], limit(true, Some(20))),
            (vec![five(20), one(30)], limit(false, Some(30))),
            (vec![RateLimit { resets_at: None, ..five(0) }, seven(30)], limit(false, None)),
            (vec![five(20), RateLimit { resets_at: None, ..seven(0) }], limit(false, None)),
            // The one window has started again.
            (vec![five(10)], None),
            (vec![five(10), one(20)], limit(true, Some(20))),
            // Credits pay for what the one window refuses.
            (vec![RateLimit { on_credits: true, ..five(20) }], None),
            (vec![RateLimit { on_credits: true, ..five(20) }, one(30)], limit(true, Some(30))),
            // Only a window's newest event counts.
            (vec![five(20), open(PlanWindow::FiveHour, 3, 40)], None),
        ] {
            let mut plan = PlanWindows::default();
            for event in &events {
                plan.note(*event);
            }
            assert_eq!(plan.used_up(at(10)), problem, "{events:?}");
        }
    }
}
