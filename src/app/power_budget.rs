//! 笔记本电池模式自适应帧率与空载功耗预算。
//!
//! - 插电或交互态：立即恢复满帧流畅动效；
//! - 智能分级 (`SmartTiered`)：离电 >50% 降至 20fps，21–50% 降至 ~13fps，≤20% 暂停常驻呼吸光与闲逛；
//! - 极致省电 (`UltraSaver`)：离电即暂停所有常驻微动效，仅保留交互瞬间重绘；
//! - 锁屏/息屏：彻底停止空载重绘定时器。

use super::*;

pub const FULL_FRAME_MS_120: u64 = 8;
pub const FULL_FRAME_MS_60: u64 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BatteryPowerPolicy {
    SmartTiered = 0,
    UltraSaver = 1,
    AlwaysFull = 2,
}

impl BatteryPowerPolicy {
    pub const ALL: [Self; 3] = [Self::SmartTiered, Self::UltraSaver, Self::AlwaysFull];

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::UltraSaver,
            2 => Self::AlwaysFull,
            _ => Self::SmartTiered,
        }
    }

    pub fn as_u8(self) -> u8 {
        self as u8
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::SmartTiered => "智能分级",
            Self::UltraSaver => "极致省电",
            Self::AlwaysFull => "始终满帧",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::SmartTiered => "插电 120Hz 满帧流畅；离电 >50% 降为 20fps，21–50% 降为 13fps，≤20% 自动静默；悬停点击瞬间唤醒",
            Self::UltraSaver => "拔掉电源立即暂停常驻呼吸光与微动效，仅在交互或状态变更时重绘",
            Self::AlwaysFull => "无论是否插电均保持 120Hz/60Hz 全速动画与呼吸辉光",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerBudget {
    pub ambient_repaint_ms: Option<u64>,
    pub allow_ambient_glow: bool,
    pub allow_idle_roam: bool,
    pub halt_repaint: bool,
}

impl PowerBudget {
    pub fn compute(
        policy: BatteryPowerPolicy,
        battery_pct: Option<u8>,
        charging: bool,
        screen_locked: bool,
        interactive_now: bool,
    ) -> Self {
        Self::compute_with_fps(policy, battery_pct, charging, screen_locked, interactive_now, true)
    }

    pub fn compute_with_fps(
        policy: BatteryPowerPolicy,
        battery_pct: Option<u8>,
        charging: bool,
        screen_locked: bool,
        interactive_now: bool,
        fps_120: bool,
    ) -> Self {
        if screen_locked {
            return Self {
                ambient_repaint_ms: None,
                allow_ambient_glow: false,
                allow_idle_roam: false,
                halt_repaint: true,
            };
        }
        if interactive_now || matches!(policy, BatteryPowerPolicy::AlwaysFull) || charging {
            return Self {
                ambient_repaint_ms: Some(if fps_120 { FULL_FRAME_MS_120 } else { FULL_FRAME_MS_60 }),
                allow_ambient_glow: true,
                allow_idle_roam: true,
                halt_repaint: false,
            };
        }
        match policy {
            BatteryPowerPolicy::UltraSaver => Self {
                ambient_repaint_ms: None,
                allow_ambient_glow: false,
                allow_idle_roam: false,
                halt_repaint: false,
            },
            BatteryPowerPolicy::SmartTiered => match battery_pct {
                Some(pct) if pct <= 20 => Self {
                    ambient_repaint_ms: None,
                    allow_ambient_glow: false,
                    allow_idle_roam: false,
                    halt_repaint: false,
                },
                Some(pct) if pct <= 50 => Self {
                    ambient_repaint_ms: Some(75),
                    allow_ambient_glow: true,
                    allow_idle_roam: true,
                    halt_repaint: false,
                },
                _ => Self {
                    ambient_repaint_ms: Some(50),
                    allow_ambient_glow: true,
                    allow_idle_roam: true,
                    halt_repaint: false,
                },
            },
            BatteryPowerPolicy::AlwaysFull => unreachable!(),
        }
    }
}

pub fn tier_status_label(policy: BatteryPowerPolicy, battery_pct: Option<u8>, charging: bool) -> String {
    if charging {
        return "当前：外接电源充电中 · 120Hz 满帧流畅".to_owned();
    }
    match policy {
        BatteryPowerPolicy::AlwaysFull => "当前：离电但策略为「始终满帧」".to_owned(),
        BatteryPowerPolicy::UltraSaver => "当前：电池直供 · 极致省电（常驻动效已暂停）".to_owned(),
        BatteryPowerPolicy::SmartTiered => match battery_pct {
            Some(pct) if pct <= 20 => format!("当前：电量 {pct}%（≤20% 静默保护）"),
            Some(pct) if pct <= 50 => format!("当前：电量 {pct}%（中低电量 ~13fps 降帧）"),
            Some(pct) => format!("当前：电量 {pct}%（健康电量 20fps 均衡）"),
            None => "当前：电池直供（20fps 均衡模式）".to_owned(),
        },
    }
}

impl App {
    pub(crate) fn current_power_budget(&self, env: &Env, interactive_now: bool) -> PowerBudget {
        if cfg!(test) {
            return PowerBudget {
                ambient_repaint_ms: Some(FULL_FRAME_MS_120),
                allow_ambient_glow: true,
                allow_idle_roam: true,
                halt_repaint: false,
            };
        }
        let cfg = crate::auralsle_ai_status::config::get();
        let policy = BatteryPowerPolicy::from_u8(cfg.battery_power_policy);
        let pct = env.battery.or(self.resident_power.0);
        let charging = env.charging || self.resident_power.1;
        PowerBudget::compute_with_fps(policy, pct, charging, env.screen_locked, interactive_now, cfg.fps_120)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_lock_halts_all_ambient_repaints() {
        let b = PowerBudget::compute(BatteryPowerPolicy::AlwaysFull, Some(95), true, true, true);
        assert!(b.halt_repaint);
        assert_eq!(b.ambient_repaint_ms, None);
        assert!(!b.allow_ambient_glow);
        assert!(!b.allow_idle_roam);
    }

    #[test]
    fn smart_tiered_scales_fps_by_battery_and_wakes_on_interaction() {
        let ac = PowerBudget::compute(BatteryPowerPolicy::SmartTiered, Some(15), true, false, false);
        assert_eq!(ac.ambient_repaint_ms, Some(FULL_FRAME_MS_120));
        assert!(ac.allow_ambient_glow);

        let high = PowerBudget::compute(BatteryPowerPolicy::SmartTiered, Some(80), false, false, false);
        assert_eq!(high.ambient_repaint_ms, Some(50));
        assert!(high.allow_ambient_glow);

        let mid = PowerBudget::compute(BatteryPowerPolicy::SmartTiered, Some(40), false, false, false);
        assert_eq!(mid.ambient_repaint_ms, Some(75));
        assert!(mid.allow_ambient_glow);

        let low = PowerBudget::compute(BatteryPowerPolicy::SmartTiered, Some(18), false, false, false);
        assert_eq!(low.ambient_repaint_ms, None);
        assert!(!low.allow_ambient_glow);
        assert!(!low.allow_idle_roam);

        let wake = PowerBudget::compute(BatteryPowerPolicy::SmartTiered, Some(18), false, false, true);
        assert_eq!(wake.ambient_repaint_ms, Some(FULL_FRAME_MS_120));
        assert!(wake.allow_ambient_glow);

        let full_60 = PowerBudget::compute_with_fps(BatteryPowerPolicy::SmartTiered, Some(90), true, false, false, false);
        assert_eq!(full_60.ambient_repaint_ms, Some(FULL_FRAME_MS_60));
    }

    #[test]
    fn ultra_saver_and_always_full_policies() {
        let ultra = PowerBudget::compute(BatteryPowerPolicy::UltraSaver, Some(90), false, false, false);
        assert_eq!(ultra.ambient_repaint_ms, None);
        assert!(!ultra.allow_ambient_glow);
        assert!(!ultra.allow_idle_roam);

        let full = PowerBudget::compute(BatteryPowerPolicy::AlwaysFull, Some(10), false, false, false);
        assert_eq!(full.ambient_repaint_ms, Some(FULL_FRAME_MS_120));
        assert!(full.allow_ambient_glow);
    }
}
