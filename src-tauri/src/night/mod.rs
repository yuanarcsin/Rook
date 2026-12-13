//! 全局本地夜间窗口。

use chrono::{NaiveDateTime, NaiveTime};

use crate::config::NightConfig;

pub struct NightWindow {
    pub enabled: bool,
    pub start: NaiveTime,
    pub end: NaiveTime,
}

impl From<&NightConfig> for NightWindow {
    fn from(config: &NightConfig) -> Self {
        Self {
            enabled: config.enabled,
            start: config.start,
            end: config.end,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DayMode {
    #[default]
    Normal,
    Night,
}

impl DayMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Night => "night",
        }
    }
}

impl NightWindow {
    /// 起点包含，终点不包含。起止相同时视为空窗口。
    pub fn is_night(&self, local: NaiveDateTime) -> bool {
        self.enabled
            && match self.start.cmp(&self.end) {
                std::cmp::Ordering::Less => (self.start..self.end).contains(&local.time()),
                std::cmp::Ordering::Greater => {
                    local.time() >= self.start || local.time() < self.end
                }
                std::cmp::Ordering::Equal => false,
            }
    }

    pub fn next_boundary(&self, local: NaiveDateTime) -> Option<NaiveDateTime> {
        if !self.enabled || self.start == self.end {
            return None;
        }
        let time = if self.is_night(local) {
            self.end
        } else {
            self.start
        };
        let date = if local.time() < time {
            local.date()
        } else {
            local.date().succ_opt()?
        };
        Some(date.and_time(time))
    }

    pub fn active_start(&self, local: NaiveDateTime) -> Option<NaiveDateTime> {
        if !self.is_night(local) {
            return None;
        }
        let date = if local.time() >= self.start {
            local.date()
        } else {
            local.date().pred_opt()?
        };
        Some(date.and_time(self.start))
    }
}

#[cfg(test)]
mod tests;
