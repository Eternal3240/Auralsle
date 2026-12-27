//! BrimDeck `DeviceReadBook`：设备协议探测退避、错峰与用户离开抑制 (`GetLastInputInfo` >= 20s)。
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

pub(super) const PROBE_ROUNDS: usize = 3;
pub(super) const MISSES_BEFORE_RECHECK: usize = 20;
#[allow(dead_code)]
pub(super) const HARM_TO_STOP: usize = 2;
#[allow(dead_code)]
pub(super) const AGAIN_LIMIT: usize = 8;
pub(super) const AWAY_THRESHOLD: Duration = Duration::from_secs(20);
#[allow(dead_code)]
pub(super) const AGAIN_COOLDOWN: Duration = Duration::from_secs(30 * 60);
const RETRY_WAITS: [Duration; 2] = [Duration::from_secs(5 * 60), Duration::from_secs(30 * 60)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PlanKind {
    None,
    Kept,
    Recheck,
    Probe,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AskPlan {
    pub kind: PlanKind,
    pub ways: Vec<String>,
    pub kept: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct RunState {
    rounds: usize,
    next_at: Option<Instant>,
    misses: usize,
    rechecked: bool,
    last_failed_at: Option<Instant>,
    again_count: usize,
}

#[derive(Clone, Debug, Default)]
struct DeviceEntry {
    way: Option<String>,
    collection: Option<String>,
    bad: HashSet<String>,
    stopped: bool,
}

#[derive(Default)]
pub(super) struct ReadBook {
    entries: HashMap<String, DeviceEntry>,
    runs: HashMap<String, RunState>,
}

impl ReadBook {
    pub(super) fn plan(
        &mut self,
        device_hw: &str,
        collection_key: &str,
        ways: &[&str],
        now: Instant,
        kept_present: bool,
    ) -> AskPlan {
        let entry = self.entries.get(device_hw);
        if entry.is_some_and(|e| e.stopped) {
            return AskPlan {
                kind: PlanKind::None,
                ways: Vec::new(),
                kept: None,
            };
        }
        let usable: Vec<String> = ways
            .iter()
            .filter(|w| entry.is_none_or(|e| !e.bad.contains(**w)))
            .map(|w| (*w).to_owned())
            .collect();
        if usable.is_empty() {
            return AskPlan {
                kind: PlanKind::None,
                ways: Vec::new(),
                kept: None,
            };
        }
        let run_key = format!("{device_hw}|{collection_key}");
        let run = self.runs.entry(run_key).or_default();

        if let Some(kept_way) = entry.and_then(|e| e.way.as_ref()) {
            let same_coll = entry
                .and_then(|e| e.collection.as_deref())
                .is_some_and(|c| c.eq_ignore_ascii_case(collection_key));
            if kept_present {
                if !same_coll {
                    return AskPlan {
                        kind: PlanKind::None,
                        ways: Vec::new(),
                        kept: None,
                    };
                }
                if ways.contains(&kept_way.as_str()) {
                    if run.misses >= MISSES_BEFORE_RECHECK && !run.rechecked && usable.len() > 1 {
                        let mut reordered = vec![kept_way.clone()];
                        reordered.extend(usable.into_iter().filter(|w| w != kept_way));
                        return AskPlan {
                            kind: PlanKind::Recheck,
                            ways: reordered,
                            kept: Some(kept_way.clone()),
                        };
                    }
                    return AskPlan {
                        kind: PlanKind::Kept,
                        ways: vec![kept_way.clone()],
                        kept: Some(kept_way.clone()),
                    };
                }
            }
        }

        if run.rounds >= PROBE_ROUNDS || run.next_at.is_some_and(|t| now < t) {
            return AskPlan {
                kind: PlanKind::None,
                ways: Vec::new(),
                kept: None,
            };
        }

        AskPlan {
            kind: PlanKind::Probe,
            ways: usable,
            kept: None,
        }
    }

    pub(super) fn kept_collection(&self, device_hw: &str) -> Option<&str> {
        let e = self.entries.get(device_hw)?;
        e.way.as_ref()?;
        e.collection.as_deref()
    }

    pub(super) fn answered(&mut self, device_hw: &str, collection_key: &str, way: &str) {
        let run_key = format!("{device_hw}|{collection_key}");
        let run = self.runs.entry(run_key).or_default();
        run.misses = 0;
        run.rounds = 0;
        run.next_at = None;
        run.rechecked = false;
        run.again_count = 0;

        let entry = self.entries.entry(device_hw.to_owned()).or_default();
        entry.way = Some(way.to_owned());
        entry.collection = Some(collection_key.to_owned());
    }

    pub(super) fn silent(&mut self, device_hw: &str, collection_key: &str, kind: PlanKind, now: Instant) {
        let run_key = format!("{device_hw}|{collection_key}");
        let run = self.runs.entry(run_key).or_default();
        match kind {
            PlanKind::Kept => run.misses += 1,
            PlanKind::Recheck => {
                run.misses = 0;
                run.rechecked = true;
            }
            PlanKind::Probe => {
                run.rounds += 1;
                run.last_failed_at = Some(now);
                run.next_at = if run.rounds <= RETRY_WAITS.len() {
                    Some(now + RETRY_WAITS[run.rounds - 1])
                } else {
                    None
                };
            }
            PlanKind::None => {}
        }
    }

    pub(super) fn reset_all_backoff(&mut self, now: Instant) {
        let stopped_hws: HashSet<String> = self
            .entries
            .iter()
            .filter(|(_, e)| e.stopped)
            .map(|(hw, _)| hw.clone())
            .collect();
        for (run_key, run) in self.runs.iter_mut() {
            let hw = run_key.split('|').next().unwrap_or("");
            if stopped_hws.contains(hw) {
                continue;
            }
            run.rounds = 0;
            run.next_at = Some(now);
            run.again_count = 0;
        }
    }

    #[allow(dead_code)]
    pub(super) fn again(&mut self, now: Instant, woke: bool) {
        for run in self.runs.values_mut() {
            if run.rounds < PROBE_ROUNDS {
                continue;
            }
            if !woke {
                if run.again_count >= AGAIN_LIMIT {
                    continue;
                }
                if run.again_count > 0
                    && run
                        .last_failed_at
                        .is_some_and(|t| now.saturating_duration_since(t) < AGAIN_COOLDOWN)
                {
                    continue;
                }
                run.again_count += 1;
            }
            run.rounds = PROBE_ROUNDS - 1;
            run.next_at = Some(now);
        }
    }

    #[allow(dead_code)]
    pub(super) fn harmed(&mut self, device_hw: &str, way: &str) -> bool {
        let entry = self.entries.entry(device_hw.to_owned()).or_default();
        entry.bad.insert(way.to_owned());
        if entry.way.as_deref() == Some(way) {
            entry.way = None;
            entry.collection = None;
        }
        if entry.bad.len() >= HARM_TO_STOP {
            entry.stopped = true;
        }
        entry.stopped
    }
}

#[cfg(windows)]
pub(super) fn user_away() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    unsafe {
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut info).as_bool() {
            let tick = windows::Win32::System::SystemInformation::GetTickCount();
            let idle_ms = tick.wrapping_sub(info.dwTime);
            return idle_ms >= AWAY_THRESHOLD.as_millis() as u32;
        }
    }
    false
}

#[cfg(not(windows))]
pub(super) fn user_away() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_book_probes_backs_off_remembers_and_rechecks() {
        let mut book = ReadBook::default();
        let now = Instant::now();
        let p = book.plan("1532:00b6", "ff00:1:0", &["w1", "w2"], now, false);
        assert_eq!(p.kind, PlanKind::Probe);
        assert_eq!(p.ways, vec!["w1", "w2"]);

        book.silent("1532:00b6", "ff00:1:0", PlanKind::Probe, now);
        // 第 1 次失败后需等待 5 分钟才可再次 probe
        let p2 = book.plan(
            "1532:00b6",
            "ff00:1:0",
            &["w1", "w2"],
            now + Duration::from_secs(60),
            false,
        );
        assert_eq!(p2.kind, PlanKind::None);

        let after_wait = now + Duration::from_secs(301);
        let p3 = book.plan("1532:00b6", "ff00:1:0", &["w1", "w2"], after_wait, false);
        assert_eq!(p3.kind, PlanKind::Probe);
        book.answered("1532:00b6", "ff00:1:0", "w2");

        let p4 = book.plan("1532:00b6", "ff00:1:0", &["w1", "w2"], after_wait, true);
        assert_eq!(p4.kind, PlanKind::Kept);
        assert_eq!(p4.ways, vec!["w2"]);

        for _ in 0..MISSES_BEFORE_RECHECK {
            book.silent("1532:00b6", "ff00:1:0", PlanKind::Kept, after_wait);
        }
        let p5 = book.plan("1532:00b6", "ff00:1:0", &["w1", "w2"], after_wait, true);
        assert_eq!(p5.kind, PlanKind::Recheck);
        assert_eq!(p5.ways[0], "w2");
    }
}
