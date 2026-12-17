use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Terminal;
use serde_json::{json, Value};

const SERVICE_NAME: &str = "gemini";
const KEY_UNIFIED: &str = "antigravity-unified";
const KEY_LEGACY: &str = "antigravity";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyKind {
    Unified,
    Legacy,
}

impl KeyKind {
    fn username(self) -> &'static str {
        match self {
            KeyKind::Unified => KEY_UNIFIED,
            KeyKind::Legacy => KEY_LEGACY,
        }
    }

    fn opposite(self) -> KeyKind {
        match self {
            KeyKind::Unified => KeyKind::Legacy,
            KeyKind::Legacy => KeyKind::Unified,
        }
    }

    fn label(self) -> String {
        format!("Password for '{}' on '{}'", self.username(), SERVICE_NAME)
    }

    fn badge(self) -> &'static str {
        match self {
            KeyKind::Unified => "unified",
            KeyKind::Legacy => "legacy",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct QuotaBucket {
    group: String,
    id: String,
    name: String,
    window: String,
    percent: u8,
    reset_time: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct UsageCache {
    updated_at: i64,
    plan_full: String,
    plan_short: String,
    effective_percent: u8,
    buckets: Vec<QuotaBucket>,
}

#[derive(Clone, Debug)]
struct OrbitEntry {
    slot: usize,
    email: Option<String>,
    key_kind: KeyKind,
    expiry_epoch: Option<i64>,
    is_active: bool,
    usage: Option<UsageCache>,
}

#[derive(Clone, Debug)]
struct ActiveSession {
    raw: Vec<u8>,
    email: Option<String>,
    key_kind: KeyKind,
}

fn keyring_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn orbit_dir() -> Result<PathBuf, String> {
    let home = env::var_os("HOME").ok_or_else(|| "HOME environment variable is not set".to_string())?;
    Ok(PathBuf::from(home).join(".agy-orbit"))
}

fn ensure_orbit_dir() -> Result<PathBuf, String> {
    let dir = orbit_dir()?;
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create {}: {e}", dir.display()))?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("Failed to set 700 permissions on {}: {e}", dir.display()))?;
    Ok(dir)
}

fn orbit_json_path(dir: &Path, slot: usize) -> PathBuf {
    dir.join(format!("orbit{slot}.json"))
}

fn orbit_key_path(dir: &Path, slot: usize) -> PathBuf {
    dir.join(format!(".orbit{slot}.key"))
}

fn orbit_usage_path(dir: &Path, slot: usize) -> PathBuf {
    dir.join(format!(".orbit{slot}.usage.json"))
}

fn parse_slot_filename(name: &str) -> Option<usize> {
    let rest = name.strip_prefix("orbit")?.strip_suffix(".json")?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let slot: usize = rest.parse().ok()?;
    if slot == 0 {
        None
    } else {
        Some(slot)
    }
}

fn read_key_kind(dir: &Path, slot: usize) -> KeyKind {
    let keyfile = orbit_key_path(dir, slot);
    match fs::read_to_string(keyfile) {
        Ok(content) if content.trim() == KEY_LEGACY => KeyKind::Legacy,
        _ => KeyKind::Unified,
    }
}

fn secret_lookup(kind: KeyKind) -> Result<Option<Vec<u8>>, String> {
    let output = Command::new("secret-tool")
        .args(["lookup", "service", SERVICE_NAME, "username", kind.username()])
        .output()
        .map_err(|e| format!("Failed to run secret-tool (is libsecret installed?): {e}"))?;

    if output.status.success() && !output.stdout.is_empty() {
        Ok(Some(output.stdout))
    } else {
        Ok(None)
    }
}

fn secret_clear(kind: KeyKind) -> Result<(), String> {
    let status = Command::new("secret-tool")
        .args(["clear", "service", SERVICE_NAME, "username", kind.username()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("Failed to run secret-tool clear: {e}"))?;

    if status.success() || status.code() == Some(1) {
        Ok(())
    } else {
        Err(format!("secret-tool clear exited with status {status}"))
    }
}

fn secret_store(kind: KeyKind, data: &[u8]) -> Result<(), String> {
    let label = kind.label();
    let mut child = Command::new("secret-tool")
        .args([
            "store",
            "--label",
            &label,
            "service",
            SERVICE_NAME,
            "username",
            kind.username(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn secret-tool store: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(data)
            .map_err(|e| format!("Failed to write credentials to secret-tool: {e}"))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for secret-tool store: {e}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&output.stderr);
        Err(format!("secret-tool store failed: {}", err.trim()))
    }
}

fn eject_keyring() -> Result<(), String> {
    secret_clear(KeyKind::Unified)?;
    secret_clear(KeyKind::Legacy)?;
    Ok(())
}

fn restore_session(session: &ActiveSession) -> Result<(), String> {
    secret_clear(session.key_kind.opposite())?;
    secret_store(session.key_kind, &session.raw)
}

fn get_active_session() -> Result<Option<ActiveSession>, String> {
    if let Some(raw) = secret_lookup(KeyKind::Unified)? {
        let email = extract_email_from_bytes(&raw);
        return Ok(Some(ActiveSession {
            raw,
            email,
            key_kind: KeyKind::Unified,
        }));
    }
    if let Some(raw) = secret_lookup(KeyKind::Legacy)? {
        let email = extract_email_from_bytes(&raw);
        return Ok(Some(ActiveSession {
            raw,
            email,
            key_kind: KeyKind::Legacy,
        }));
    }
    Ok(None)
}

fn write_file_0600(path: &Path, content: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("Failed to open {}: {e}", path.display()))?;
    file.write_all(content)
        .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
    file.sync_all()
        .map_err(|e| format!("Failed to sync {}: {e}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("Failed to set 600 permissions on {}: {e}", path.display()))?;
    Ok(())
}

fn save_orbit(slot: usize) -> Result<(PathBuf, Option<String>, KeyKind), String> {
    if slot == 0 {
        return Err("Slot number must be 1 or greater".to_string());
    }
    let dir = ensure_orbit_dir()?;
    let active = get_active_session()?
        .ok_or_else(|| "No active Antigravity session found in the system keyring.".to_string())?;

    let tmp_path = dir.join(format!(".orbit{slot}.tmp"));
    let final_path = orbit_json_path(&dir, slot);
    let key_path = orbit_key_path(&dir, slot);

    write_file_0600(&tmp_path, &active.raw)?;
    fs::rename(&tmp_path, &final_path)
        .map_err(|e| format!("Failed to finalize {}: {e}", final_path.display()))?;
    fs::set_permissions(&final_path, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("Failed to set 600 permissions on {}: {e}", final_path.display()))?;

    match active.key_kind {
        KeyKind::Legacy => {
            write_file_0600(&key_path, b"antigravity\n")?;
        }
        KeyKind::Unified => {
            write_file_0600(&key_path, b"antigravity-unified\n")?;
        }
    }

    Ok((final_path, active.email, active.key_kind))
}

fn delete_orbit(slot: usize) -> Result<(Option<String>, bool), String> {
    if slot == 0 {
        return Err("Orbit number must be 1 or greater.".to_string());
    }
    let dir = orbit_dir()?;
    let json_path = orbit_json_path(&dir, slot);
    let key_path = orbit_key_path(&dir, slot);

    if !json_path.is_file() {
        return Err(format!("Orbit {slot} does not exist at {}.", json_path.display()));
    }

    let raw = fs::read(&json_path).unwrap_or_default();
    let email = extract_email_from_bytes(&raw);

    let was_active = match get_active_session().unwrap_or(None) {
        Some(act) => {
            (!raw.is_empty() && act.raw == raw)
                || match (&act.email, &email) {
                    (Some(ae), Some(oe)) => ae.eq_ignore_ascii_case(oe),
                    _ => false,
                }
        }
        None => false,
    };

    fs::remove_file(&json_path)
        .map_err(|e| format!("Failed to remove {}: {e}", json_path.display()))?;
    if key_path.exists() {
        let _ = fs::remove_file(&key_path);
    }
    let usage_path = orbit_usage_path(&dir, slot);
    if usage_path.exists() {
        let _ = fs::remove_file(&usage_path);
    }

    let mut cleared_keyring = false;
    if was_active && eject_keyring().is_ok() {
        cleared_keyring = true;
    }

    Ok((email, cleared_keyring))
}

fn load_orbits() -> Result<(Vec<OrbitEntry>, Option<ActiveSession>), String> {
    let dir = orbit_dir()?;
    let active = get_active_session().unwrap_or(None);

    if !dir.exists() {
        return Ok((Vec::new(), active));
    }

    let mut entries = Vec::new();
    let rd = fs::read_dir(&dir).map_err(|e| format!("Failed to read {}: {e}", dir.display()))?;
    for item in rd {
        let Ok(item) = item else { continue };
        let path = item.path();
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(slot) = parse_slot_filename(fname) else {
            continue;
        };
        let Ok(raw) = fs::read(&path) else { continue };
        if raw.is_empty() {
            continue;
        }
        let email = extract_email_from_bytes(&raw);
        let expiry_epoch = extract_expiry_from_bytes(&raw);
        let key_kind = read_key_kind(&dir, slot);
        let usage = load_usage_cache(&dir, slot);

        let is_active = match &active {
            Some(act) => {
                if act.raw == raw {
                    true
                } else {
                    match (&act.email, &email) {
                        (Some(ae), Some(oe)) => ae.eq_ignore_ascii_case(oe),
                        _ => false,
                    }
                }
            }
            None => false,
        };

        entries.push(OrbitEntry {
            slot,
            email,
            key_kind,
            expiry_epoch,
            is_active,
            usage,
        });
    }

    entries.sort_by_key(|e| e.slot);
    Ok((entries, active))
}

fn next_available_slot(entries: &[OrbitEntry]) -> usize {
    let mut candidate = 1usize;
    while entries.iter().any(|e| e.slot == candidate) {
        candidate += 1;
    }
    candidate
}

fn activate_orbit(slot: usize) -> Result<OrbitEntry, String> {
    let dir = orbit_dir()?;
    let path = orbit_json_path(&dir, slot);
    if !path.is_file() {
        return Err(format!(
            "Orbit {slot} does not exist at {}. Sign in with that account and run 'orbit save {slot}'.",
            path.display()
        ));
    }
    let raw = fs::read(&path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    if raw.is_empty() {
        return Err(format!("{} is empty.", path.display()));
    }

    let key_kind = read_key_kind(&dir, slot);
    // Clear the opposite keyring entry so agy never picks a stale higher-priority key.
    secret_clear(key_kind.opposite())?;
    secret_store(key_kind, &raw)?;

    let email = extract_email_from_bytes(&raw);
    let expiry_epoch = extract_expiry_from_bytes(&raw);
    let usage = load_usage_cache(&dir, slot);
    Ok(OrbitEntry {
        slot,
        email,
        key_kind,
        expiry_epoch,
        is_active: true,
        usage,
    })
}

fn exec_agy(args: &[String]) -> Result<(), String> {
    let err = Command::new("agy").args(args).exec();
    Err(format!("Failed to launch 'agy': {err}"))
}

// --- JSON & Token Parsing Helpers ---

fn extract_email_from_bytes(raw: &[u8]) -> Option<String> {
    let val: Value = serde_json::from_slice(raw).ok()?;
    find_email_in_value(&val)
}

fn find_email_in_value(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            for key in ["id_token_email", "email"] {
                if let Some(Value::String(s)) = map.get(key) {
                    if s.contains('@') {
                        return Some(s.clone());
                    }
                }
            }
            if let Some(Value::String(jwt)) = map.get("id_token") {
                if let Some(email) = extract_email_from_jwt(jwt) {
                    return Some(email);
                }
            }
            for v in map.values() {
                if let Some(email) = find_email_in_value(v) {
                    return Some(email);
                }
            }
            None
        }
        Value::Array(arr) => {
            for v in arr {
                if let Some(email) = find_email_in_value(v) {
                    return Some(email);
                }
            }
            None
        }
        _ => None,
    }
}

fn extract_email_from_jwt(jwt: &str) -> Option<String> {
    let mut parts = jwt.split('.');
    let _header = parts.next()?;
    let payload_b64 = parts.next()?;
    let _sig = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let decoded = decode_base64url(payload_b64)?;
    let claims: Value = serde_json::from_slice(&decoded).ok()?;
    if let Some(Value::String(email)) = claims.get("email") {
        if email.contains('@') {
            return Some(email.clone());
        }
    }
    None
}

fn decode_base64url(input: &str) -> Option<Vec<u8>> {
    let mut vals = Vec::with_capacity(input.len());
    for b in input.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        vals.push(v);
    }

    let mut out = Vec::with_capacity((vals.len() * 3) / 4);
    let mut i = 0;
    while i + 1 < vals.len() {
        let b0 = vals[i];
        let b1 = vals[i + 1];
        out.push((b0 << 2) | (b1 >> 4));
        if i + 2 < vals.len() {
            let b2 = vals[i + 2];
            out.push((b1 << 4) | (b2 >> 2));
            if i + 3 < vals.len() {
                let b3 = vals[i + 3];
                out.push((b2 << 6) | b3);
            }
        }
        i += 4;
    }
    Some(out)
}

fn extract_expiry_from_bytes(raw: &[u8]) -> Option<i64> {
    let val: Value = serde_json::from_slice(raw).ok()?;
    find_expiry_in_value(&val)
}

fn find_expiry_in_value(val: &Value) -> Option<i64> {
    match val {
        Value::Object(map) => {
            for key in ["expiry", "expires_at"] {
                if let Some(v) = map.get(key) {
                    if let Some(s) = v.as_str() {
                        if let Some(ts) = parse_rfc3339_epoch(s) {
                            return Some(ts);
                        }
                    } else if let Some(n) = v.as_i64() {
                        return Some(n);
                    }
                }
            }
            for v in map.values() {
                if let Some(ts) = find_expiry_in_value(v) {
                    return Some(ts);
                }
            }
            None
        }
        Value::Array(arr) => {
            for v in arr {
                if let Some(ts) = find_expiry_in_value(v) {
                    return Some(ts);
                }
            }
            None
        }
        _ => None,
    }
}

fn parse_rfc3339_epoch(s: &str) -> Option<i64> {
    // Format: YYYY-MM-DDTHH:MM:SS(.frac)?(Z|[+-]HH:MM)
    let bytes = s.as_bytes();
    if bytes.len() < 20 {
        return None;
    }
    if bytes[4] != b'-' || bytes[7] != b'-' || (bytes[10] != b'T' && bytes[10] != b't') {
        return None;
    }
    if bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }

    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(5..7)?.parse().ok()?;
    let day: u32 = s.get(8..10)?.parse().ok()?;
    let hour: i64 = s.get(11..13)?.parse().ok()?;
    let minute: i64 = s.get(14..16)?.parse().ok()?;
    let second: i64 = s.get(17..19)?.parse().ok()?;

    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return None;
    }

    let mut rest = &s[19..];
    if let Some(after_dot) = rest.strip_prefix('.') {
        let digits_len = after_dot.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits_len == 0 {
            return None;
        }
        rest = &after_dot[digits_len..];
    }

    let tz_offset_secs: i64 = if rest == "Z" || rest == "z" {
        0
    } else if rest.len() == 6 && (rest.starts_with('+') || rest.starts_with('-')) && &rest[3..4] == ":" {
        let sign: i64 = if rest.starts_with('+') { 1 } else { -1 };
        let tz_h: i64 = rest.get(1..3)?.parse().ok()?;
        let tz_m: i64 = rest.get(4..6)?.parse().ok()?;
        if !(0..=23).contains(&tz_h) || !(0..=59).contains(&tz_m) {
            return None;
        }
        sign * (tz_h * 3600 + tz_m * 60)
    } else {
        return None;
    };

    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second - tz_offset_secs)
}

