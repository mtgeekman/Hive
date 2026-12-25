//! The user's own usage limits (7b.51, the spec's decision of 2026-12-23): for each engine a share
//! of its 5-hour and of its weekly limit at which working sessions are told to wind down and no
//! agent starts on that engine, until the window starts again. A session is held to the limits its
//! model draws on (the user, 2026-12-24): Claude's Fable week counts for a session on Fable, an
//! Antigravity group's windows for one on that group's models.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::engine::{CodexWindow, UsageWindow};
use crate::usage_limits::{FIVE_HOURS, LimitsOf, Readings, WEEK, span};

/// The shares a limit may be set to, in percent.
pub const SHARES: std::ops::RangeInclusive<u32> = 1..=100;

/// The user's limits on one of an engine's windows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WindowLimit {
    /// The share used, in percent, at which working sessions wind down; `None` is off.
    #[serde(default)]
    pub wind_down: Option<u32>,
}

/// The user's limits on one engine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct EngineLimit {
    #[serde(default)]
    pub five_hour: WindowLimit,
    #[serde(default)]
    pub week: WindowLimit,
}

/// The user's limits on every engine; all off until set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UsageLimits {
    #[serde(default)]
    pub claude: EngineLimit,
    #[serde(default)]
    pub codex: EngineLimit,
    #[serde(default)]
    pub antigravity: EngineLimit,
}

impl UsageLimits {
    pub fn of(&self, engine: LimitsOf) -> EngineLimit {
        match engine {
            LimitsOf::Claude => self.claude,
            LimitsOf::Codex => self.codex,
            LimitsOf::Antigravity => self.antigravity,
        }
    }

    /// Whether any limit is set on `engine`.
    pub fn on(&self, engine: LimitsOf) -> bool {
        self.of(engine) != EngineLimit::default()
    }

    /// Why these cannot be kept, if they cannot.
    pub fn problem(&self) -> Option<String> {
        [self.claude, self.codex, self.antigravity]
            .iter()
            .flat_map(|e| [e.five_hour, e.week])
            .filter_map(|w| w.wind_down)
            .find(|share| !SHARES.contains(share))
            .map(|share| format!("{share}% is not a share of a usage limit"))
    }
}

/// Which of an engine's windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Span {
    FiveHour,
    Week,
}

/// One window a session draws on, as last read.
struct Drawn {
    /// Its name in a sentence: "5-hour limit".
    name: String,
    span: Span,
    window: UsageWindow,
    seen_ms: u64,
}

impl Drawn {
    /// Whether the reading still speaks for the window running now.
    fn stands(&self, now_ms: u64) -> bool {
        match self.window.resets_at {
            Some(at) => at.saturating_mul(1000) > now_ms,
            // No reset time: for the window's own length from the reading.
            None => {
                let minutes = match self.span {
                    Span::FiveHour => FIVE_HOURS,
                    Span::Week => WEEK,
                };
                now_ms.saturating_sub(self.seen_ms) < minutes * 60_000
            }
        }
    }
}

/// A limit of the user's that is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reached {
    name: String,
    /// The share used, in percent.
    used: u32,
    /// The share the user set.
    at: u32,
    /// In seconds since the epoch.
    resets_at: Option<u64>,
}

/// Whether an Antigravity group (agy's name for it, "Gemini Models", "Claude and GPT models")
/// holds `model`. A model of no known family is held to every group.
fn in_group(group: &str, model: Option<&str>) -> bool {
    let (group, model) = (group.to_lowercase(), model.unwrap_or("").to_lowercase());
    let families = ["gemini", "claude", "gpt"];
    match families.iter().find(|f| model.contains(**f)) {
        Some(family) => group.contains(family),
        None => true,
    }
}

