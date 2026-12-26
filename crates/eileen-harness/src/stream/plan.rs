//! The plan's windows, each as the last `rate_limit_event` about it says: how much of it is used,
//! when it resets, and whether calls are refused for it or paid with usage credits (BUILD.md
//! sections 2.3 and 3.3.8).

use std::sync::{Arc, Mutex, PoisonError};

use eileen_contracts::harness::ServiceProblem;
use eileen_contracts::ids::WallTime;
use eileen_contracts::jobs::{PaidCredits, PlanUsage};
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
    /// `overage`, or any other that says that credits pay: the credits themselves, and no window of
    /// the plan.
    Credits,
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

impl RateLimit {
    /// Whether it still holds at `now`, as far as anyone knows.
    fn has_not_reset(&self, now: WallTime) -> bool {
        self.resets_at.is_none_or(|resets_at| resets_at > now)
    }
}

/// The plan's windows as the rate-limit events last reported them. Each event reports one
/// window, and the contract's [`PlanUsage`] holds both with the nearer reset, so every session's
/// events go into one of these ([`Plan`]). A session keeps one of its own too, which says why its
/// calls are refused.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlanWindows {
    five_hour: Option<RateLimit>,
    seven_day: Option<RateLimit>,
    one_model: Option<RateLimit>,
    credits: Option<RateLimit>,
}

impl PlanWindows {
    /// Takes in one event and gives the plan's usage at `now`: each window's last percent and
    /// the nearer of their resets. A window whose reset is not after `now` has started again,
    /// so its old percent and reset are left out until an event reports it again.
    pub fn update(&mut self, limit: RateLimit, now: WallTime) -> PlanUsage {
        self.note(limit);
        self.usage(limit.window, now)
    }

    /// The plan's usage at `now` after an event about the window `told`.
    fn usage(&self, told: PlanWindow, now: WallTime) -> PlanUsage {
        let [five_hour, seven_day, _] = self.current(now);
        PlanUsage {
            five_hour_pct: five_hour.and_then(|window| window.pct),
            seven_day_pct: seven_day.and_then(|window| window.pct),
            resets_at: [five_hour, seven_day]
                .into_iter()
                .filter_map(|window| window?.resets_at)
                .min(),
            on_credits: self.on_credits(told, now),
        }
    }

    /// The limit that credits stand in for at `now`. The contract has room for one, so an event
    /// about a window that counts one model alone tells of that one, and any other of the plan's:
    /// each has its own reset, and what uses another model waits for the plan's alone.
    fn on_credits(&self, told: PlanWindow, now: WallTime) -> Option<PaidCredits> {
        let one_model_first = told == PlanWindow::OneModel;
        [one_model_first, !one_model_first]
            .into_iter()
            .find_map(|model_only| {
                self.last_reset(now, |window| {
                    window.on_credits && (window.window == PlanWindow::OneModel) == model_only
                })
            })
            .or_else(|| {
                // Which limit they stand in for is not known then, nor when that one resets.
                let credits = self.credits.filter(|credits| credits.has_not_reset(now));
                credits.filter(|credits| credits.on_credits).map(|_| (false, None))
            })
            .map(|(model_only, resets_at)| PaidCredits { model_only, resets_at })
    }

    /// Takes in one event. One without a percentage leaves the one that was known of the window,
    /// since use only grows until the reset, unless calls were refused then and are not any more.
    ///
    /// An event of the credits themselves names no limit, and so no reset. It holds until any event
    /// says that they do not pay.
    pub(super) fn note(&mut self, mut limit: RateLimit) {
        if !limit.on_credits {
            self.credits = None;
        }
        let window = match limit.window {
            PlanWindow::FiveHour => &mut self.five_hour,
            PlanWindow::SevenDay => &mut self.seven_day,
            PlanWindow::OneModel => &mut self.one_model,
            PlanWindow::Credits => &mut self.credits,
        };
        let known = window
            .filter(|old| old.resets_at == limit.resets_at && (limit.rejected || !old.rejected));
        limit.pct = limit.pct.or_else(|| known?.pct);
        *window = Some(limit);
    }

    /// A call got through, so no window refuses this session's calls any more. The CLI does not say
    /// so of a window that counts one model alone, after it went on with another model.
    pub(super) fn got_through(&mut self) {
        let windows = [&mut self.five_hour, &mut self.seven_day, &mut self.one_model];
        for window in windows.into_iter().flatten() {
            window.rejected = false;
        }
    }

    /// The limit that refuses calls at `now`, if one does.
    pub(super) fn used_up(&self, now: WallTime) -> Option<ServiceProblem> {
        self.last_reset(now, |window| window.rejected && !window.on_credits)
            .map(|(model_only, resets_at)| ServiceProblem::LimitReached { model_only, resets_at })
    }

