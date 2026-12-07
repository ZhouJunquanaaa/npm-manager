use crate::env::EnvContext;
use crate::error::{NmError, Result};
use crate::models::{
    EnvironmentOverview, MirrorLatencyResult, MirrorStatusItem, MirrorStatusOverview, MirrorTarget,
    ProviderKind,
};
use std::collections::HashMap;
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const OFFICIAL_NPM_REGISTRY: &str = "https://registry.npmjs.org/";
pub const OFFICIAL_NODE_MIRROR: &str = "https://nodejs.org/dist";

#[cfg(unix)]
const NVM_BLOCK_START: &str = "# >>> npm-manager nvm mirror >>>";
#[cfg(unix)]
const NVM_BLOCK_END: &str = "# <<< npm-manager nvm mirror <<<";
#[cfg(unix)]
const FNM_BLOCK_START: &str = "# >>> npm-manager fnm mirror >>>";
#[cfg(unix)]
const FNM_BLOCK_END: &str = "# <<< npm-manager fnm mirror <<<";

pub fn validate_mirror_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(NmError::Other("镜像源地址不能为空".into()));
    }
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err(NmError::Other(format!(
            "镜像源地址必须以 http:// 或 https:// 开头: {trimmed}"
        )));
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c == '"' || c == '\'' || c == ';' || c == '`') {
        return Err(NmError::Other(format!("镜像源地址包含非法字符: {trimmed}")));
    }
    Ok(trimmed.to_string())
}

pub fn normalize_url_compare(url: &str) -> String {
    url.trim().trim_end_matches('/').to_ascii_lowercase()
}

pub fn detect_user_shell_rc(ctx: &EnvContext) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let _ = ctx;
        None
    }
    #[cfg(unix)]
    {
        let home = ctx.home_dir.as_ref()?;
        let shell = ctx
            .var("SHELL")
            .unwrap_or(if cfg!(target_os = "macos") {
                "/bin/zsh"
            } else {
                "/bin/bash"
            });
        if shell.ends_with("zsh") {
            Some(home.join(".zshrc"))
        } else if shell.ends_with("fish") {
            Some(home.join(".config").join("fish").join("config.fish"))
        } else if shell.ends_with("bash") {
            let bashrc = home.join(".bashrc");
            if bashrc.exists() || cfg!(target_os = "linux") {
                Some(bashrc)
            } else {
                Some(home.join(".bash_profile"))
            }
        } else {
            Some(home.join(".profile"))
        }
    }
}

pub fn parse_npmrc_registry(content: &str) -> Option<String> {
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if k.trim().eq_ignore_ascii_case("registry") {
                let val = v.trim().trim_matches('"').trim_matches('\'');
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

pub fn parse_npmrc_scoped_registries(content: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            if key.starts_with('@') && key.to_ascii_lowercase().ends_with(":registry") {
                let scope = &key[..key.len() - ":registry".len()];
                let val = v.trim().trim_matches('"').trim_matches('\'');
                if !val.is_empty() {
                    map.insert(scope.to_string(), val.to_string());
                }
            }
        }
    }
    map
}

pub fn update_npmrc_registry_str(existing: &str, new_registry: &str) -> String {
    let mut lines: Vec<String> = existing.lines().map(ToString::to_string).collect();
    let mut replaced = false;

    for line in &mut lines {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some((k, _)) = trimmed.split_once('=') {
            if k.trim().eq_ignore_ascii_case("registry") {
                *line = format!("registry={new_registry}");
                replaced = true;
            }
        }
    }

    if !replaced {
        lines.push(format!("registry={new_registry}"));
    }

    let mut out = lines.join("\n");
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

pub fn parse_shell_export_var(content: &str, var_name: &str) -> Option<String> {
    let mut found: Option<String> = None;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // POSIX/bash/zsh: export VAR="value" or VAR=value
        let stripped = line.strip_prefix("export ").map(str::trim).unwrap_or(line);
        if let Some((k, v)) = stripped.split_once('=') {
            if k.trim() == var_name {
                let val = v
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches('"')
                    .trim_matches('\'');
                if !val.is_empty() {
                    found = Some(val.to_string());
                }
            }
        }
        // Fish: set -gx VAR "value"
        if let Some(rest) = line.strip_prefix("set ") {
            let tokens: Vec<&str> = rest.split_whitespace().collect();
            if let Some(idx) = tokens.iter().position(|t| *t == var_name) {
                if let Some(val_token) = tokens.get(idx + 1) {
                    let val = val_token.trim_matches('"').trim_matches('\'');
                    if !val.is_empty() {
                        found = Some(val.to_string());
                    }
                }
            }
        }
    }
    found
}

