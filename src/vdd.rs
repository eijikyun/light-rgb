use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::process::Command;

#[derive(Debug, Clone, Serialize)]
pub struct VddStatus {
    pub installed: bool,
    pub enabled: bool,
    pub device_name: Option<String>,
    pub instance_id: Option<String>,
}

fn hidden_cmd(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd
}

/// Detecta si existe un Virtual Display Driver (MttVDD / Virtual Display Driver / Parsec VDD) en Windows
pub fn get_vdd_status() -> VddStatus {
    let ps = r#"
$d = Get-PnpDevice -Class Display -ErrorAction SilentlyContinue | Where-Object {
    $_.FriendlyName -match 'Virtual Display|MttVDD|IddSample|Parsec Virtual|Indirect Display' -or
    $_.InstanceId -match 'MTTVDD|IDDSAMPLE|VDD'
} | Select-Object -First 1
if ($d) {
    Write-Output "$($d.Status)|$($d.FriendlyName)|$($d.InstanceId)"
}
"#;

    let out = hidden_cmd("powershell")
        .args(["-NoProfile", "-Command", ps])
        .output();

    if let Ok(o) = out {
        let line = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if !line.is_empty() {
            let parts: Vec<&str> = line.splitn(3, '|').collect();
            if parts.len() == 3 {
                return VddStatus {
                    installed: true,
                    enabled: parts[0].eq_ignore_ascii_case("OK"),
                    device_name: Some(parts[1].to_string()),
                    instance_id: Some(parts[2].to_string()),
                };
            }
        }
    }

    VddStatus {
        installed: false,
        enabled: false,
        device_name: None,
        instance_id: None,
    }
}

/// Instala VirtualDrivers.Virtual-Display-Driver descargando el instalador oficial de GitHub
/// (evita el bloqueo de winget en contexto Administrador sobre paquetes de alcance de usuario)
pub fn install_vdd() -> Result<VddStatus> {
    let ps = r#"
$ErrorActionPreference = 'Stop'
$rel = Invoke-RestMethod -Uri 'https://api.github.com/repos/VirtualDrivers/Virtual-Display-Driver/releases/latest' -Headers @{'User-Agent'='LightRGB'}
$asset = $rel.assets | Where-Object { $_.name -match '\.exe$' -and $_.name -match 'Installer|Setup|VDD' } | Select-Object -First 1
if (-not $asset) {
    $asset = $rel.assets | Where-Object { $_.name -match '\.exe$|\.msi$' } | Select-Object -First 1
}
if (-not $asset) { throw 'No se encontró instalador compatible en la última release de Virtual-Display-Driver.' }
$dest = Join-Path $env:TEMP $asset.name
Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $dest -UseBasicParsing
if ($dest -match '\.msi$') {
    Start-Process 'msiexec.exe' -ArgumentList "/i `"$dest`" /qn /norestart" -Wait
} else {
    Start-Process -FilePath $dest -ArgumentList '/VERYSILENT /NORESTART /S' -Wait
}
"#;

    let out = hidden_cmd("powershell")
        .args(["-NoProfile", "-Command", ps])
        .output()
        .context("Error ejecutando instalador de Virtual Display Driver")?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("Error instalando Virtual Display Driver: {}", stderr.trim());
    }

    std::thread::sleep(std::time::Duration::from_millis(1800));
    Ok(get_vdd_status())
}

/// Activa o desactiva el monitor secundario virtual usando pnputil (requiere Admin)
pub fn toggle_vdd(enable: bool) -> Result<VddStatus> {
    let status = get_vdd_status();
    let Some(instance_id) = status.instance_id else {
        bail!("Virtual Display Driver no está instalado todavía.");
    };

    let verb = if enable {
        "/enable-device"
    } else {
        "/disable-device"
    };

    let out = hidden_cmd("pnputil")
        .args([verb, &instance_id])
        .output()
        .context("Error ejecutando pnputil")?;

    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stdout);
        bail!("pnputil falló al cambiar el monitor virtual: {}", msg.trim());
    }

    std::thread::sleep(std::time::Duration::from_millis(1200));
    Ok(get_vdd_status())
}