/// Howard Hinnant's algorithm: days since 1970-01-01.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let d = day as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn format_expiry_status(expiry: Option<i64>) -> (String, bool) {
    let Some(exp) = expiry else {
        return ("token: unknown".to_string(), true);
    };
    let diff = exp - now_epoch();
    if diff <= 0 {
        ("token: expired (auto-refresh)".to_string(), false)
    } else if diff < 120 {
        ("token: valid (<2m)".to_string(), true)
    } else if diff < 3600 {
        (format!("token: valid ({}m left)", diff / 60), true)
    } else {
        let hrs = diff / 3600;
        let mins = (diff % 3600) / 60;
        (format!("token: valid ({hrs}h {mins}m)"), true)
    }
}

// --- Plan & Quota Usage Cache / Live Fetch ---

fn shorten_plan(full: &str) -> String {
    let lower = full.to_ascii_lowercase();
    if lower.contains("ultra") {
        "Ultra".to_string()
    } else if lower.contains("pro") {
        "Pro".to_string()
    } else if lower.contains("starter") {
        "Starter".to_string()
    } else if lower.contains("team premium") {
        "Team+".to_string()
    } else if lower.contains("team") {
        "Team".to_string()
    } else if lower.contains("free") {
        "Free".to_string()
    } else {
        let trimmed = full.trim();
        if trimmed.is_empty() {
            "Unknown".to_string()
        } else {
            trimmed.chars().take(12).collect()
        }
    }
}