/// The windows a session on `model` draws on, as last read.
fn drawn(readings: &Readings, of: LimitsOf, model: Option<&str>) -> Vec<Drawn> {
    let mut out = Vec::new();
    let mut add = |name: &str, span, window: Option<UsageWindow>, seen_ms| {
        if let Some(window) = window {
            out.push(Drawn {
                name: name.to_owned(),
                span,
                window,
                seen_ms,
            });
        }
    };
    let by_length = |windows: &[CodexWindow], minutes| {
        windows
            .iter()
            .find(|w| w.minutes == Some(minutes))
            .map(|w| UsageWindow {
                used: w.used,
                resets_at: w.resets_at,
            })
    };
    match of {
        LimitsOf::Claude => {
            if let Some(u) = &readings.claude {
                add("5-hour limit", Span::FiveHour, u.five_hour, u.seen_ms);
                add("weekly limit", Span::Week, u.seven_day, u.seen_ms);
                if model.is_some_and(|m| m.to_lowercase().contains("fable")) {
                    let seen = u.fable_seen_ms.unwrap_or(u.seen_ms);
                    add("weekly limit on Fable", Span::Week, u.fable, seen);
                }
            }
        }
        LimitsOf::Codex => {
            if let Some(u) = &readings.codex {
                let windows: Vec<_> = [u.primary, u.secondary].into_iter().flatten().collect();
                let five = by_length(&windows, FIVE_HOURS);
                add("5-hour limit", Span::FiveHour, five, u.seen_ms);
                add(
                    "weekly limit",
                    Span::Week,
                    by_length(&windows, WEEK),
                    u.seen_ms,
                );
            }
        }
        LimitsOf::Antigravity => {
            if let Some(u) = &readings.agy {
                for g in u.groups.iter().filter(|g| in_group(&g.name, model)) {
                    let five = by_length(&g.windows, FIVE_HOURS);
                    let week = by_length(&g.windows, WEEK);
                    let name = format!("5-hour limit on {}", g.name);
                    add(&name, Span::FiveHour, five, u.seen_ms);
                    let name = format!("weekly limit on {}", g.name);
                    add(&name, Span::Week, week, u.seen_ms);
                }
            }
        }
    }
    out
}

/// The user's wind-down limits a session on `model` has reached at `now_ms`.
pub fn reached(
    limits: &UsageLimits,
    readings: &Readings,
    of: LimitsOf,
    model: Option<&str>,
    now_ms: u64,
) -> Vec<Reached> {
    let limit = limits.of(of);
    drawn(readings, of, model)
        .into_iter()
        .filter(|d| d.stands(now_ms))
        .filter_map(|d| {
            let at = match d.span {
                Span::FiveHour => limit.five_hour.wind_down,
                Span::Week => limit.week.wind_down,
            }?;
            // As the top bar rounds it, so a limit is reached when the bar says so.
            let used = (d.window.used * 100.0).round() as u32;
            (used >= at).then_some(Reached {
                name: d.name,
                used,
                at,
                resets_at: d.window.resets_at,
            })
        })
        .collect()
}

/// The limits a session was told of, so each is told once a window. One told is forgotten once its
/// window has started again or a reading puts it under the limit; a reading that leaves the window
/// out says nothing of it.
#[derive(Debug, Clone, Default)]
pub struct Told(Vec<Reached>);

impl Told {
    /// Those of `reached` not told yet, which are told from now on.
    pub fn fresh(
        &mut self,
        reached: Vec<Reached>,
        readings: &Readings,
        of: LimitsOf,
        model: Option<&str>,
        now_ms: u64,
    ) -> Vec<Reached> {
        self.forget(&reached, readings, of, model, now_ms);
        let fresh: Vec<Reached> = reached
            .into_iter()
            .filter(|r| !self.0.iter().any(|t| t.name == r.name && t.at == r.at))
            .collect();
        self.0.extend(fresh.iter().cloned());
        fresh
    }

    /// Forgets what no longer holds, with `reached` as it stands.
    pub fn forget(
        &mut self,
        reached: &[Reached],
        readings: &Readings,
        of: LimitsOf,
        model: Option<&str>,
        now_ms: u64,
    ) {
        if self.0.is_empty() {
            return;
        }
        let read = drawn(readings, of, model);
        self.0.retain(|t| {
            if read.iter().any(|d| d.name == t.name) {
                reached.iter().any(|r| r.name == t.name)
            } else {
                t.resets_at
                    .is_none_or(|at| at.saturating_mul(1000) > now_ms)
            }
        });
    }
}

