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

/// Offset de la zona horaria local respecto a UTC en segundos (ej. Colombia/Perú/EST = -18000).
pub fn local_offset_secs() -> i64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct SystemTimeWin {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            millis: u16,
        }
        unsafe extern "system" {
            fn GetLocalTime(st: *mut SystemTimeWin);
        }
        let mut lt = SystemTimeWin {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            millis: 0,
        };
        unsafe { GetLocalTime(&mut lt) };
        let local_iso = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            lt.year, lt.month, lt.day, lt.hour, lt.minute, lt.second
        );
        if let Some(local_as_utc) = parse_rfc3339_to_unix(&local_iso) {
            let diff = local_as_utc - now_unix();
            // Redondear al múltiplo de 15 minutos más cercano
            return ((diff + if diff >= 0 { 450 } else { -450 }) / 900) * 900;
        }
    }
    0
}

pub fn format_offset(off_secs: i64) -> String {
    let sign = if off_secs >= 0 { '+' } else { '-' };
    let abs = off_secs.abs();
    format!("{sign}{:02}:{:02}", abs / 3600, (abs % 3600) / 60)
}

/// Fecha/hora local en ISO-8601 con offset (ej. `2026-12-18T17:00:30-05:00`).
pub fn now_rfc3339_local() -> String {
    let off = local_offset_secs();
    let local_secs = now_unix() + off;
    let base = unix_to_rfc3339_utc(local_secs);
    let trimmed = base.trim_end_matches('Z');
    format!("{trimmed}{}", format_offset(off))
}

/// Convierte un timestamp RFC3339 (UTC o con offset) a texto legible en hora local (ej. `2026-12-18 17:05`).
pub fn format_event_time_local(iso: &str) -> String {
    if let Some(unix) = parse_rfc3339_to_unix(iso) {
        let off = local_offset_secs();
        let local_iso = unix_to_rfc3339_utc(unix + off);
        if local_iso.len() >= 16 {
            return format!("{} {}", &local_iso[0..10], &local_iso[11..16]);
        }
    }
    iso.to_string()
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

/// Credenciales OAuth2 de escritorio opcionales embebidas al compilar (no se suben al repositorio).
pub fn default_client_id() -> &'static str {
    option_env!("LIGHT_RGB_GOOGLE_CLIENT_ID").unwrap_or("").trim()
}

pub fn default_client_secret() -> &'static str {
    option_env!("LIGHT_RGB_GOOGLE_CLIENT_SECRET").unwrap_or("").trim()
}

/// Refresca el access_token si se configuró OAuth2 (client_id + refresh_token, client_secret opcional).
pub fn ensure_access_token(cfg: &mut CalendarConfig) -> Result<String> {
    let eff_client_id = if !cfg.client_id.trim().is_empty() {
        cfg.client_id.trim()
    } else {
        default_client_id()
    };
    let eff_client_secret = if !cfg.client_secret.trim().is_empty() {
        cfg.client_secret.trim()
    } else {
        default_client_secret()
    };

    if !cfg.refresh_token.trim().is_empty() && !eff_client_id.is_empty() {
        let mut form = format!(
            "client_id={}&refresh_token={}&grant_type=refresh_token",
            urlencoded(eff_client_id),
            urlencoded(cfg.refresh_token.trim()),
        );
        if !eff_client_secret.is_empty() {
            form.push_str(&format!(
                "&client_secret={}",
                urlencoded(eff_client_secret)
            ));
        }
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
        bail!("Conecta tu cuenta de Google en Ajustes.");
    }
    Ok(tok)
}

fn urldecode(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn open_system_browser(url: &str) -> Result<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()
            .context("No se pudo abrir el navegador")?;
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .context("No se pudo abrir el navegador")?;
    }
    Ok(())
}