fn render_quota_bar(percent: u8) -> String {
    let clamped = percent.min(100) as usize;
    let filled = (clamped + 5) / 10;
    let empty = 10usize.saturating_sub(filled);
    format!("[{}{}]", "█".repeat(filled), "░".repeat(empty))
}

fn quota_color(percent: u8) -> Color {
    if percent > 50 {
        Color::Green
    } else if percent >= 20 {
        Color::Yellow
    } else {
        Color::Red
    }
}

fn format_relative_age(updated_at: i64, now: i64) -> String {
    let diff = now.saturating_sub(updated_at);
    if diff < 45 {
        "updated just now".to_string()
    } else if diff < 3600 {
        format!("updated {}m ago", diff / 60)
    } else if diff < 86_400 {
        format!("updated {}h ago", diff / 3600)
    } else {
        format!("updated {}d ago", diff / 86_400)
    }
}

fn format_local_reset_clock(epoch: i64, include_date: bool) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let t: libc::time_t = epoch as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ptr = unsafe { libc::localtime_r(&t, &mut tm) };
    if ptr.is_null() {
        return None;
    }
    if include_date {
        let month = MONTHS.get(tm.tm_mon as usize).copied().unwrap_or("???");
        Some(format!(
            "{} {:02} {:02}:{:02}",
            month, tm.tm_mday, tm.tm_hour, tm.tm_min
        ))
    } else {
        Some(format!("{:02}:{:02}", tm.tm_hour, tm.tm_min))
    }
}

fn format_reset_countdown(reset_epoch: i64, now: i64) -> String {
    let diff = reset_epoch - now;
    if diff <= 0 {
        "ready".to_string()
    } else if diff < 3600 {
        format!("in {}m", (diff + 59) / 60)
    } else if diff < 86_400 {
        format!("in {}h {:02}m", diff / 3600, (diff % 3600) / 60)
    } else {
        format!("in {}d {}h", diff / 86_400, (diff % 86_400) / 3600)
    }
}

fn format_bucket_reset(reset_time: Option<&str>, now: i64, force_date: bool) -> String {
    let Some(iso) = reset_time.map(str::trim).filter(|s| !s.is_empty()) else {
        return "full".to_string();
    };
    let Some(reset_epoch) = parse_rfc3339_epoch(iso) else {
        return iso.to_string();
    };
    if reset_epoch <= now {
        return "ready".to_string();
    }
    let countdown = format_reset_countdown(reset_epoch, now);
    let include_date = force_date || (reset_epoch - now) >= 86_400;
    match format_local_reset_clock(reset_epoch, include_date) {
        Some(clock) => format!("{countdown} · {clock}"),
        None => countdown,
    }
}

fn find_gemini_window<'a>(usage: &'a UsageCache, window: &str) -> Option<&'a QuotaBucket> {
    usage
        .buckets
        .iter()
        .find(|b| b.group.to_ascii_lowercase().contains("gemini") && b.window == window)
        .or_else(|| usage.buckets.iter().find(|b| b.window == window))
}

fn format_status_reset_summary(usage: &UsageCache, now: i64) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(b) = find_gemini_window(usage, "5h") {
        let rst = format_bucket_reset(b.reset_time.as_deref(), now, false);
        parts.push(format!("5h: {}% ({rst})", b.percent));
    }
    if let Some(b) = find_gemini_window(usage, "weekly") {
        let rst = format_bucket_reset(b.reset_time.as_deref(), now, true);
        parts.push(format!("Weekly: {}% ({rst})", b.percent));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" | "))
    }
}

fn extract_tier_display_name(raw: &[u8]) -> Option<String> {
    let val: Value = serde_json::from_slice(raw).ok()?;
    val.get("tier_display_name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn merge_refreshed_token(original_raw: &[u8], refreshed_raw: &[u8]) -> Option<Vec<u8>> {
    if refreshed_raw.is_empty() {
        return None;
    }
    let mut refreshed_val: Value = serde_json::from_slice(refreshed_raw).ok()?;
    if let Some(tier) = extract_tier_display_name(original_raw) {
        if let Value::Object(ref mut map) = refreshed_val {
            let needs_tier = match map.get("tier_display_name") {
                Some(Value::String(s)) => s.trim().is_empty(),
                _ => true,
            };
            if needs_tier {
                map.insert("tier_display_name".to_string(), Value::String(tier));
            }
        }
    }
    let serialized = serde_json::to_vec(&refreshed_val).ok()?;
    if serialized == original_raw {
        None
    } else {
        Some(serialized)
    }
}

fn parse_agy_usage_json(
    json_str: &str,
    existing_tier: Option<&str>,
    updated_at: i64,
) -> Result<UsageCache, String> {
    let root: Value =
        serde_json::from_str(json_str).map_err(|e| format!("Invalid usage JSON: {e}"))?;

    if root.get("status").and_then(|v| v.as_str()) == Some("ERROR") {
        let msg = root
            .get("response")
            .and_then(|v| v.as_str())
            .unwrap_or("agy usage returned error");
        return Err(msg.to_string());
    }

    let groups = root
        .pointer("/command/data/groups")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Missing command.data.groups in usage output".to_string())?;

    let mut buckets = Vec::new();
    let mut has_5h = false;
    let mut has_3p = false;
    let mut has_weekly = false;

    for g in groups {
        let group_name = g
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Other")
            .to_string();
        if group_name.to_ascii_lowercase().contains("claude")
            || group_name.to_ascii_lowercase().contains("gpt")
        {
            has_3p = true;
        }
        let Some(arr) = g.get("buckets").and_then(|v| v.as_array()) else {
            continue;
        };
        for b in arr {
            let id = b
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let name = b
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let window = b
                .get("window")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if window == "5h" {
                has_5h = true;
            } else if window == "weekly" {
                has_weekly = true;
            }
            let frac = b
                .get("remaining_fraction")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);
            let percent = (frac * 100.0).round() as u8;
            let reset_time = b
                .get("reset_time")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());

            buckets.push(QuotaBucket {
                group: group_name.clone(),
                id,
                name,
                window,
                percent,
                reset_time,
            });
        }
    }

    if buckets.is_empty() {
        return Err("No quota buckets returned by agy usage".to_string());
    }

    let gemini_min = buckets
        .iter()
        .filter(|b| b.group.to_ascii_lowercase().contains("gemini"))
        .map(|b| b.percent)
        .min();
    let effective_percent = gemini_min
        .or_else(|| buckets.iter().map(|b| b.percent).min())
        .unwrap_or(0);

    let plan_full = match existing_tier.map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) => t.to_string(),
        None if has_5h || has_3p => "Google AI Pro".to_string(),
        None if has_weekly => "Antigravity Starter Quota".to_string(),
        None => "Unknown".to_string(),
    };
    let plan_short = shorten_plan(&plan_full);

    Ok(UsageCache {
        updated_at,
        plan_full,
        plan_short,
        effective_percent,
        buckets,
    })
}

fn load_usage_cache(dir: &Path, slot: usize) -> Option<UsageCache> {
    let path = orbit_usage_path(dir, slot);
    let raw = fs::read(path).ok()?;
    let val: Value = serde_json::from_slice(&raw).ok()?;
    let updated_at = val.get("updated_at")?.as_i64()?;
    let plan_full = val.get("plan_full")?.as_str()?.to_string();
    let plan_short = val
        .get("plan_short")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| shorten_plan(&plan_full));
    let effective_percent = val.get("effective_percent")?.as_u64()? as u8;

    let mut buckets = Vec::new();
    if let Some(arr) = val.get("buckets").and_then(|v| v.as_array()) {
        for b in arr {
            buckets.push(QuotaBucket {
                group: b
                    .get("group")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                id: b
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                name: b
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                window: b
                    .get("window")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                percent: b.get("percent").and_then(|v| v.as_u64()).unwrap_or(0) as u8,
                reset_time: b
                    .get("reset_time")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
            });
        }
    }

    Some(UsageCache {
        updated_at,
        plan_full,
        plan_short,
        effective_percent,
        buckets,
    })
}