pub fn upsert_managed_shell_block(
    existing: &str,
    start_marker: &str,
    end_marker: &str,
    replacement_body: Option<&str>,
) -> String {
    let mut output_lines: Vec<String> = Vec::new();
    let mut in_block = false;
    let mut replaced = false;

    for line in existing.lines() {
        if line.trim() == start_marker {
            in_block = true;
            if let Some(body) = replacement_body {
                output_lines.push(start_marker.to_string());
                for b in body.lines() {
                    output_lines.push(b.to_string());
                }
                output_lines.push(end_marker.to_string());
                replaced = true;
            }
            continue;
        }
        if in_block {
            if line.trim() == end_marker {
                in_block = false;
            }
            continue;
        }
        output_lines.push(line.to_string());
    }

    if !replaced {
        if let Some(body) = replacement_body {
            if !output_lines.is_empty()
                && !output_lines.last().is_some_and(|l| l.trim().is_empty())
            {
                output_lines.push(String::new());
            }
            output_lines.push(start_marker.to_string());
            for b in body.lines() {
                output_lines.push(b.to_string());
            }
            output_lines.push(end_marker.to_string());
        }
    }

    // Trim excessive trailing blank lines
    while output_lines.len() >= 2
        && output_lines.last().is_some_and(|l| l.trim().is_empty())
        && output_lines[output_lines.len() - 2].trim().is_empty()
    {
        output_lines.pop();
    }

    let mut result = output_lines.join("\n");
    if !result.is_empty() && !result.ends_with('\n') {
        result.push('\n');
    }
    result
}

pub fn update_nvm_windows_settings_mirror(existing: &str, node_mirror: Option<&str>) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut replaced = false;

    for raw_line in existing.lines() {
        let trimmed = raw_line.trim();
        if let Some((k, _)) = trimmed.split_once(':') {
            if k.trim().eq_ignore_ascii_case("node_mirror") {
                if let Some(url) = node_mirror {
                    lines.push(format!("node_mirror: {url}"));
                    replaced = true;
                }
                continue;
            }
        }
        lines.push(raw_line.to_string());
    }

    if !replaced {
        if let Some(url) = node_mirror {
            lines.push(format!("node_mirror: {url}"));
        }
    }

    let mut out = lines.join("\r\n");
    if !out.is_empty() {
        out.push_str("\r\n");
    }
    out
}

