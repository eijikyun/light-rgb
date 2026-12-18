use crate::config::CalendarConfig;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub id: String,
    pub summary: String,
    pub start: String,
    pub end: String,
    pub description: Option<String>,
}

/// Fecha/hora Unix a ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SSZ`) sin dependencias externas.
pub fn unix_to_rfc3339_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let hour = sod / 3_600;
    let min = (sod % 3_600) / 60;
    let sec = sod % 60;

    // Algoritmo civil_from_days (Howard Hinnant)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };

    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Obtiene un timestamp aproximado actual (YYYY-MM-DDTHH:MM:SSZ) para el prompt de IA.
pub fn now_rfc3339_utc() -> String {
    unix_to_rfc3339_utc(now_unix())
}

/// Parsea un ISO-8601 básico (`YYYY-MM-DDTHH:MM:SSZ` o con offset `±HH:MM`) a segundos Unix.
pub fn parse_rfc3339_to_unix(s: &str) -> Option<i64> {
    let bytes = s.trim();
    if bytes.len() < 10 {
        return None;
    }
    let y: i64 = bytes.get(0..4)?.parse().ok()?;
    let m: u32 = bytes.get(5..7)?.parse().ok()?;
    let d: u32 = bytes.get(8..10)?.parse().ok()?;
    let (hh, mm, ss) = if bytes.len() >= 19 {
        (
            bytes.get(11..13)?.parse::<i64>().ok()?,
            bytes.get(14..16)?.parse::<i64>().ok()?,
            bytes.get(17..19)?.parse::<i64>().ok()?,
        )
    } else {
        (9, 0, 0)
    };

    // days_from_civil (Howard Hinnant)
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = (y_adj - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + (d as u64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe as i64 - 719_468;
    let mut total = days * 86_400 + hh * 3_600 + mm * 60 + ss;

    // Offset opcional (+HH:MM / -HH:MM)
    if let Some(rest) = bytes.get(19..) {
        if rest.starts_with('+') || rest.starts_with('-') {
            let sign: i64 = if rest.starts_with('+') { -1 } else { 1 };
            let off_h: i64 = rest.get(1..3).and_then(|v| v.parse().ok()).unwrap_or(0);
            let off_m: i64 = rest.get(4..6).and_then(|v| v.parse().ok()).unwrap_or(0);
            total += sign * (off_h * 3_600 + off_m * 60);
        }
    }

    Some(total)
}

/// Refresca el access_token si se configuró OAuth2 (client_id + client_secret + refresh_token).
pub fn ensure_access_token(cfg: &mut CalendarConfig) -> Result<String> {
    if !cfg.refresh_token.trim().is_empty()
        && !cfg.client_id.trim().is_empty()
        && !cfg.client_secret.trim().is_empty()
    {
        let form = format!(
            "client_id={}&client_secret={}&refresh_token={}&grant_type=refresh_token",
            urlencoded(cfg.client_id.trim()),
            urlencoded(cfg.client_secret.trim()),
            urlencoded(cfg.refresh_token.trim()),
        );
        let resp = ureq::post("https://oauth2.googleapis.com/token")
            .set("Content-Type", "application/x-www-form-urlencoded")
            .timeout(std::time::Duration::from_secs(12))
            .send_string(&form)
            .map_err(|e| anyhow::anyhow!("Error renovando token de Google Calendar: {e}"))?;
        let val: serde_json::Value = resp.into_json()?;
        if let Some(tok) = val["access_token"].as_str() {
            cfg.access_token = tok.to_string();
            return Ok(tok.to_string());
        }
    }

    let tok = cfg.access_token.trim().to_string();
    if tok.is_empty() {
        bail!("Falta el token de acceso de Google Calendar en Ajustes.");
    }
    Ok(tok)
}

fn urlencoded(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn list_upcoming_events(
    cfg: &mut CalendarConfig,
    max_results: usize,
) -> Result<Vec<CalendarEvent>> {
    if !cfg.enabled {
        return Ok(Vec::new());
    }
    let token = ensure_access_token(cfg)?;
    let cal_id = if cfg.calendar_id.trim().is_empty() {
        "primary"
    } else {
        cfg.calendar_id.trim()
    };
    let time_min = now_rfc3339_utc();
    let url = format!(
        "https://www.googleapis.com/calendar/v3/calendars/{}/events?singleEvents=true&orderBy=startTime&timeMin={}&maxResults={}",
        urlencoded(cal_id),
        urlencoded(&time_min),
        max_results.clamp(1, 20)
    );

    let resp = ureq::get(&url)
        .set("Authorization", &format!("Bearer {token}"))
        .timeout(std::time::Duration::from_secs(12))
        .call()
        .map_err(|e| anyhow::anyhow!("Google Calendar list error: {e}"))?;

    let body: serde_json::Value = resp
        .into_json()
        .context("No se pudo leer eventos de Google Calendar")?;

    let mut out = Vec::new();
    if let Some(items) = body["items"].as_array() {
        for it in items {
            let id = it["id"].as_str().unwrap_or("").to_string();
            let summary = it["summary"].as_str().unwrap_or("(Sin título)").to_string();
            let start = it["start"]["dateTime"]
                .as_str()
                .or_else(|| it["start"]["date"].as_str())
                .unwrap_or("")
                .to_string();
            let end = it["end"]["dateTime"]
                .as_str()
                .or_else(|| it["end"]["date"].as_str())
                .unwrap_or("")
                .to_string();
            let description = it["description"].as_str().map(|s| s.to_string());
            if !id.is_empty() && !start.is_empty() {
                out.push(CalendarEvent {
                    id,
                    summary,
                    start,
                    end,
                    description,
                });
            }
        }
    }
    Ok(out)
}

pub fn create_event(
    cfg: &mut CalendarConfig,
    summary: &str,
    start_iso: &str,
    duration_minutes: u32,
    description: &str,
) -> Result<CalendarEvent> {
    let token = ensure_access_token(cfg)?;
    let cal_id = if cfg.calendar_id.trim().is_empty() {
        "primary"
    } else {
        cfg.calendar_id.trim()
    };

    let dur_secs = (duration_minutes.max(5) as i64) * 60;
    let start_trimmed = start_iso.trim();
    let start_rfc = if start_trimmed.ends_with('Z') || start_trimmed.contains('+') {
        start_trimmed.to_string()
    } else if start_trimmed.len() == 16 {
        format!("{start_trimmed}:00Z")
    } else if start_trimmed.len() == 19 {
        format!("{start_trimmed}Z")
    } else {
        now_rfc3339_utc()
    };

    let start_unix = parse_rfc3339_to_unix(&start_rfc).unwrap_or_else(now_unix);
    let end_rfc = unix_to_rfc3339_utc(start_unix + dur_secs);

    let payload = serde_json::json!({
        "summary": summary.trim(),
        "description": description.trim(),
        "start": { "dateTime": start_rfc },
        "end": { "dateTime": end_rfc }
    });

    let url = format!(
        "https://www.googleapis.com/calendar/v3/calendars/{}/events",
        urlencoded(cal_id)
    );

    let resp = ureq::post(&url)
        .set("Authorization", &format!("Bearer {token}"))
        .set("Content-Type", "application/json")
        .timeout(std::time::Duration::from_secs(15))
        .send_json(payload)
        .map_err(|e| anyhow::anyhow!("Google Calendar create error: {e}"))?;

    let it: serde_json::Value = resp.into_json()?;
    Ok(CalendarEvent {
        id: it["id"].as_str().unwrap_or("").to_string(),
        summary: it["summary"].as_str().unwrap_or(summary).to_string(),
        start: it["start"]["dateTime"]
            .as_str()
            .unwrap_or(&start_rfc)
            .to_string(),
        end: it["end"]["dateTime"]
            .as_str()
            .unwrap_or(&end_rfc)
            .to_string(),
        description: it["description"].as_str().map(|s| s.to_string()),
    })
}