fn save_usage_cache(dir: &Path, slot: usize, usage: &UsageCache) -> Result<(), String> {
    let buckets_json: Vec<Value> = usage
        .buckets
        .iter()
        .map(|b| {
            json!({
                "group": b.group,
                "id": b.id,
                "name": b.name,
                "window": b.window,
                "percent": b.percent,
                "reset_time": b.reset_time,
            })
        })
        .collect();

    let payload = json!({
        "updated_at": usage.updated_at,
        "plan_full": usage.plan_full,
        "plan_short": usage.plan_short,
        "effective_percent": usage.effective_percent,
        "buckets": buckets_json,
    });
    let bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| format!("Failed to serialize usage cache: {e}"))?;

    let tmp_path = dir.join(format!(".orbit{slot}.usage.tmp"));
    let final_path = orbit_usage_path(dir, slot);
    write_file_0600(&tmp_path, &bytes)?;
    fs::rename(&tmp_path, &final_path)
        .map_err(|e| format!("Failed to finalize {}: {e}", final_path.display()))?;
    fs::set_permissions(&final_path, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("Failed to set 600 permissions on {}: {e}", final_path.display()))?;
    Ok(())
}

fn format_usage_breakdown(usage: &UsageCache, now: i64) -> String {
    let mut gemini_parts = Vec::new();
    let mut other_parts = Vec::new();
    for b in &usage.buckets {
        let win = if b.window.is_empty() {
            b.id.as_str()
        } else {
            b.window.as_str()
        };
        let reset_info = b
            .reset_time
            .as_deref()
            .map(|r| {
                format!(
                    " ({})",
                    format_bucket_reset(Some(r), now, win == "weekly")
                )
            })
            .unwrap_or_default();
        let item = format!("{win} {}%{reset_info}", b.percent);
        if b.group.to_ascii_lowercase().contains("gemini") {
            gemini_parts.push(item);
        } else {
            other_parts.push(item);
        }
    }

    let mut sections = vec![usage.plan_full.clone()];
    if !gemini_parts.is_empty() {
        sections.push(format!("Gemini: {}", gemini_parts.join(", ")));
    }
    if !other_parts.is_empty() {
        sections.push(format!("Claude/GPT: {}", other_parts.join(", ")));
    }
    sections.join(" | ")
}

struct KeyringSnapshotGuard {
    unified: Option<Vec<u8>>,
    legacy: Option<Vec<u8>>,
}

impl KeyringSnapshotGuard {
    fn capture() -> Result<Self, String> {
        Ok(Self {
            unified: secret_lookup(KeyKind::Unified)?,
            legacy: secret_lookup(KeyKind::Legacy)?,
        })
    }
}

impl Drop for KeyringSnapshotGuard {
    fn drop(&mut self) {
        let _ = eject_keyring();
        if let Some(ref data) = self.unified {
            let _ = secret_store(KeyKind::Unified, data);
        }
        if let Some(ref data) = self.legacy {
            let _ = secret_store(KeyKind::Legacy, data);
        }
    }
}

fn run_agy_usage_json_fast() -> Result<String, String> {
    let mut child = Command::new("agy")
        .args(["usage", "--json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to launch 'agy usage --json': {e}"))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Failed to capture agy stdout".to_string())?;
    let stderr = child.stderr.take();
    let stderr_handle = thread::spawn(move || -> String {
        let mut buf = String::new();
        if let Some(mut s) = stderr {
            let _ = s.read_to_string(&mut buf);
        }
        buf
    });

    let mut found_json: Option<String> = None;
    for line_res in BufReader::new(stdout).lines() {
        let Ok(line) = line_res else { break };
        let trimmed = line.trim();
        if trimmed.starts_with('{') {
            if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                if val.get("command").is_some() || val.get("status").is_some() {
                    found_json = Some(trimmed.to_string());
                    break;
                }
            }
        }
    }

    if found_json.is_some() {
        // agy prints the full JSON before finishing background language-server teardown;
        // wait briefly for clean exit, then terminate lingering teardown so multi-orbit refresh stays snappy.
        let deadline = Instant::now() + Duration::from_millis(450);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(40)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
            }
        }
    } else {
        let _ = child.wait();
    }

    let err_out = stderr_handle.join().unwrap_or_default();
    if let Some(json_line) = found_json {
        Ok(json_line)
    } else {
        let msg = err_out.trim();
        if msg.is_empty() {
            Err("agy usage --json returned no quota data".to_string())
        } else {
            Err(msg.lines().next().unwrap_or(msg).to_string())
        }
    }
}

fn refresh_orbit_usage(slot: usize) -> Result<UsageCache, String> {
    let _lock = keyring_lock()
        .lock()
        .map_err(|_| "Keyring lock poisoned".to_string())?;

    let dir = ensure_orbit_dir()?;
    let json_path = orbit_json_path(&dir, slot);
    if !json_path.is_file() {
        return Err(format!("Orbit {slot} does not exist"));
    }
    let orig_raw =
        fs::read(&json_path).map_err(|e| format!("Failed to read {}: {e}", json_path.display()))?;
    if orig_raw.is_empty() {
        return Err(format!("{} is empty", json_path.display()));
    }

    let key_kind = read_key_kind(&dir, slot);
    let existing_tier = extract_tier_display_name(&orig_raw);
    let orig_email = extract_email_from_bytes(&orig_raw);

    let mut guard = KeyringSnapshotGuard::capture()?;

    let orig_snapshot = match key_kind {
        KeyKind::Unified => guard.unified.as_ref(),
        KeyKind::Legacy => guard.legacy.as_ref(),
    };
    let already_active = match orig_snapshot {
        Some(bytes) => {
            bytes == &orig_raw
                || match (extract_email_from_bytes(bytes), &orig_email) {
                    (Some(ae), Some(oe)) => ae.eq_ignore_ascii_case(oe),
                    _ => false,
                }
        }
        None => false,
    };

    if !already_active {
        secret_clear(key_kind.opposite())?;
        secret_store(key_kind, &orig_raw)?;
    }

    let json_line = run_agy_usage_json_fast()?;

    // Persist any OAuth access_token refresh back to orbit<N>.json (mode 600)
    if let Ok(Some(refreshed_raw)) = secret_lookup(key_kind) {
        if let Some(merged) = merge_refreshed_token(&orig_raw, &refreshed_raw) {
            let tmp_path = dir.join(format!(".orbit{slot}.tmp"));
            if write_file_0600(&tmp_path, &merged).is_ok() {
                if fs::rename(&tmp_path, &json_path).is_ok() {
                    let _ = fs::set_permissions(&json_path, fs::Permissions::from_mode(0o600));
                }
            }
            if already_active {
                match key_kind {
                    KeyKind::Unified => guard.unified = Some(merged),
                    KeyKind::Legacy => guard.legacy = Some(merged),
                }
            }
        }
    }

    drop(guard);

    let usage = parse_agy_usage_json(&json_line, existing_tier.as_deref(), now_epoch())?;
    save_usage_cache(&dir, slot, &usage)?;
    Ok(usage)
}

// --- CLI Commands ---

fn print_help() {
    println!(
        "orbit {} - Antigravity CLI account switcher (never touches ~/.gemini)\n\n\
USAGE:\n  \
  orbit                 Open interactive TUI account switcher\n  \
  orbit tui             Open interactive TUI account switcher\n  \
  orbit <N> [args...]   Activate orbit <N> and launch 'agy [args...]'\n  \
  orbit save <N>        Save current active keyring session to orbit <N>\n  \
  orbit refresh <N>     Re-authenticate orbit <N> and upgrade to unified keyring\n  \
  orbit remove <N>      Delete saved orbit <N> (aliases: rm, delete)\n  \
  orbit status          List saved orbits and cached quotas (use --refresh for live)\n  \
  orbit usage           Fetch and display live plan and quota for all saved orbits\n  \
  orbit eject           Clear local keyring session without revoking tokens\n  \
  orbit --help          Show this help message\n  \
  orbit --version       Show version\n\n\
EXAMPLES:\n  \
  orbit save 1          Save current account as orbit 1\n  \
  orbit usage           Query live plan and remaining quota across all orbits\n  \
  orbit status -r       Refresh quotas and show orbit status\n  \
  orbit refresh 1       Upgrade a [legacy] orbit 1 session to [unified]\n  \
  orbit remove 2        Delete saved orbit 2\n  \\
  orbit eject           Clear local keyring before 'agy login' for account 2\n  \
  orbit 2 -c            Switch to orbit 2 and continue the last conversation",
        env!("CARGO_PKG_VERSION")
    );
}

fn run_agy_login_interactive() -> io::Result<ExitStatus> {
    // Ignore SIGINT in parent while agy login runs so Ctrl+C cancels login cleanly
    // without terminating orbit before it can restore the previous keyring & TUI.
    let prev_sigint = unsafe { libc::signal(libc::SIGINT, libc::SIG_IGN) };
    let mut cmd = Command::new("agy");
    cmd.arg("login");
    unsafe {
        cmd.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            Ok(())
        });
    }
    let res = cmd.status();
    unsafe {
        libc::signal(libc::SIGINT, prev_sigint);
    }
    res
}