pub fn parse_nvm_windows_node_mirror(content: &str) -> Option<String> {
    for raw_line in content.lines() {
        if let Some((k, v)) = raw_line.trim().split_once(':') {
            if k.trim().eq_ignore_ascii_case("node_mirror") {
                let val = v.trim();
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

pub fn read_effective_npm_registry(ctx: &EnvContext) -> String {
    if let Some(home) = &ctx.home_dir {
        let npmrc = home.join(".npmrc");
        if let Ok(text) = std::fs::read_to_string(&npmrc) {
            if let Some(reg) = parse_npmrc_registry(&text) {
                return reg;
            }
        }
    }
    if let Some(cfg_reg) = ctx.config.npm_registry.as_deref().filter(|s| !s.trim().is_empty()) {
        return cfg_reg.to_string();
    }
    OFFICIAL_NPM_REGISTRY.to_string()
}

pub fn inspect_mirrors(ctx: &EnvContext, overview: &EnvironmentOverview) -> MirrorStatusOverview {
    let shell_rc = detect_user_shell_rc(ctx);
    let shell_rc_text = shell_rc
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();

    // 1. npm status
    let npmrc_path = ctx.home_dir.as_ref().map(|h| h.join(".npmrc"));
    let npmrc_registry = npmrc_path
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| parse_npmrc_registry(&t));

    let (npm_url, npm_src) = if let Some(reg) = npmrc_registry {
        (reg, "~/.npmrc 配置".to_string())
    } else if let Some(cfg_reg) = ctx.config.npm_registry.clone().filter(|s| !s.is_empty()) {
        (cfg_reg, "应用内设置".to_string())
    } else {
        (
            OFFICIAL_NPM_REGISTRY.to_string(),
            "默认官方源".to_string(),
        )
    };

    let npm = MirrorStatusItem {
        target: MirrorTarget::Npm,
        is_official_default: normalize_url_compare(&npm_url)
            == normalize_url_compare(OFFICIAL_NPM_REGISTRY),
        current_url: npm_url,
        source_description: npm_src,
        config_path: npmrc_path,
        detected_installed: !overview.versions.is_empty(),
        note: Some("修改后直接写入 ~/.npmrc 的 registry 字段，全局终端与本应用立即生效。".into()),
    };

    // 2. nvm status
    let nvm_provider = overview
        .providers
        .iter()
        .find(|p| p.kind == ProviderKind::Nvm);

    let nvm = if cfg!(windows) {
        let settings_path = nvm_provider.map(|p| p.root_dir.join("settings.txt"));
        let mirror_in_file = settings_path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| parse_nvm_windows_node_mirror(&t));
        let (url, src) = match mirror_in_file {
            Some(u) => (u, "nvm-windows settings.txt".to_string()),
            None => (OFFICIAL_NODE_MIRROR.to_string(), "默认官方源".to_string()),
        };
        MirrorStatusItem {
            target: MirrorTarget::Nvm,
            is_official_default: normalize_url_compare(&url)
                == normalize_url_compare(OFFICIAL_NODE_MIRROR),
            current_url: url,
            source_description: src,
            config_path: settings_path,
            detected_installed: nvm_provider.is_some(),
            note: Some("写入 nvm-windows 的 settings.txt (node_mirror)，立即生效。".into()),
        }
    } else {
        let rc_val = parse_shell_export_var(&shell_rc_text, "NVM_NODEJS_ORG_MIRROR");
        let env_val = ctx.var("NVM_NODEJS_ORG_MIRROR").map(ToString::to_string);
        let (url, src) = if let Some(u) = rc_val {
            (
                u,
                shell_rc
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| format!("~/{}", n.to_string_lossy()))
                    .unwrap_or_else(|| "Shell 配置文件".into()),
            )
        } else if let Some(u) = env_val {
            (u, "环境变量 NVM_NODEJS_ORG_MIRROR".to_string())
        } else {
            (OFFICIAL_NODE_MIRROR.to_string(), "默认官方源".to_string())
        };
        MirrorStatusItem {
            target: MirrorTarget::Nvm,
            is_official_default: normalize_url_compare(&url)
                == normalize_url_compare(OFFICIAL_NODE_MIRROR),
            current_url: url,
            source_description: src,
            config_path: shell_rc.clone(),
            detected_installed: nvm_provider.is_some(),
            note: Some(
                "通过环境变量 NVM_NODEJS_ORG_MIRROR 持久化写入 Shell 配置；本应用内立即生效，新开终端生效。"
                    .into(),
            ),
        }
    };

    // 3. fnm status
    let fnm_provider = overview
        .providers
        .iter()
        .find(|p| p.kind == ProviderKind::Fnm);

    let fnm = if cfg!(windows) {
        let env_val = ctx.var("FNM_NODE_DIST_MIRROR").map(ToString::to_string);
        let (url, src) = match env_val {
            Some(u) => (u, "Windows 用户环境变量 FNM_NODE_DIST_MIRROR".to_string()),
            None => (OFFICIAL_NODE_MIRROR.to_string(), "默认官方源".to_string()),
        };
        MirrorStatusItem {
            target: MirrorTarget::Fnm,
            is_official_default: normalize_url_compare(&url)
                == normalize_url_compare(OFFICIAL_NODE_MIRROR),
            current_url: url,
            source_description: src,
            config_path: None,
            detected_installed: fnm_provider.is_some(),
            note: Some("写入 Windows 用户环境变量 FNM_NODE_DIST_MIRROR，新开终端及本应用生效。".into()),
        }
    } else {
        let rc_val = parse_shell_export_var(&shell_rc_text, "FNM_NODE_DIST_MIRROR");
        let env_val = ctx.var("FNM_NODE_DIST_MIRROR").map(ToString::to_string);
        let (url, src) = if let Some(u) = rc_val {
            (
                u,
                shell_rc
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| format!("~/{}", n.to_string_lossy()))
                    .unwrap_or_else(|| "Shell 配置文件".into()),
            )
        } else if let Some(u) = env_val {
            (u, "环境变量 FNM_NODE_DIST_MIRROR".to_string())
        } else {
            (OFFICIAL_NODE_MIRROR.to_string(), "默认官方源".to_string())
        };
        MirrorStatusItem {
            target: MirrorTarget::Fnm,
            is_official_default: normalize_url_compare(&url)
                == normalize_url_compare(OFFICIAL_NODE_MIRROR),
            current_url: url,
            source_description: src,
            config_path: shell_rc.clone(),
            detected_installed: fnm_provider.is_some(),
            note: Some(
                "通过环境变量 FNM_NODE_DIST_MIRROR 持久化写入 Shell 配置；本应用内立即生效，新开终端生效。"
                    .into(),
            ),
        }
    };

    MirrorStatusOverview {
        npm,
        nvm,
        fnm,
        shell_rc_path: shell_rc,
    }
}

