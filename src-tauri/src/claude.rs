use std::time::Duration;

use crate::types::{now_secs, ProviderUsage, UsageWindow};

const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const OAUTH_BETA: &str = "oauth-2025-04-20";

fn read_keychain() -> Option<serde_json::Value> {
    let output = std::process::Command::new("security")
        .args([
            "find-generic-password",
            "-s",
            "Claude Code-credentials",
            "-w",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    serde_json::from_str(text.trim()).ok()
}

fn token() -> Option<String> {
    let v = read_keychain()?;
    v.pointer("/claudeAiOauth/accessToken")?
        .as_str()
        .map(String::from)
}

fn plan_label() -> Option<String> {
    let v = read_keychain()?;
    let tier = v.pointer("/claudeAiOauth/rateLimitTier")?.as_str()?;
    Some(match tier {
        "default_claude_pro" => "Pro",
        "default_claude_max_5x" => "Max 5×",
        "default_claude_max_20x" => "Max 20×",
        other => return Some(other.to_string()),
    }.to_string())
}

fn parse_iso_secs(s: &str) -> Option<i64> {
    // RFC3339 with microseconds + offset, e.g. "2026-05-22T22:50:00.318167+00:00".
    if s.len() < 19 {
        return None;
    }
    let y: i64 = s.get(0..4)?.parse().ok()?;
    let mo: i64 = s.get(5..7)?.parse().ok()?;
    let d: i64 = s.get(8..10)?.parse().ok()?;
    let h: i64 = s.get(11..13)?.parse().ok()?;
    let mi: i64 = s.get(14..16)?.parse().ok()?;
    let se: i64 = s.get(17..19)?.parse().ok()?;
    Some(days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + se)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn parse_window(v: &serde_json::Value) -> Option<UsageWindow> {
    let used = v.get("utilization")?.as_f64()?;
    let resets_at = v
        .get("resets_at")
        .and_then(|x| x.as_str())
        .and_then(parse_iso_secs);
    Some(UsageWindow {
        used_percent: used,
        resets_at,
        window_minutes: None,
    })
}

pub fn fetch() -> Option<ProviderUsage> {
    let Some(token) = token() else {
        eprintln!("session-watcher: no Claude OAuth token in keychain");
        return None;
    };
    let result = ureq::get(USAGE_URL)
        .set("Authorization", &format!("Bearer {}", token))
        .set("anthropic-beta", OAUTH_BETA)
        .set("User-Agent", "session-watcher/0.1.0")
        .timeout(Duration::from_secs(5))
        .call();
    let resp = match result {
        Ok(r) => r,
        Err(ureq::Error::Status(code, _)) => {
            eprintln!("session-watcher: /api/oauth/usage returned HTTP {code}");
            return None;
        }
        Err(e) => {
            eprintln!("session-watcher: /api/oauth/usage network error: {e}");
            return None;
        }
    };
    let v: serde_json::Value = match resp.into_json() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("session-watcher: /api/oauth/usage parse error: {e}");
            return None;
        }
    };
    let short = v.get("five_hour").and_then(parse_window);
    let long = v.get("seven_day").and_then(parse_window);
    Some(ProviderUsage {
        short,
        long,
        updated_at: now_secs(),
        source: Some("api.anthropic.com".into()),
        plan: plan_label(),
    })
}