enum LoginOutcome {
    Saved {
        path: PathBuf,
        email: Option<String>,
        key_kind: KeyKind,
    },
    Cancelled {
        restored_previous: bool,
        reason: String,
    },
}

fn login_and_save_slot(slot: usize, prompt_banner: &str) -> Result<LoginOutcome, String> {
    let previous = get_active_session().ok().flatten();
    if let Err(e) = eject_keyring() {
        if let Some(prev) = &previous {
            let _ = restore_session(prev);
        }
        return Err(e);
    }

    println!("{prompt_banner}");
    let status = match run_agy_login_interactive() {
        Ok(st) => st,
        Err(e) => {
            if let Some(prev) = &previous {
                let _ = restore_session(prev);
            }
            return Err(format!("Failed to launch 'agy login': {e}"));
        }
    };

    if !status.success() {
        let restored = previous
            .as_ref()
            .is_some_and(|prev| restore_session(prev).is_ok());
        return Ok(LoginOutcome::Cancelled {
            restored_previous: restored,
            reason: format!("'agy login' did not complete ({status})"),
        });
    }

    match save_orbit(slot) {
        Ok((path, email, key_kind)) => Ok(LoginOutcome::Saved {
            path,
            email,
            key_kind,
        }),
        Err(err) => {
            let restored = previous
                .as_ref()
                .is_some_and(|prev| restore_session(prev).is_ok());
            if restored {
                Ok(LoginOutcome::Cancelled {
                    restored_previous: true,
                    reason: err,
                })
            } else {
                Err(err)
            }
        }
    }
}

fn cmd_refresh(slot: usize) -> Result<(), String> {
    if slot == 0 {
        return Err("Orbit number must be 1 or greater.".to_string());
    }
    let dir = orbit_dir()?;
    let path = orbit_json_path(&dir, slot);
    if !path.is_file() {
        return Err(format!(
            "Orbit {slot} does not exist at {}. Use 'agy login && orbit save {slot}' to create it.",
            path.display()
        ));
    }

    match login_and_save_slot(
        slot,
        &format!("Re-authenticating Orbit #{slot} (saved accounts will not be revoked)..."),
    )? {
        LoginOutcome::Saved {
            path: saved_path,
            email,
            key_kind,
        } => {
            println!(
                "Refreshed Orbit {slot} at {} ({}) [key: {}]",
                saved_path.display(),
                email.as_deref().unwrap_or("unknown email"),
                key_kind.username()
            );
            Ok(())
        }
        LoginOutcome::Cancelled {
            restored_previous,
            reason,
        } => {
            if restored_previous {
                Err(format!(
                    "Login cancelled — previous keyring restored ({reason})."
                ))
            } else {
                Err(format!("Login cancelled ({reason})."))
            }
        }
    }
}

fn cmd_status(refresh: bool) -> Result<(), String> {
    let (mut entries, active) = load_orbits()?;
    if refresh && !entries.is_empty() {
        for entry in &mut entries {
            match refresh_orbit_usage(entry.slot) {
                Ok(u) => entry.usage = Some(u),
                Err(e) => eprintln!("Warning: Orbit {} quota refresh failed: {e}", entry.slot),
            }
        }
        if let Ok((reloaded, _)) = load_orbits() {
            entries = reloaded;
        }
    }

    let now = now_epoch();
    if entries.is_empty() {
        println!("No saved orbits found in ~/.agy-orbit.");
    } else {
        for entry in &entries {
            let email = entry.email.as_deref().unwrap_or("unknown email");
            let (exp_text, _) = format_expiry_status(entry.expiry_epoch);
            let active_tag = if entry.is_active { " [ACTIVE]" } else { "" };
            let legacy_hint = if entry.key_kind == KeyKind::Legacy {
                format!(" [legacy - run 'orbit refresh {}' to upgrade]", entry.slot)
            } else {
                String::new()
            };
            let usage_part = match &entry.usage {
                Some(u) => format!(
                    " | {} · {} {}% left · {}",
                    u.plan_short,
                    render_quota_bar(u.effective_percent),
                    u.effective_percent,
                    format_relative_age(u.updated_at, now)
                ),
                None => String::new(),
            };
            println!(
                "Orbit {}: {} [key: {}] ({}){}{}{}",
                entry.slot,
                email,
                entry.key_kind.username(),
                exp_text,
                legacy_hint,
                usage_part,
                active_tag
            );
            if let Some(u) = &entry.usage {
                if let Some(reset_summary) = format_status_reset_summary(u, now) {
                    println!("  ↳ {reset_summary}");
                }
            }
        }
    }

    println!("---");
    if let Some(act) = active {
        let email = act.email.as_deref().unwrap_or("unknown email");
        println!("Keyring: {} [key: {}]", email, act.key_kind.username());
    } else {
        println!("Keyring: no active Antigravity session");
    }

    if let Ok(output) = Command::new("agy").args(["login", "--status"]).output() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !stdout.trim().is_empty() {
            print!("{stdout}");
        }
        if !stderr.trim().is_empty() {
            eprint!("{stderr}");
        }
    }
    Ok(())
}

fn cmd_usage() -> Result<(), String> {
    let (entries, _) = load_orbits()?;
    if entries.is_empty() {
        println!("No saved orbits found in ~/.agy-orbit.");
        return Ok(());
    }

    let now = now_epoch();
    for entry in &entries {
        let email = entry.email.as_deref().unwrap_or("unknown email");
        let active_tag = if entry.is_active { " [ACTIVE]" } else { "" };
        match refresh_orbit_usage(entry.slot) {
            Ok(u) => {
                println!(
                    "Orbit {}: {} — {} · {} {}% left{}",
                    entry.slot,
                    email,
                    u.plan_full,
                    render_quota_bar(u.effective_percent),
                    u.effective_percent,
                    active_tag
                );
                for b in &u.buckets {
                    let reset_text = format_bucket_reset(
                        b.reset_time.as_deref(),
                        now,
                        b.window == "weekly",
                    );
                    let suffix = if b.reset_time.is_some() {
                        format!(" (resets {reset_text})")
                    } else {
                        " (full)".to_string()
                    };
                    println!("  - {} / {}: {}%{}", b.group, b.name, b.percent, suffix);
                }
            }
            Err(e) => {
                println!("Orbit {}: {}{} — Error: {e}", entry.slot, email, active_tag);
            }
        }
    }
    Ok(())
}

// --- Terminal & Ratatui TUI ---

struct TuiGuard {
    active: bool,
}

impl TuiGuard {
    fn enter() -> io::Result<(Self, Terminal<CrosstermBackend<io::Stdout>>)> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen)?;
        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend)?;
        Ok((Self { active: true }, terminal))
    }

    fn leave(&mut self) {
        if self.active {
            let _ = disable_raw_mode();
            let mut stdout = io::stdout();
            let _ = execute!(stdout, LeaveAlternateScreen);
            self.active = false;
        }
    }
}

impl Drop for TuiGuard {
    fn drop(&mut self) {
        self.leave();
    }
}

fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(stdout, LeaveAlternateScreen);
        prev(info);
    }));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusTone {
    Normal,
    Success,
    Warn,
    Error,
}

struct AppState {
    entries: Vec<OrbitEntry>,
    active: Option<ActiveSession>,
    selected: usize,
    pending_delete: Option<OrbitEntry>,
    status_msg: String,
    status_tone: StatusTone,
}

impl AppState {
    fn new() -> Result<Self, String> {
        let (entries, active) = load_orbits()?;
        let selected = entries.iter().position(|e| e.is_active).unwrap_or(0);
        Ok(Self {
            entries,
            active,
            selected,
            pending_delete: None,
            status_msg: "Ready. Select an orbit and press Enter to launch agy.".to_string(),
            status_tone: StatusTone::Normal,
        })
    }

    fn total_rows(&self) -> usize {
        self.entries.len() + 1
    }

    fn is_add_row_selected(&self) -> bool {
        self.selected >= self.entries.len()
    }

    fn reload(&mut self, select_slot: Option<usize>) {
        match load_orbits() {
            Ok((entries, active)) => {
                self.entries = entries;
                self.active = active;
                if let Some(slot) = select_slot {
                    if let Some(idx) = self.entries.iter().position(|e| e.slot == slot) {
                        self.selected = idx;
                        return;
                    }
                }
                let max_idx = self.total_rows() - 1;
                if self.selected > max_idx {
                    self.selected = max_idx;
                }
            }
            Err(e) => {
                self.status_msg = e;
                self.status_tone = StatusTone::Error;
            }
        }
    }

    fn move_up(&mut self) {
        let total = self.total_rows();
        if self.selected == 0 {
            self.selected = total - 1;
        } else {
            self.selected -= 1;
        }
    }