pub async fn apply_mirror_setting(
    target: MirrorTarget,
    raw_url: &str,
    ctx: &EnvContext,
    overview: &EnvironmentOverview,
) -> Result<String> {
    let url = validate_mirror_url(raw_url)?;
    match target {
        MirrorTarget::Npm => {
            let home = ctx
                .home_dir
                .as_ref()
                .ok_or_else(|| NmError::Other("无法定位用户主目录以写入 ~/.npmrc".into()))?;
            let npmrc_path = home.join(".npmrc");
            let existing = std::fs::read_to_string(&npmrc_path).unwrap_or_default();
            let updated = update_npmrc_registry_str(&existing, &url);
            std::fs::write(&npmrc_path, updated)?;
            Ok(url)
        }
        MirrorTarget::Nvm => {
            let is_official =
                normalize_url_compare(&url) == normalize_url_compare(OFFICIAL_NODE_MIRROR);
            #[cfg(windows)]
            {
                let nvm_prov = overview
                    .providers
                    .iter()
                    .find(|p| p.kind == ProviderKind::Nvm)
                    .ok_or_else(|| NmError::ProviderNotFound("未检测到 nvm-windows".into()))?;
                let settings_path = nvm_prov.root_dir.join("settings.txt");
                let existing = std::fs::read_to_string(&settings_path).unwrap_or_default();
                let clean = url.trim_end_matches('/');
                let updated = update_nvm_windows_settings_mirror(
                    &existing,
                    if is_official { None } else { Some(clean) },
                );
                std::fs::write(&settings_path, updated)?;
                Ok(url)
            }
            #[cfg(unix)]
            {
                let _ = overview;
                let rc_path = detect_user_shell_rc(ctx)
                    .ok_or_else(|| NmError::Other("无法确定当前用户的 Shell 配置文件路径".into()))?;
                write_shell_env_mirror(
                    &rc_path,
                    NVM_BLOCK_START,
                    NVM_BLOCK_END,
                    "NVM_NODEJS_ORG_MIRROR",
                    if is_official { None } else { Some(url.trim_end_matches('/')) },
                )?;
                Ok(url)
            }
        }
        MirrorTarget::Fnm => {
            let is_official =
                normalize_url_compare(&url) == normalize_url_compare(OFFICIAL_NODE_MIRROR);
            #[cfg(windows)]
            {
                let _ = overview;
                let mut cmd = tokio::process::Command::new("setx");
                crate::env::configure_no_window(&mut cmd);
                cmd.arg("FNM_NODE_DIST_MIRROR")
                    .arg(if is_official { "" } else { url.trim_end_matches('/') });
                let status = cmd.status().await?;
                if !status.success() {
                    return Err(NmError::CommandFailed {
                        command: "setx FNM_NODE_DIST_MIRROR".into(),
                        code: status.code(),
                        stderr: "写入 Windows 用户环境变量失败".into(),
                    });
                }
                Ok(url)
            }
            #[cfg(unix)]
            {
                let _ = overview;
                let rc_path = detect_user_shell_rc(ctx)
                    .ok_or_else(|| NmError::Other("无法确定当前用户的 Shell 配置文件路径".into()))?;
                write_shell_env_mirror(
                    &rc_path,
                    FNM_BLOCK_START,
                    FNM_BLOCK_END,
                    "FNM_NODE_DIST_MIRROR",
                    if is_official { None } else { Some(url.trim_end_matches('/')) },
                )?;
                Ok(url)
            }
        }
    }
}