    /// What holds until every window that `holds` for at `now` has reset: whether they all count
    /// one model alone, and when the last of them resets, which nobody knows when any of them came
    /// without its time.
    fn last_reset(
        &self,
        now: WallTime,
        holds: impl Fn(&RateLimit) -> bool,
    ) -> Option<(bool, Option<WallTime>)> {
        self.current(now)
            .into_iter()
            .flatten()
            .filter(holds)
            .map(|window| (window.window == PlanWindow::OneModel, window.resets_at))
            .reduce(|(one_model, last), (also, resets_at)| {
                (one_model && also, last.zip(resets_at).map(|(last, next)| last.max(next)))
            })
    }

    /// Each window as it stands at `now`: none once it has started again.
    fn current(&self, now: WallTime) -> [Option<RateLimit>; 3] {
        [self.five_hour, self.seven_day, self.one_model]
            .map(|window| window.filter(|window| window.has_not_reset(now)))
    }
}

/// The windows of the account's plan, which its sessions share: each hears of one window at a time,
/// and only when something about that one is new to it. A clone is the same record.
#[derive(Debug, Clone, Default)]
pub struct Plan(Arc<Mutex<PlanWindows>>);

impl Plan {
    /// Takes in what a session heard of a window, and gives the plan's usage at `now` as it is for
    /// that session, whose `own` windows have the one that counts its model alone: another session
    /// can have another model.
    pub(super) fn update(&self, limit: RateLimit, own: &PlanWindows, now: WallTime) -> PlanUsage {
        // No writer can panic part way through a change.
        let mut windows = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if limit.window != PlanWindow::OneModel {
            windows.note(limit);
        }
        PlanWindows { one_model: own.one_model, ..*windows }.usage(limit.window, now)
    }
}