    fn move_down(&mut self) {
        self.selected = (self.selected + 1) % self.total_rows();
    }
}

fn render_tui(frame: &mut ratatui::Frame, app: &AppState, is_refreshing: bool) {
    let area = frame.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .margin(1)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(4),
            Constraint::Length(3),
        ])
        .split(area);

    // Header
    let active_summary = match &app.active {
        Some(act) => format!(
            "Active keyring: {} ({})",
            act.email.as_deref().unwrap_or("unknown"),
            act.key_kind.badge()
        ),
        None => "Active keyring: none (ejected)".to_string(),
    };

    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            " ORBIT // Antigravity Account Switcher ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("   "),
        Span::styled(active_summary, Style::default().fg(Color::Gray)),
    ]))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::DarkGray)),
    );
    frame.render_widget(header, chunks[0]);

    // Orbit List (always includes the trailing "+ [Add new orbit / account]" row)
    let list_block = Block::default()
        .title(" Saved Orbits (~/.agy-orbit) ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Cyan));

    let now = now_epoch();
    let mut items: Vec<ListItem> = app
        .entries
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            let is_sel = idx == app.selected;
            let selector = if is_sel { "❯ " } else { "  " };
            let email = entry.email.as_deref().unwrap_or("<unknown email>");

            let mut spans = vec![
                Span::styled(
                    selector,
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("[{}] ", entry.slot),
                    Style::default()
                        .fg(Color::LightBlue)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{email:<28}"),
                    if is_sel {
                        Style::default()
                            .fg(Color::White)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::Gray)
                    },
                ),
            ];

            if entry.key_kind == KeyKind::Legacy {
                spans.push(Span::styled(
                    " [legacy - press 'r' to upgrade] ",
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ));
            } else {
                spans.push(Span::raw("  "));
            }

            if let Some(u) = &entry.usage {
                let q_color = quota_color(u.effective_percent);
                let bar = render_quota_bar(u.effective_percent);
                let age = format_relative_age(u.updated_at, now);
                spans.push(Span::styled(
                    format!("{} · ", u.plan_short),
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                ));
                spans.push(Span::styled(
                    format!("{bar} {:>3}% left", u.effective_percent),
                    Style::default().fg(q_color).add_modifier(Modifier::BOLD),
                ));
                spans.push(Span::styled(
                    format!(" · {age}"),
                    Style::default().fg(Color::DarkGray),
                ));
            } else if is_refreshing {
                spans.push(Span::styled(
                    "checking quota...",
                    Style::default().fg(Color::DarkGray),
                ));
            } else {
                spans.push(Span::styled(
                    "no cached quota (press 'u')",
                    Style::default().fg(Color::DarkGray),
                ));
            }

            if entry.is_active {
                spans.push(Span::raw("  "));
                spans.push(Span::styled(
                    "● ACTIVE",
                    Style::default()
                        .fg(Color::Green)
                        .add_modifier(Modifier::BOLD),
                ));
            }

            let mut row_lines = vec![Line::from(spans)];
            if let Some(u) = &entry.usage {
                let mut reset_spans = vec![Span::raw("      ")];
                let b_5h = find_gemini_window(u, "5h");
                let b_wk = find_gemini_window(u, "weekly");
                if let Some(b) = b_5h {
                    let rst = format_bucket_reset(b.reset_time.as_deref(), now, false);
                    reset_spans.push(Span::styled("5h: ", Style::default().fg(Color::DarkGray)));
                    reset_spans.push(Span::styled(
                        format!("{:>3}%", b.percent),
                        Style::default().fg(quota_color(b.percent)),
                    ));
                    reset_spans.push(Span::styled(
                        format!(" ({rst})"),
                        Style::default().fg(Color::DarkGray),
                    ));
                }
                if b_5h.is_some() && b_wk.is_some() {
                    reset_spans.push(Span::styled("  │  ", Style::default().fg(Color::DarkGray)));
                }
                if let Some(b) = b_wk {
                    let rst = format_bucket_reset(b.reset_time.as_deref(), now, true);
                    reset_spans.push(Span::styled("Weekly: ", Style::default().fg(Color::DarkGray)));
                    reset_spans.push(Span::styled(
                        format!("{:>3}%", b.percent),
                        Style::default().fg(quota_color(b.percent)),
                    ));
                    reset_spans.push(Span::styled(
                        format!(" ({rst})"),
                        Style::default().fg(Color::DarkGray),
                    ));
                }
                if b_5h.is_some() || b_wk.is_some() {
                    row_lines.push(Line::from(reset_spans));
                }
            }

            ListItem::new(row_lines)
        })
        .collect();

    let add_idx = app.entries.len();
    let add_selected = app.selected == add_idx;
    items.push(ListItem::new(Line::from(vec![
        Span::styled(
            if add_selected { "❯ " } else { "  " },
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "+ [Add new orbit / account] (or press 'n')",
            if add_selected {
                Style::default()
                    .fg(Color::LightCyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Cyan)
            },
        ),
    ])));

    let list = List::new(items)
        .block(list_block)
        .highlight_style(Style::default().bg(Color::Rgb(30, 38, 52)));

    let mut state = ListState::default();
    state.select(Some(app.selected));
    frame.render_stateful_widget(list, chunks[1], &mut state);

    // Selected detail + Status message
    let detail_line = if app.is_add_row_selected() {
        Line::from(vec![
            Span::styled(" Action: ", Style::default().fg(Color::Cyan)),
            Span::styled(
                "Press Enter or 'n' to sign in with another Google account.",
                Style::default().fg(Color::Gray),
            ),
        ])
    } else if let Some(entry) = app.entries.get(app.selected) {
        if let Some(u) = &entry.usage {
            Line::from(vec![
                Span::styled(" Quota: ", Style::default().fg(Color::Cyan)),
                Span::styled(format_usage_breakdown(u, now), Style::default().fg(Color::Gray)),
            ])
        } else {
            Line::from(vec![
                Span::styled(" Quota: ", Style::default().fg(Color::Cyan)),
                Span::styled(
                    if is_refreshing {
                        "Fetching live quota from Antigravity..."
                    } else {
                        "No cached quota yet. Press 'u' to refresh."
                    },
                    Style::default().fg(Color::DarkGray),
                ),
            ])
        }
    } else {
        Line::from("")
    };

    let status_style = match app.status_tone {
        StatusTone::Normal => Style::default().fg(Color::Gray),
        StatusTone::Success => Style::default().fg(Color::Green),
        StatusTone::Warn => Style::default().fg(Color::Yellow),
        StatusTone::Error => Style::default().fg(Color::Red),
    };
    let status = Paragraph::new(vec![
        detail_line,
        Line::from(Span::styled(format!(" {}", app.status_msg), status_style)),
    ])
    .wrap(Wrap { trim: true })
    .block(
        Block::default()
            .title(" Details & Status ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::DarkGray)),
    );
    frame.render_widget(status, chunks[2]);

    // Footer keybindings
    let footer = Paragraph::new(Line::from(vec![
        Span::styled(" ↑/↓ ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
        Span::raw("Nav  "),
        Span::styled("Enter ", Style::default().fg(Color::Green).add_modifier(Modifier::BOLD)),
        Span::raw("Launch  "),
        Span::styled("n ", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
        Span::raw("New  "),
        Span::styled("r ", Style::default().fg(Color::LightYellow).add_modifier(Modifier::BOLD)),
        Span::raw("Upgrade  "),
        Span::styled("u ", Style::default().fg(Color::LightCyan).add_modifier(Modifier::BOLD)),
        Span::raw("Usage  "),
        Span::styled("d ", Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)),
        Span::raw("Del  "),
        Span::styled("e ", Style::default().fg(Color::Magenta).add_modifier(Modifier::BOLD)),
        Span::raw("Eject  "),
        Span::styled("q ", Style::default().fg(Color::DarkGray).add_modifier(Modifier::BOLD)),
        Span::raw("Quit"),
    ]))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::DarkGray)),
    );
    frame.render_widget(footer, chunks[3]);
}

enum UsageEvent {
    Updated { slot: usize, usage: UsageCache },
    Failed { slot: usize, error: String },
    Finished { refreshed: usize, failed: usize },
}

struct UsageWorker {
    rx: mpsc::Receiver<UsageEvent>,
    cancel: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    total: usize,
    completed: usize,
    last_error: Option<String>,
}

impl UsageWorker {
    fn spawn(slots: Vec<usize>) -> Self {
        let total = slots.len();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);

