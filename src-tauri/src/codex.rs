use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use crate::types::{now_secs, ProviderUsage, UsageWindow};

const USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";

fn auth_path() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".codex").join("auth.json"))
}

fn access_token() -> Option<String> {
    let text = std::fs::read_to_string(auth_path()?).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.pointer("/tokens/access_token")?
        .as_str()
        .map(String::from)
}

fn api_window(v: &serde_json::Value) -> Option<UsageWindow> {
    let used = v.get("used_percent")?.as_f64()?;
    let resets_at = v.get("reset_at").and_then(|x| x.as_i64());
    let window_minutes = v
        .get("limit_window_seconds")
        .and_then(|x| x.as_u64())
        .map(|s| s / 60);
    Some(UsageWindow {
        used_percent: used,
        resets_at,
        window_minutes,
    })
}

fn plan_label(v: &serde_json::Value) -> Option<String> {
    let plan = v.get("plan_type")?.as_str()?;
    Some(match plan {
        "free" => "Free".into(),
        "plus" => "Plus".into(),
        "pro" => "Pro".into(),
        "team" => "Team".into(),
        "enterprise" => "Enterprise".into(),
        "edu" => "Edu".into(),
        other => other.to_string(),
    })
}

fn fetch_api() -> Option<ProviderUsage> {
    let token = access_token()?;
    let result = ureq::get(USAGE_URL)
        .set("Authorization", &format!("Bearer {}", token))
        .set("User-Agent", "session-watcher/0.1.0")
        .set("Accept", "application/json")
        .timeout(Duration::from_secs(5))
        .call();
    let resp = match result {
        Ok(r) => r,
        Err(ureq::Error::Status(code, _)) => {
            eprintln!("session-watcher: /wham/usage returned HTTP {code}");
            return None;
        }
        Err(e) => {
            eprintln!("session-watcher: /wham/usage network error: {e}");
            return None;
        }
    };
    let v: serde_json::Value = resp.into_json().ok()?;
    let rl = v.pointer("/rate_limit")?;
    let short = rl.get("primary_window").and_then(api_window);
    let long = rl.get("secondary_window").and_then(api_window);
    if short.is_none() && long.is_none() {
        return None;
    }
    Some(ProviderUsage {
        short,
        long,
        updated_at: now_secs(),
        source: Some("chatgpt.com".into()),
        plan: plan_label(&v),
    })
}

fn sessions_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".codex").join("sessions"))
}

fn newest_rollout_file(root: &PathBuf) -> Option<PathBuf> {
    let mut newest: Option<(SystemTime, PathBuf)> = None;
    for entry in walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        if !name.starts_with("rollout-") || !name.ends_with(".jsonl") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let Ok(mtime) = meta.modified() else { continue };
        if newest.as_ref().map_or(true, |(t, _)| mtime > *t) {
            newest = Some((mtime, entry.path().to_path_buf()));
        }
    }
    newest.map(|(_, p)| p)
}

fn rollout_window(v: &serde_json::Value) -> Option<UsageWindow> {
    let used = v.get("used_percent")?.as_f64()?;
    let resets = v.get("resets_at").and_then(|x| x.as_i64());
    let win = v.get("window_minutes").and_then(|x| x.as_u64());
    Some(UsageWindow {
        used_percent: used,
        resets_at: resets,
        window_minutes: win,
    })
}

fn parse_tail(path: &PathBuf) -> Option<ProviderUsage> {
    use std::io::{Read, Seek, SeekFrom};

    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let chunk: u64 = 256 * 1024;
    let start = len.saturating_sub(chunk);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::with_capacity(chunk as usize);
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);

    for line in text.lines().rev() {
        if !line.contains("\"rate_limits\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let rl = v
            .pointer("/payload/rate_limits")
            .or_else(|| v.pointer("/rate_limits"))?;
        let primary = rl.get("primary").and_then(rollout_window);
        let secondary = rl.get("secondary").and_then(rollout_window);
        if primary.is_none() && secondary.is_none() {
            continue;
        }
        return Some(ProviderUsage {
            short: primary,
            long: secondary,
            updated_at: now_secs(),
            source: Some(
                path.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string(),
            ),
            plan: None,
        });
    }
    None
}

fn fetch_rollout() -> Option<ProviderUsage> {
    let root = sessions_dir()?;
    let path = newest_rollout_file(&root)?;
    parse_tail(&path)
}

pub fn fetch() -> Option<ProviderUsage> {
    fetch_api().or_else(fetch_rollout)
}