/// Two are the same when they are one record.
impl PartialEq for Plan {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Plan {}

/// A `rate_limit_event`: `rate_limit_info` with `status`, `rateLimitType`, `utilization` (a
/// fraction), `resetsAt` (Unix seconds), `overageStatus` and `isUsingOverage`, as the Agent SDK has
/// them (`SDKRateLimitInfo`, 0.3.358). Any other window is [`Line::Unknown`], unless credits pay for
/// the call: that is never left out.
pub(super) fn rate_limit(value: &Value) -> Result<Line, &'static str> {
    let info = value.get("rate_limit_info").ok_or("a rate_limit_event without rate_limit_info")?;
    let in_use = info.get("isUsingOverage").and_then(Value::as_bool).unwrap_or(false);
    let window = match str_at(info, "rateLimitType") {
        "five_hour" => PlanWindow::FiveHour,
        "seven_day" => PlanWindow::SevenDay,
        "seven_day_opus" | "seven_day_sonnet" => PlanWindow::OneModel,
        "overage" | "seven_day_overage_included" => PlanWindow::Credits,
        _ if in_use => PlanWindow::Credits,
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
    use eileen_contracts::jobs::{PaidCredits, PlanUsage};
    use eileen_trace::Redactor;
    use serde_json::{Value, json};

    use super::{MAX_KIND_BYTES, Plan, PlanWindow, PlanWindows, RateLimit};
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
        let of_credits = |window: &str, in_use| {
            read(&json!({ "status": "allowed_warning", "resetsAt": 1_761_055_200,
                          "rateLimitType": window, "utilization": 0.83, "isUsingOverage": in_use }))
        };
        let credits = RateLimit { window: PlanWindow::Credits, ..five };
        let in_use = RateLimit { on_credits: true, ..credits };
        for window in ["overage", "seven_day_overage_included"] {
            assert_eq!(of_credits(window, false), Line::RateLimit(credits), "{window}");
            assert_eq!(of_credits(window, true), Line::RateLimit(in_use), "{window}");
        }
        for window in ["", "monthly"] {
            let kind = format!("rate_limit_event/{window}");
            assert_eq!(of_credits(window, false), Line::Unknown { kind }, "no window of the plan");
            assert_eq!(of_credits(window, true), Line::RateLimit(in_use), "yet credits pay");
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
            on_credits: None,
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
        let paid_until = |model_only, resets_at| PlanUsage {
            on_credits: Some(PaidCredits { model_only, resets_at: Some(at(resets_at)) }),
            ..usage(None, Some(40), 9_000)
        };
        assert_eq!(plan.update(paid, at(6_000)), paid_until(true, 7_000), "one model's calls");
        let also_paid = RateLimit { on_credits: true, ..seven };
        assert_eq!(plan.update(also_paid, at(6_000)), paid_until(false, 9_000), "every model's");
        assert_eq!(plan.update(paid, at(6_000)), paid_until(true, 7_000), "each on its own");
        assert_eq!(plan.update(paid, at(7_000)), paid_until(false, 9_000), "the one has reset");
        assert_eq!(plan.update(seven, at(7_000)), usage(None, Some(40), 9_000), "none is paid for");
    }

    /// The whole plan's limit is over long before the one of a model, and other models have only
    /// the plan's.
    #[test]
    fn a_limit_of_one_model_is_told_apart_from_the_plans() {
        let paid =
            |window, resets_at| RateLimit { on_credits: true, ..open(window, 100, resets_at) };
        let (session, week) = (paid(PlanWindow::FiveHour, 20), paid(PlanWindow::SevenDay, 50));
        let one = paid(PlanWindow::OneModel, 90);
        let nothing = open(PlanWindow::SevenDay, 40, 50);
        for (events, now, model_only, resets_at) in [
            (vec![session, one], 10, true, 90),
            (vec![one, session], 10, false, 20),
            (vec![one, session, nothing], 10, false, 20),
            (vec![one, session, nothing], 20, true, 90),
            // Both windows of the plan have to reset before nothing costs extra.
            (vec![session, week], 10, false, 50),
            (vec![week, one, session], 10, false, 50),
        ] {
            let mut plan = PlanWindows::default();
            let told = events.iter().map(|event| plan.update(*event, at(now)).on_credits).last();
            let expected = PaidCredits { model_only, resets_at: Some(at(resets_at)) };
            assert_eq!(told, Some(Some(expected)), "{events:?} at {now}");
        }
    }

    /// A new session's first event need not have it, and use only grows until the reset.
    #[test]
    fn an_event_without_a_percentage_leaves_the_one_that_was_known() {
        let known = open(PlanWindow::FiveHour, 83, 5_000);
        let unknown = RateLimit { pct: None, ..known };
        let full = RateLimit { pct: Some(100), rejected: true, ..known };
        for (before, event, pct) in [
            (known, unknown, Some(83)),
            (known, RateLimit { resets_at: Some(at(9_000)), ..unknown }, None),
            // The user moved to a bigger plan.
            (full, unknown, None),
        ] {
            let mut plan = PlanWindows::default();
            plan.note(before);
            assert_eq!(plan.update(event, at(1_000)).five_hour_pct, pct, "{before:?}, {event:?}");
        }
    }

    /// The reset of the credits themselves is not the one of the limit that they stand in for.
    #[test]
    fn an_event_about_the_credits_says_that_they_pay_and_not_until_when() {
        let credits = open(PlanWindow::Credits, 50, 9_000);
        let in_use = RateLimit { on_credits: true, ..credits };
        let refused = RateLimit { rejected: true, ..credits };
        let mut plan = PlanWindows::default();
        let paid = |resets_at| Some(PaidCredits { model_only: false, resets_at });
        let only = PlanUsage { on_credits: paid(None), ..PlanUsage::default() };
        assert_eq!(plan.update(in_use, at(1_000)), only);
        let session = RateLimit { on_credits: true, ..open(PlanWindow::FiveHour, 100, 5_000) };
        assert_eq!(plan.update(session, at(1_000)).on_credits, paid(Some(at(5_000))));
        assert_eq!(plan.update(in_use, at(5_000)).on_credits, paid(None), "that one has reset");
        assert_eq!(plan.update(credits, at(5_000)).on_credits, None, "not in use");
        // Any other event that says so ends it too: nobody knows which limit it was, nor its reset.
        plan.note(in_use);
        let next = open(PlanWindow::FiveHour, 1, 23_000);
        assert_eq!(plan.update(next, at(5_001)).on_credits, None, "the plan's calls again");
        plan.note(refused);
        assert_eq!(plan.used_up(at(5_000)), None, "the credits are no limit of the plan");
    }

    #[test]
    fn sessions_share_the_plans_windows_and_not_the_one_of_their_model() {
        let account = Plan::default();
        let workers = account.clone();
        let (mut brain, worker) = (PlanWindows::default(), PlanWindows::default());
        let paid =
            |window, resets_at| RateLimit { on_credits: true, ..open(window, 100, resets_at) };
        let hears = |account: &Plan, own: &PlanWindows, limit| {
            let usage = account.update(limit, own, at(1_000));
            (usage.five_hour_pct, usage.seven_day_pct, usage.on_credits)
        };
        let until = |model_only, resets_at| {
            Some(PaidCredits { model_only, resets_at: Some(at(resets_at)) })
        };
        let opus = paid(PlanWindow::OneModel, 7_000);
        brain.note(opus);
        assert_eq!(hears(&account, &brain, opus), (None, None, until(true, 7_000)));
        let week = open(PlanWindow::SevenDay, 40, 9_000);
        assert_eq!(hears(&workers, &worker, week), (None, Some(40), None), "another model");
        let session = paid(PlanWindow::FiveHour, 5_000);
        let both = (Some(100), Some(40), until(false, 5_000));
        assert_eq!(hears(&workers, &worker, session), both);
        assert_eq!(hears(&account, &worker, week), both, "nothing new about the other window");
        assert_eq!(hears(&Plan::default(), &worker, week), (None, Some(40), None), "an account's");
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