        let handle = thread::spawn(move || {
            let mut refreshed = 0usize;
            let mut failed = 0usize;
            for slot in slots {
                if cancel_bg.load(Ordering::SeqCst) {
                    break;
                }
                match refresh_orbit_usage(slot) {
                    Ok(usage) => {
                        refreshed += 1;
                        let _ = tx.send(UsageEvent::Updated { slot, usage });
                    }
                    Err(error) => {
                        failed += 1;
                        let _ = tx.send(UsageEvent::Failed { slot, error });
                    }
                }
            }
            let _ = tx.send(UsageEvent::Finished { refreshed, failed });
        });

        Self {
            rx,
            cancel,
            handle: Some(handle),
            total,
            completed: 0,
            last_error: None,
        }
    }

    fn stop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn stop_usage_worker(worker: &mut Option<UsageWorker>) {
    if let Some(mut w) = worker.take() {
        w.stop();
    }
}

fn start_usage_refresh(app: &mut AppState, worker: &mut Option<UsageWorker>, is_manual: bool) {
    if worker.is_some() {
        if is_manual {
            app.status_msg = "Quota refresh already in progress...".to_string();
            app.status_tone = StatusTone::Warn;
        }
        return;
    }
    let slots: Vec<usize> = app.entries.iter().map(|e| e.slot).collect();
    if slots.is_empty() {
        if is_manual {
            app.status_msg = "No saved orbits to refresh.".to_string();
            app.status_tone = StatusTone::Warn;
        }
        return;
    }
    let total = slots.len();
    *worker = Some(UsageWorker::spawn(slots));
    app.status_msg = if is_manual {
        format!("Refreshing quotas... (0/{total})")
    } else {
        format!("Refreshing quotas in background... (0/{total})")
    };
    app.status_tone = StatusTone::Normal;
}

fn run_tui_auth_flow(
    guard: &mut TuiGuard,
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut AppState,
    slot: usize,
    is_refresh: bool,
) -> Result<(), String> {
    guard.leave();

    let banner = if is_refresh {
        format!("Re-authenticating Orbit #{slot} (saved accounts will not be revoked)...")
    } else {
        format!("Registering Orbit #{slot} (saved accounts will not be revoked)...")
    };

    let outcome = login_and_save_slot(slot, &banner);

    let (new_guard, new_term) =
        TuiGuard::enter().map_err(|e| format!("Failed to restore TUI: {e}"))?;
    *guard = new_guard;
    *terminal = new_term;
    let _ = terminal.clear();

    match outcome {
        Ok(LoginOutcome::Saved {
            email, key_kind, ..
        }) => {
            let email_label = email.as_deref().unwrap_or("unknown email");
            app.reload(Some(slot));
            app.status_msg = if is_refresh {
                format!("Upgraded Orbit #{slot} ({email_label}) to [{}].", key_kind.badge())
            } else {
                format!(
                    "Saved Orbit #{slot} ({email_label}). Press 'n' to add another or Enter to launch."
                )
            };
            app.status_tone = StatusTone::Success;
        }
        Ok(LoginOutcome::Cancelled {
            restored_previous,
            ..
        }) => {
            app.reload(None);
            app.status_msg = if restored_previous {
                "Login cancelled — previous keyring restored.".to_string()
            } else {
                "Login cancelled — keyring remains empty.".to_string()
            };
            app.status_tone = StatusTone::Warn;
        }
        Err(err_msg) => {
            app.reload(None);
            app.status_msg = err_msg;
            app.status_tone = StatusTone::Error;
        }
    }
    Ok(())
}

