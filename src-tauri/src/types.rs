use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UsageWindow {
    pub used_percent: f64,
    pub resets_at: Option<i64>,
    pub window_minutes: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProviderUsage {
    pub short: Option<UsageWindow>, // 5-hour
    pub long: Option<UsageWindow>,  // 7-day
    pub updated_at: i64,
    pub source: Option<String>,
    pub plan: Option<String>, // e.g. "Max 5×" — Claude only
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Snapshot {
    pub claude: Option<ProviderUsage>,
    pub codex: Option<ProviderUsage>,
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