#[cfg(unix)]
fn write_shell_env_mirror(
    rc_path: &Path,
    start_marker: &str,
    end_marker: &str,
    var_name: &str,
    value: Option<&str>,
) -> Result<()> {
    if let Some(parent) = rc_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let existing = std::fs::read_to_string(rc_path).unwrap_or_default();
    let is_fish = rc_path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().ends_with(".fish"));

    let body = value.map(|v| {
        if is_fish {
            format!("set -gx {var_name} \"{v}\"")
        } else {
            format!("export {var_name}=\"{v}\"")
        }
    });

    let updated = upsert_managed_shell_block(&existing, start_marker, end_marker, body.as_deref());
    std::fs::write(rc_path, updated)?;
    Ok(())
}

pub async fn probe_mirror_latencies(urls: Vec<String>) -> Vec<MirrorLatencyResult> {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .user_agent("npm-manager/0.1.0")
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return urls
                .into_iter()
                .map(|url| MirrorLatencyResult {
                    url,
                    ok: false,
                    latency_ms: None,
                    error: Some(e.to_string()),
                })
                .collect();
        }
    };

    let mut handles = Vec::with_capacity(urls.len());
    for url in urls {
        let cli = client.clone();
        handles.push(tokio::spawn(async move {
            let probe_url = build_probe_url(&url);
            let start = Instant::now();
            match cli.head(&probe_url).send().await {
                Ok(resp) if resp.status().is_success() || resp.status().is_redirection() => {
                    MirrorLatencyResult {
                        url,
                        ok: true,
                        latency_ms: Some(start.elapsed().as_millis() as u64),
                        error: None,
                    }
                }
                Ok(resp) => {
                    // Fallback to lightweight GET if HEAD is disallowed (405)
                    if resp.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED {
                        let start2 = Instant::now();
                        match cli.get(&probe_url).send().await {
                            Ok(r2) if r2.status().is_success() => MirrorLatencyResult {
                                url,
                                ok: true,
                                latency_ms: Some(start2.elapsed().as_millis() as u64),
                                error: None,
                            },
                            Ok(r2) => MirrorLatencyResult {
                                url,
                                ok: false,
                                latency_ms: None,
                                error: Some(format!("HTTP {}", r2.status().as_u16())),
                            },
                            Err(e) => MirrorLatencyResult {
                                url,
                                ok: false,
                                latency_ms: None,
                                error: Some(e.to_string()),
                            },
                        }
                    } else {
                        MirrorLatencyResult {
                            url,
                            ok: false,
                            latency_ms: None,
                            error: Some(format!("HTTP {}", resp.status().as_u16())),
                        }
                    }
                }
                Err(e) => MirrorLatencyResult {
                    url,
                    ok: false,
                    latency_ms: None,
                    error: Some(e.to_string()),
                },
            }
        }));
    }

    let mut results = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(res) = h.await {
            results.push(res);
        }
    }
    results
}

fn build_probe_url(raw: &str) -> String {
    let base = raw.trim().trim_end_matches('/');
    if base.contains("nodejs") || base.ends_with("/dist") || base.ends_with("/node") {
        format!("{base}/index.json")
    } else {
        format!("{base}/")
    }
}