fn run_tui() -> Result<(), String> {
    install_panic_hook();
    let mut app = AppState::new()?;
    let (mut guard, mut terminal) =
        TuiGuard::enter().map_err(|e| format!("Failed to initialize terminal UI: {e}"))?;

    let mut worker: Option<UsageWorker> = None;
    start_usage_refresh(&mut app, &mut worker, false);

    loop {
        if let Some(ref mut w) = worker {
            let mut finished_info: Option<(usize, usize)> = None;
            while let Ok(ev) = w.rx.try_recv() {
                match ev {
                    UsageEvent::Updated { slot, usage } => {
                        w.completed += 1;
                        if let Some(entry) = app.entries.iter_mut().find(|e| e.slot == slot) {
                            entry.usage = Some(usage);
                        }
                        if app.pending_delete.is_none() {
                            app.status_msg = format!(
                                "Refreshing quotas... ({}/{})",
                                w.completed, w.total
                            );
                            app.status_tone = StatusTone::Normal;
                        }
                    }
                    UsageEvent::Failed { slot, error } => {
                        w.completed += 1;
                        w.last_error = Some(format!("Orbit {slot}: {error}"));
                        if app.pending_delete.is_none() {
                            app.status_msg = format!(
                                "Refreshing quotas... ({}/{})",
                                w.completed, w.total
                            );
                            app.status_tone = StatusTone::Normal;
                        }
                    }
                    UsageEvent::Finished { refreshed, failed } => {
                        finished_info = Some((refreshed, failed));
                    }
                }
            }
            if let Some((refreshed, failed)) = finished_info {
                let total = w.total;
                let last_err = w.last_error.take();
                w.stop();
                worker = None;
                if app.pending_delete.is_none() {
                    if failed == 0 {
                        app.status_msg = format!("Quotas updated ({refreshed}/{total}).");
                        app.status_tone = StatusTone::Success;
                    } else {
                        let detail = last_err.unwrap_or_else(|| "unknown error".to_string());
                        app.status_msg = format!(
                            "Quotas updated ({refreshed} ok, {failed} failed — {detail})."
                        );
                        app.status_tone = StatusTone::Warn;
                    }
                }
            }
        }

        let is_refreshing = worker.is_some();
        terminal
            .draw(|f| render_tui(f, &app, is_refreshing))
            .map_err(|e| format!("Failed to draw TUI: {e}"))?;

        if !event::poll(Duration::from_millis(150)).map_err(|e| format!("Event poll error: {e}"))? {
            continue;
        }

        let Event::Key(key) = event::read().map_err(|e| format!("Event read error: {e}"))? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }

        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            stop_usage_worker(&mut worker);
            guard.leave();
            return Ok(());
        }

        if let Some(target) = app.pending_delete.take() {
            match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    stop_usage_worker(&mut worker);
                    match delete_orbit(target.slot) {
                        Ok((email, cleared_keyring)) => {
                            app.reload(None);
                            let email_label = email.as_deref().unwrap_or("unknown email");
                            app.status_msg = if cleared_keyring {
                                format!(
                                    "Removed Orbit #{} ({email_label}) and cleared active keyring.",
                                    target.slot
                                )
                            } else {
                                format!("Removed Orbit #{} ({email_label}).", target.slot)
                            };
                            app.status_tone = StatusTone::Success;
                        }
                        Err(e) => {
                            app.status_msg = e;
                            app.status_tone = StatusTone::Error;
                        }
                    }
                }
                _ => {
                    app.status_msg = "Delete cancelled.".to_string();
                    app.status_tone = StatusTone::Normal;
                }
            }
            continue;
        }

        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => {
                stop_usage_worker(&mut worker);
                guard.leave();
                return Ok(());
            }
            KeyCode::Up | KeyCode::Char('k') => {
                app.move_up();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                app.move_down();
            }
            KeyCode::Char('u') => {
                start_usage_refresh(&mut app, &mut worker, true);
            }
            KeyCode::Enter => {
                stop_usage_worker(&mut worker);
                if app.is_add_row_selected() {
                    let next_slot = next_available_slot(&app.entries);
                    run_tui_auth_flow(&mut guard, &mut terminal, &mut app, next_slot, false)?;
                } else if let Some(entry) = app.entries.get(app.selected).cloned() {
                    guard.leave();
                    activate_orbit(entry.slot)?;
                    return exec_agy(&[]);
                }
            }
            KeyCode::Char('e') => {
                stop_usage_worker(&mut worker);
                match eject_keyring() {
                    Ok(()) => {
                        app.reload(None);
                        app.status_msg =
                            "Local keyring ejected (saved orbit files were not modified or revoked)."
                                .to_string();
                        app.status_tone = StatusTone::Normal;
                    }
                    Err(e) => {
                        app.status_msg = e;
                        app.status_tone = StatusTone::Error;
                    }
                }
            }
            KeyCode::Char('n') => {
                stop_usage_worker(&mut worker);
                let next_slot = next_available_slot(&app.entries);
                run_tui_auth_flow(&mut guard, &mut terminal, &mut app, next_slot, false)?;
            }
            KeyCode::Char('r') => {
                stop_usage_worker(&mut worker);
                if let Some(entry) = app.entries.get(app.selected).cloned() {
                    run_tui_auth_flow(&mut guard, &mut terminal, &mut app, entry.slot, true)?;
                } else {
                    app.status_msg =
                        "Select a saved orbit to refresh/upgrade, or press Enter/'n' to add a new one."
                            .to_string();
                    app.status_tone = StatusTone::Warn;
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                if let Some(entry) = app.entries.get(app.selected).cloned() {
                    let email_label = entry.email.as_deref().unwrap_or("unknown email").to_string();
                    app.status_msg = format!(
                        "Delete Orbit #{} ({email_label})? Press 'y' to confirm or any other key to cancel.",
                        entry.slot
                    );
                    app.status_tone = StatusTone::Warn;
                    app.pending_delete = Some(entry);
                } else {
                    app.status_msg = "Select a saved orbit to delete.".to_string();
                    app.status_tone = StatusTone::Warn;
                }
            }
            _ => {}
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        return run_tui();
    }

    match args[0].as_str() {
        "-h" | "--help" | "help" => {
            print_help();
            Ok(())
        }
        "-V" | "--version" | "version" => {
            println!("orbit {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "tui" => run_tui(),
        "status" => {
            let refresh = args.iter().skip(1).any(|a| a == "--refresh" || a == "-r");
            cmd_status(refresh)
        }
        "usage" => cmd_usage(),
        "eject" => {
            eject_keyring()?;
            println!("Local keyring cleared (without revoking Google tokens).");
            println!("Run 'agy login' with your other account and then 'orbit save <N>'.");
            Ok(())
        }
        "save" => {
            let slot_str = args
                .get(1)
                .ok_or_else(|| "Usage: orbit save <N> (e.g. orbit save 1)".to_string())?;
            let slot: usize = slot_str
                .parse()
                .map_err(|_| format!("Invalid orbit number '{slot_str}'. Must be a positive integer."))?;
            let (path, email, key_kind) = save_orbit(slot)?;
            println!(
                "Saved Orbit {slot} to {} ({}) [key: {}]",
                path.display(),
                email.as_deref().unwrap_or("unknown email"),
                key_kind.username()
            );
            Ok(())
        }
        "refresh" => {
            let slot_str = args
                .get(1)
                .ok_or_else(|| "Usage: orbit refresh <N> (e.g. orbit refresh 1)".to_string())?;
            let slot: usize = slot_str
                .parse()
                .map_err(|_| format!("Invalid orbit number '{slot_str}'. Must be a positive integer."))?;
            cmd_refresh(slot)
        }
        "remove" | "rm" | "delete" => {
            let slot_str = args
                .get(1)
                .ok_or_else(|| "Usage: orbit remove <N> (e.g. orbit remove 2)".to_string())?;
            let slot: usize = slot_str
                .parse()
                .map_err(|_| format!("Invalid orbit number '{slot_str}'. Must be a positive integer."))?;
            let (email, cleared_keyring) = delete_orbit(slot)?;
            let email_label = email.as_deref().unwrap_or("unknown email");
            if cleared_keyring {
                println!("Removed Orbit {slot} ({email_label}) and cleared active keyring.");
            } else {
                println!("Removed Orbit {slot} ({email_label}).");
            }
            Ok(())
        }
        other => {
            if let Ok(slot) = other.parse::<usize>() {
                if slot == 0 {
                    return Err("Orbit number must be 1 or greater.".to_string());
                }
                activate_orbit(slot)?;
                exec_agy(&args[1..])
            } else {
                Err(format!(
                    "Unknown command '{other}'. Run 'orbit --help' for usage."
                ))
            }
        }
    }
}

fn main() {
    if let Err(err) = run() {
        eprintln!("Error: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_slot_filename() {
        assert_eq!(parse_slot_filename("orbit1.json"), Some(1));
        assert_eq!(parse_slot_filename("orbit12.json"), Some(12));
        assert_eq!(parse_slot_filename("orbit0.json"), None);
        assert_eq!(parse_slot_filename("orbit.json"), None);
        assert_eq!(parse_slot_filename("orbit1a.json"), None);
        assert_eq!(parse_slot_filename(".orbit1.key"), None);
    }

    #[test]
    fn test_next_available_slot() {
        let mk = |slot| OrbitEntry {
            slot,
            email: None,
            key_kind: KeyKind::Unified,
            expiry_epoch: None,
            is_active: false,
            usage: None,
        };
        assert_eq!(next_available_slot(&[]), 1);
        assert_eq!(next_available_slot(&[mk(1)]), 2);
        assert_eq!(next_available_slot(&[mk(1), mk(3)]), 2);
        assert_eq!(next_available_slot(&[mk(1), mk(2)]), 3);
    }

    #[test]
    fn test_shorten_and_bar_and_age() {
        assert_eq!(shorten_plan("Google AI Pro"), "Pro");
        assert_eq!(shorten_plan("Antigravity Starter Quota"), "Starter");
        assert_eq!(render_quota_bar(72), "[███████░░░]");
        assert_eq!(render_quota_bar(0), "[░░░░░░░░░░]");
        assert_eq!(render_quota_bar(100), "[██████████]");
        assert_eq!(format_relative_age(100, 110), "updated just now");
        assert_eq!(format_relative_age(100, 280), "updated 3m ago");
        assert_eq!(format_relative_age(100, 7300), "updated 2h ago");
    }

    #[test]
    fn test_parse_agy_usage_json_and_merge_tier() {
        let sample = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":0.72,"reset_time":"2026-12-23T04:54:07Z"},{"id":"gemini-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":0.91}]},{"name":"Claude and GPT models","buckets":[{"id":"3p-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":1.0}]}]}}}"#;
        let parsed = parse_agy_usage_json(sample, None, 1000).unwrap();
        assert_eq!(parsed.plan_full, "Google AI Pro");
        assert_eq!(parsed.plan_short, "Pro");
        assert_eq!(parsed.effective_percent, 72);
        assert_eq!(parsed.buckets.len(), 3);

        let orig = br#"{"tier_display_name":"Google AI Pro","token":{"access_token":"old"}}"#;
        let refreshed = br#"{"token":{"access_token":"new"}}"#;
        let merged = merge_refreshed_token(orig, refreshed).unwrap();
        let val: Value = serde_json::from_slice(&merged).unwrap();
        assert_eq!(val.get("tier_display_name").and_then(|v| v.as_str()), Some("Google AI Pro"));
        assert_eq!(val.pointer("/token/access_token").and_then(|v| v.as_str()), Some("new"));
    }

    #[test]
    fn test_parse_rfc3339_epoch() {
        assert_eq!(parse_rfc3339_epoch("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339_epoch("2026-12-16T00:45:02.924330Z"),
            Some(1_797_381_902)
        );
        assert_eq!(
            parse_rfc3339_epoch("2026-12-15T19:45:02-05:00"),
            Some(1_797_381_902)
        );
        assert_eq!(parse_rfc3339_epoch("invalid"), None);
    }

    #[test]
    fn test_extract_email_direct_and_jwt() {
        let direct = br#"{"id_token_email":"alice@example.com"}"#;
        assert_eq!(
            extract_email_from_bytes(direct).as_deref(),
            Some("alice@example.com")
        );

        // Header {"alg":"none"} + payload {"email":"bob@example.org"}
        let jwt = "eyJhbGciOiJub25lIn0.eyJlbWFpbCI6ImJvYkBleGFtcGxlLm9yZyJ9.sig";
        assert_eq!(extract_email_from_jwt(jwt).as_deref(), Some("bob@example.org"));
    }

    #[test]
    fn test_extract_expiry_nested() {
        let json = br#"{"token":{"expiry":"2026-12-16T00:45:02.924330Z"}}"#;
        assert_eq!(extract_expiry_from_bytes(json), Some(1_797_381_902));
    }

    #[test]
    fn test_reset_countdown_and_bucket_format() {
        assert_eq!(format_reset_countdown(1000, 1000), "ready");
        assert_eq!(format_reset_countdown(1000, 1200), "ready");
        assert_eq!(format_reset_countdown(1900, 1000), "in 15m");
        assert_eq!(format_reset_countdown(1000 + 4 * 3600 + 12 * 60, 1000), "in 4h 12m");
        assert_eq!(format_reset_countdown(1000 + 3 * 86_400 + 7 * 3600, 1000), "in 3d 7h");

        assert_eq!(format_bucket_reset(None, 1000, false), "full");
        assert_eq!(
            format_bucket_reset(Some("1970-01-01T00:00:00Z"), 1000, false),
            "ready"
        );
        let future = format_bucket_reset(Some("2026-12-23T04:54:07Z"), 1_797_381_902, true);
        assert!(future.starts_with("in "));
        assert!(future.contains('·'));
    }
}