/// The limits in a sentence each.
fn said(of: LimitsOf, reached: &[Reached], now_ms: u64) -> String {
    let lines: Vec<String> = reached
        .iter()
        .map(|r| {
            let resets = r.resets_at.map_or(String::new(), |at| {
                format!(" It resets in {}.", span(at.saturating_sub(now_ms / 1000)))
            });
            format!(
                "{}'s {} is {}% used; the user set work to wind down at {}%.{resets}",
                of.name(),
                r.name,
                r.used,
                r.at
            )
        })
        .collect();
    lines.join(" ")
}

/// The message a working session is told to wind down with.
pub fn told_text(of: LimitsOf, reached: &[Reached], now_ms: u64) -> String {
    format!(
        "[From Hive, not the user: a usage limit the user set is reached.]\n\n{} Finish the step \
         you are on, save what is done (commit it where this project's rules allow), write down \
         where things stand and what is next, then stop. Start nothing new, agents included. If \
         the user writes after this message, what they ask comes first.",
        said(of, reached, now_ms)
    )
}

/// Why no agent starts on `of`.
pub fn refused_text(of: LimitsOf, reached: &[Reached], now_ms: u64) -> String {
    format!(
        "No agent was started. {} None starts on it before that; tell the user, who can change the \
         limit in Hive's Settings, Usage.",
        said(of, reached, now_ms)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agy_usage::{AgyUsage, AgyUsageGroup};
    use crate::engine::{CodexUsage, PlanUsage};

    const NOW: u64 = 1_800_000_000_000;
    const HOUR: u64 = 3600;

    fn at(used: f64, in_hours: u64) -> Option<UsageWindow> {
        Some(UsageWindow {
            used,
            resets_at: Some(NOW / 1000 + in_hours * HOUR),
        })
    }

    fn limit(five: Option<u32>, week: Option<u32>) -> EngineLimit {
        EngineLimit {
            five_hour: WindowLimit { wind_down: five },
            week: WindowLimit { wind_down: week },
        }
    }

    fn claude(week: f64, fable: f64) -> Readings {
        Readings {
            claude: Some(PlanUsage {
                seven_day: at(week, 30),
                fable: at(fable, 30),
                seen_ms: NOW,
                ..PlanUsage::default()
            }),
            ..Readings::default()
        }
    }

    fn names(reached: &[Reached]) -> Vec<&str> {
        reached.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn fables_week_counts_only_for_a_session_on_fable() {
        let limits = UsageLimits {
            claude: limit(None, Some(80)),
            ..UsageLimits::default()
        };
        let hit = |readings: &Readings, model| {
            let r = reached(&limits, readings, LimitsOf::Claude, model, NOW);
            names(&r).join(", ")
        };
        let readings = claude(0.5, 0.8);
        assert_eq!(
            hit(&readings, Some("claude-fable-5-2")),
            "weekly limit on Fable"
        );
        assert_eq!(hit(&readings, Some("claude-opus-5-6")), "");
        assert_eq!(hit(&readings, None), "");
        // The whole week's counts for every session, Fable's among them.
        let readings = claude(0.8, 0.1);
        assert_eq!(hit(&readings, Some("claude-opus-5-6")), "weekly limit");
        assert_eq!(hit(&readings, Some("claude-fable-5-2")), "weekly limit");
        assert_eq!(hit(&claude(0.79, 0.1), Some("claude-opus-5-6")), "");
        // Another engine's session has nothing to do with it.
        assert!(reached(&limits, &readings, LimitsOf::Codex, None, NOW).is_empty());
    }

    #[test]
    fn an_antigravity_groups_windows_count_for_its_own_models() {
        let group = |name: &str, used| AgyUsageGroup {
            name: name.into(),
            windows: vec![CodexWindow {
                used,
                minutes: Some(FIVE_HOURS),
                resets_at: Some(NOW / 1000 + HOUR),
            }],
        };
        let readings = Readings {
            agy: Some(AgyUsage {
                groups: vec![
                    group("Gemini Models", 0.9),
                    group("Claude and GPT models", 0.2),
                ],
                seen_ms: NOW,
            }),
            ..Readings::default()
        };
        let limits = UsageLimits {
            antigravity: limit(Some(75), None),
            ..UsageLimits::default()
        };
        let hit = |model| reached(&limits, &readings, LimitsOf::Antigravity, model, NOW).len();
        assert_eq!(hit(Some("gemini-4-neon")), 1);
        assert_eq!(hit(Some("claude-opus-5-6")), 0);
        assert_eq!(hit(Some("gpt-6")), 0);
        // Not known: held to every group.
        assert_eq!(hit(None), 1);
        assert_eq!(hit(Some("")), 1);
    }

    #[test]
    fn a_window_that_started_again_or_is_not_reported_reaches_nothing() {
        let limits = UsageLimits {
            codex: limit(Some(50), Some(50)),
            ..UsageLimits::default()
        };
        let codex = |minutes, resets_at, seen_ms| Readings {
            codex: Some(CodexUsage {
                primary: Some(CodexWindow {
                    used: 0.9,
                    minutes,
                    resets_at,
                }),
                seen_ms,
                ..CodexUsage::default()
            }),
            ..Readings::default()
        };
        let hit = |r: &Readings| reached(&limits, r, LimitsOf::Codex, None, NOW).len();
        let (next, past) = (Some(NOW / 1000 + 1), Some(NOW / 1000));
        assert_eq!(hit(&codex(Some(WEEK), next, NOW)), 1);
        assert_eq!(hit(&codex(Some(WEEK), past, NOW)), 0);
        // With no reset time, a reading stands for the window's own length.
        assert_eq!(
            hit(&codex(Some(FIVE_HOURS), None, NOW - 4 * HOUR * 1000)),
            1
        );
        assert_eq!(
            hit(&codex(Some(FIVE_HOURS), None, NOW - 5 * HOUR * 1000)),
            0
        );
        // A free plan's 30 days are neither window.
        assert_eq!(hit(&codex(Some(43_200), next, NOW)), 0);
        assert_eq!(hit(&Readings::default()), 0);
    }

    #[test]
    fn a_limit_is_told_once_a_window_and_again_when_the_user_moves_it() {
        let mut told = Told::default();
        let mut limits = UsageLimits {
            claude: limit(None, Some(80)),
            ..UsageLimits::default()
        };
        let mut fresh = |limits: &UsageLimits, readings: &Readings, now: u64| {
            let r = reached(limits, readings, LimitsOf::Claude, None, now);
            told.fresh(r, readings, LimitsOf::Claude, None, now).len()
        };
        assert_eq!(fresh(&limits, &claude(0.81, 0.0), NOW), 1);
        assert_eq!(fresh(&limits, &claude(0.85, 0.0), NOW), 0);
        // A reading without the window says nothing of it.
        assert_eq!(fresh(&limits, &Readings::default(), NOW), 0);
        assert_eq!(fresh(&limits, &claude(0.85, 0.0), NOW), 0);
        limits.claude.week.wind_down = Some(84);
        assert_eq!(fresh(&limits, &claude(0.85, 0.0), NOW), 1);
        // The window starts again, and is used up again.
        let later = NOW + 31 * HOUR * 1000;
        assert_eq!(fresh(&limits, &claude(0.85, 0.0), later), 0);
        let mut next = claude(0.9, 0.0);
        next.claude.as_mut().unwrap().seven_day = at(0.9, 180);
        assert_eq!(fresh(&limits, &next, later), 1);
    }

    #[test]
    fn the_message_names_the_limit_and_when_it_resets() {
        let limits = UsageLimits {
            claude: limit(None, Some(80)),
            ..UsageLimits::default()
        };
        let r = reached(&limits, &claude(0.83, 0.0), LimitsOf::Claude, None, NOW);
        let text = told_text(LimitsOf::Claude, &r, NOW);
        assert!(
            text.contains(
                "Claude's weekly limit is 83% used; the user set work to wind down at 80%. It \
                 resets in 1 d 6 h."
            ),
            "{text}"
        );
        assert!(text.starts_with("[From Hive, not the user"), "{text}");
        let refused = refused_text(LimitsOf::Claude, &r, NOW);
        assert!(refused.starts_with("No agent was started."), "{refused}");
    }

    #[test]
    fn a_share_out_of_range_is_refused() {
        let with = |share| UsageLimits {
            codex: limit(None, Some(share)),
            ..UsageLimits::default()
        };
        assert_eq!(with(1).problem(), None);
        assert_eq!(with(100).problem(), None);
        assert!(with(0).problem().is_some());
        assert!(with(101).problem().is_some());
        assert!(!with(5).on(LimitsOf::Claude) && with(5).on(LimitsOf::Codex));
    }
}