/// Flujo OAuth2 de escritorio con servidor loopback local (`http://127.0.0.1:<puerto>/callback`).
/// Abre el navegador para iniciar sesión en Google y devuelve `(access_token, refresh_token)`.
pub fn connect_google_oauth(client_id: &str, client_secret: &str) -> Result<(String, Option<String>)> {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    let client_id = client_id.trim();
    if client_id.is_empty() {
        bail!("Introduce tu Client ID de Google (tipo Aplicación de escritorio) para iniciar sesión.");
    }

    let listener = TcpListener::bind("127.0.0.1:0")
        .context("No se pudo abrir el puerto local para el inicio de sesión")?;
    let port = listener.local_addr()?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    listener.set_nonblocking(true)?;

    let state = format!(
        "{:x}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(1)
    );
    let scope = "https://www.googleapis.com/auth/calendar.events https://www.googleapis.com/auth/calendar.readonly";
    let auth_url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent&state={}",
        urlencoded(client_id),
        urlencoded(&redirect_uri),
        urlencoded(scope),
        urlencoded(&state),
    );

    open_system_browser(&auth_url)?;

    let deadline = Instant::now() + Duration::from_secs(180);
    let code = loop {
        if Instant::now() > deadline {
            bail!("Tiempo de espera agotado al iniciar sesión con Google.");
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("");

                if !path.starts_with("/callback") {
                    let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                }

                let query = path.split_once('?').map(|(_, q)| q).unwrap_or("");
                let mut found_code: Option<String> = None;
                let mut found_state: Option<String> = None;
                let mut found_err: Option<String> = None;

                for pair in query.split('&') {
                    if let Some((k, v)) = pair.split_once('=') {
                        match k {
                            "code" => found_code = Some(urldecode(v)),
                            "state" => found_state = Some(urldecode(v)),
                            "error" => found_err = Some(urldecode(v)),
                            _ => {}
                        }
                    }
                }

                let (ok, html) = if let Some(ref e) = found_err {
                    (false, format!("<!doctype html><meta charset=utf-8><body style=\"background:#07090f;color:#e6edf7;font-family:sans-serif;display:grid;place-items:center;height:100vh;margin:0\"><div style=\"text-align:center\"><h2>No se pudo conectar</h2><p>{e}</p><p style=\"opacity:.7\">Puedes cerrar esta pestaña y volver a Light RGB.</p></div></body>"))
                } else if found_state.as_deref() != Some(state.as_str()) || found_code.is_none() {
                    (false, "<!doctype html><meta charset=utf-8><body style=\"background:#07090f;color:#e6edf7;font-family:sans-serif;display:grid;place-items:center;height:100vh;margin:0\"><div style=\"text-align:center\"><h2>Respuesta inválida</h2><p style=\"opacity:.7\">Puedes cerrar esta pestaña y volver a Light RGB.</p></div></body>".to_string())
                } else {
                    (true, "<!doctype html><meta charset=utf-8><body style=\"background:#07090f;color:#e6edf7;font-family:sans-serif;display:grid;place-items:center;height:100vh;margin:0\"><div style=\"text-align:center\"><h2 style=\"background:linear-gradient(90deg,#22d3ee,#a855f7,#ec4899);-webkit-background-clip:text;color:transparent\">Google Calendar conectado</h2><p style=\"opacity:.8\">Ya puedes cerrar esta pestaña y volver a Light RGB.</p></div></body>".to_string())
                };

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    html.len(),
                    html
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();

                if let Some(err) = found_err {
                    bail!("Google devolvió un error: {err}");
                }
                if !ok {
                    bail!("No se recibió un código válido de Google.");
                }
                break found_code.unwrap();
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => bail!("Error escuchando respuesta de Google: {e}"),
        }
    };

    let mut form = format!(
        "code={}&client_id={}&redirect_uri={}&grant_type=authorization_code",
        urlencoded(&code),
        urlencoded(client_id),
        urlencoded(&redirect_uri),
    );
    let secret = client_secret.trim();
    if !secret.is_empty() {
        form.push_str(&format!("&client_secret={}", urlencoded(secret)));
    }

    let resp = ureq::post("https://oauth2.googleapis.com/token")
        .set("Content-Type", "application/x-www-form-urlencoded")
        .timeout(std::time::Duration::from_secs(15))
        .send_string(&form)
        .map_err(|e| anyhow::anyhow!("Error intercambiando código de Google: {e}"))?;
    let val: serde_json::Value = resp.into_json()?;
    let access_token = val["access_token"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("Google no devolvió access_token"))?
        .to_string();
    let refresh_token = val["refresh_token"].as_str().map(|s| s.to_string());

    Ok((access_token, refresh_token))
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
    let local_off = format_offset(local_offset_secs());
    let has_tz = start_trimmed.ends_with('Z')
        || start_trimmed.get(19..).is_some_and(|r| r.starts_with('+') || r.starts_with('-'));
    let start_rfc = if has_tz {
        start_trimmed.to_string()
    } else if start_trimmed.len() == 16 {
        format!("{start_trimmed}:00{local_off}")
    } else if start_trimmed.len() == 19 {
        format!("{start_trimmed}{local_off}")
    } else {
        now_rfc3339_local()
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
