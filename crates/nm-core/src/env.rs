use crate::error::{NmError, Result};
use crate::models::AppConfig;
use regex::Regex;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::process::Command;

#[derive(Debug, Clone)]
pub struct EnvContext {
    pub env_vars: HashMap<String, String>,
    pub home_dir: Option<PathBuf>,
    pub os: String,
    pub arch: String,
    pub config: AppConfig,
    pub npmrc_prefix_override: Option<PathBuf>,
    pub active_node_path: Option<PathBuf>,
    pub active_node_canonical: Option<PathBuf>,
    pub active_node_version: Option<String>,
}

impl EnvContext {
    pub async fn resolve(config: AppConfig) -> Self {
        #[allow(unused_mut)]
        let mut env_vars: HashMap<String, String> = std::env::vars().collect();

        // On macOS/Linux GUI launches, PATH / NVM_DIR / FNM_DIR are often missing.
        // Supplement from login shell with a short timeout; failure is non-fatal.
        #[cfg(unix)]
        {
            if let Some(shell_env) = read_unix_login_shell_env().await {
                for (k, v) in shell_env {
                    match k.as_str() {
                        "PATH" => {
                            let merged = merge_paths(&v, env_vars.get("PATH").map(String::as_str));
                            env_vars.insert(k, merged);
                        }
                        "NVM_DIR"
                        | "NVM_BIN"
                        | "FNM_DIR"
                        | "FNM_MULTISHELL_PATH"
                        | "HOMEBREW_PREFIX"
                        | "XDG_CONFIG_HOME"
                        | "XDG_DATA_HOME"
                        | "NPM_CONFIG_PREFIX" => {
                            env_vars.entry(k).or_insert(v);
                        }
                        _ => {
                            env_vars.entry(k).or_insert(v);
                        }
                    }
                }
            }
        }

        let home_dir = dirs::home_dir().or_else(|| env_vars.get("HOME").map(PathBuf::from));
        let npmrc_prefix_override = detect_npmrc_prefix(home_dir.as_deref(), &env_vars);

        let (active_node_path, active_node_canonical, active_node_version) =
            resolve_active_node(&env_vars).await;

        Self {
            env_vars,
            home_dir,
            os: current_os_name().to_string(),
            arch: std::env::consts::ARCH.to_string(),
            config,
            npmrc_prefix_override,
            active_node_path,
            active_node_canonical,
            active_node_version,
        }
    }

    pub fn from_custom(
        env_vars: HashMap<String, String>,
        home_dir: Option<PathBuf>,
        config: AppConfig,
    ) -> Self {
        let npmrc_prefix_override = detect_npmrc_prefix(home_dir.as_deref(), &env_vars);
        Self {
            env_vars,
            home_dir,
            os: current_os_name().to_string(),
            arch: std::env::consts::ARCH.to_string(),
            config,
            npmrc_prefix_override,
            active_node_path: None,
            active_node_canonical: None,
            active_node_version: None,
        }
    }

    pub fn var(&self, key: &str) -> Option<&str> {
        self.env_vars.get(key).map(String::as_str).filter(|s| !s.is_empty())
    }

    pub fn path_var(&self) -> Option<&str> {
        self.var("PATH").or_else(|| self.var("Path"))
    }
}

pub fn current_os_name() -> &'static str {
    std::env::consts::OS
}

#[cfg(unix)]
pub fn select_unix_login_shell(env_shell: Option<&str>) -> String {
    if let Some(s) = env_shell.map(str::trim).filter(|s| !s.is_empty()) {
        if Path::new(s).is_file() {
            return s.to_string();
        }
    }
    let candidates: &[&str] = if cfg!(target_os = "macos") {
        &["/bin/zsh", "/bin/bash", "/bin/sh"]
    } else {
        &["/bin/bash", "/usr/bin/bash", "/bin/zsh", "/bin/sh"]
    };
    for candidate in candidates {
        if Path::new(candidate).is_file() {
            return (*candidate).to_string();
        }
    }
    "/bin/sh".to_string()
}

#[cfg(unix)]
async fn read_unix_login_shell_env() -> Option<HashMap<String, String>> {
    let shell = select_unix_login_shell(std::env::var("SHELL").ok().as_deref());
    let script = r#"printf "__NM_ENV_START__\n"; env; printf "\n__NM_ENV_END__\n""#;

    // Try interactive login shell first (picks up ~/.bashrc / ~/.zshrc exports), then fall back
    // to non-interactive login shell if interactive rc hangs or fails on headless servers.
    let flag_attempts: &[&str] = if shell.ends_with("/sh") {
        &["-lc", "-c"]
    } else {
        &["-ilc", "-lc"]
    };

    for flag in flag_attempts {
        let mut cmd = Command::new(&shell);
        cmd.args([*flag, script])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());

        let Ok(Ok(output)) = tokio::time::timeout(Duration::from_millis(3000), cmd.output()).await
        else {
            continue;
        };

        if !output.status.success() {
            continue;
        }

        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(parsed) = parse_delimited_env(&text) {
            if !parsed.is_empty() {
                return Some(parsed);
            }
        }
    }

    None
}

pub fn parse_delimited_env(text: &str) -> Option<HashMap<String, String>> {
    let start_marker = "__NM_ENV_START__";
    let end_marker = "__NM_ENV_END__";
    let start = text.find(start_marker)? + start_marker.len();
    let rest = &text[start..];
    let end = rest.find(end_marker).unwrap_or(rest.len());
    let block = &rest[..end];

    let mut map = HashMap::new();
    for line in block.lines() {
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            if !key.is_empty() && !key.contains(char::is_whitespace) {
                map.insert(key.to_string(), v.to_string());
            }
        }
    }
    Some(map)
}

#[cfg(unix)]
fn merge_paths(primary: &str, secondary: Option<&str>) -> String {
    let mut seen = Vec::<PathBuf>::new();
    let mut push_paths = |raw: &str| {
        for p in std::env::split_paths(raw) {
            if !p.as_os_str().is_empty() && !seen.contains(&p) {
                seen.push(p);
            }
        }
    };
    push_paths(primary);
    if let Some(sec) = secondary {
        push_paths(sec);
    }
    std::env::join_paths(&seen)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|_| primary.to_string())
}

pub fn detect_npmrc_prefix(
    home_dir: Option<&Path>,
    env_vars: &HashMap<String, String>,
) -> Option<PathBuf> {
    // 1. Explicit `prefix=` in ~/.npmrc is always a real user configuration.
    if let Some(npmrc_path) = home_dir.map(|h| h.join(".npmrc")) {
        if let Ok(content) = std::fs::read_to_string(&npmrc_path) {
            if let Some(prefix) = parse_npmrc_prefix_str(&content, home_dir) {
                return Some(prefix);
            }
        }
    }

    // 2. Ignore `npm_config_prefix` automatically injected by `npm run ...` (e.g. `npm run tauri dev`).
    let inside_npm_lifecycle = env_vars.contains_key("npm_lifecycle_event")
        || env_vars.contains_key("npm_execpath")
        || env_vars.contains_key("npm_lifecycle_script");
    if inside_npm_lifecycle {
        return None;
    }

    if let Some(env_prefix) = env_vars
        .get("NPM_CONFIG_PREFIX")
        .or_else(|| env_vars.get("npm_config_prefix"))
        .filter(|s| !s.trim().is_empty())
    {
        let expanded = expand_tilde(env_prefix.trim(), home_dir);
        // Ignore prefixes pointing inside an nvm/fnm isolated version directory.
        let s = expanded.to_string_lossy();
        if s.contains("/versions/node/")
            || s.contains("\\versions\\node\\")
            || s.contains("/node-versions/")
            || s.contains("\\node-versions\\")
        {
            return None;
        }
        return Some(expanded);
    }

    None
}

pub fn parse_npmrc_prefix_str(content: &str, home_dir: Option<&Path>) -> Option<PathBuf> {
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if k.trim().eq_ignore_ascii_case("prefix") {
                let val = v.trim().trim_matches('"').trim_matches('\'');
                if !val.is_empty() {
                    return Some(expand_tilde(val, home_dir));
                }
            }
        }
    }
    None
}

pub fn expand_tilde(raw: &str, home_dir: Option<&Path>) -> PathBuf {
    if let Some(home) = home_dir {
        if raw == "~" {
            return home.to_path_buf();
        }
        if let Some(stripped) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
            return home.join(stripped);
        }
        if raw.contains("${HOME}") {
            return PathBuf::from(raw.replace("${HOME}", &home.to_string_lossy()));
        }
    }
    PathBuf::from(raw)
}

async fn resolve_active_node(
    env_vars: &HashMap<String, String>,
) -> (Option<PathBuf>, Option<PathBuf>, Option<String>) {
    let path_str = env_vars.get("PATH").or_else(|| env_vars.get("Path"));
    let node_path = path_str
        .and_then(|p| which::which_in("node", Some(p), ".").ok())
        .or_else(|| which::which("node").ok());

    let Some(node_bin) = node_path else {
        return (None, None, None);
    };

    let canonical = std::fs::canonicalize(&node_bin).ok();
    let version = query_node_version(&node_bin).await;
    (Some(node_bin), canonical, version)
}

pub async fn query_node_version(node_bin: &Path) -> Option<String> {
    let mut cmd = Command::new(node_bin);
    cmd.arg("-v")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    configure_no_window(&mut cmd);

    let out = tokio::time::timeout(Duration::from_secs(3), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if parse_semver_loose(&raw).is_some() {
        Some(normalize_version(&raw))
    } else {
        None
    }
}

pub fn configure_no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

pub fn prepend_path(existing: Option<&OsStr>, bin_dir: &Path) -> OsString {
    let mut paths = vec![bin_dir.to_path_buf()];
    if let Some(ex) = existing {
        for p in std::env::split_paths(ex) {
            if p != bin_dir && !p.as_os_str().is_empty() && !paths.contains(&p) {
                paths.push(p);
            }
        }
    }
    #[cfg(unix)]
    {
        for fallback in ["/usr/local/bin", "/usr/bin", "/bin"] {
            let fb = PathBuf::from(fallback);
            if !paths.contains(&fb) && fb.is_dir() {
                paths.push(fb);
            }
        }
    }
    std::env::join_paths(paths).unwrap_or_else(|_| bin_dir.as_os_str().to_os_string())
}

pub fn normalize_version(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('v') || trimmed.starts_with('V') {
        format!("v{}", &trimmed[1..])
    } else {
        format!("v{trimmed}")
    }
}

pub fn parse_semver_loose(raw: &str) -> Option<(u64, u64, u64)> {
    let s = raw.trim().trim_start_matches(['v', 'V']);
    let main = s.split(['-', '+']).next()?;
    let mut parts = main.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn validate_version_spec(raw: &str) -> Result<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^(v?\d+(\.\d+){0,2}(-[a-zA-Z0-9.-]+)?|lts/\*|lts/[a-zA-Z]+|node|latest)$")
            .unwrap()
    });
    let trimmed = raw.trim();
    if !re.is_match(trimmed) {
        return Err(NmError::InvalidVersion(raw.to_string()));
    }
    Ok(trimmed.to_string())
}

pub fn validate_package_name(name: &str) -> Result<()> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^(@[a-zA-Z0-9._-]+/)?[a-zA-Z0-9._-]+$").unwrap()
    });
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 214 || !re.is_match(trimmed) || trimmed.contains("..") {
        return Err(NmError::InvalidPackageSpec(name.to_string()));
    }
    Ok(())
}

pub fn validate_package_spec(spec: &str) -> Result<()> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^(@[a-zA-Z0-9._-]+/)?[a-zA-Z0-9._-]+(@[a-zA-Z0-9._^~*+-]+)?$").unwrap()
    });
    let trimmed = spec.trim();
    if trimmed.is_empty() || trimmed.len() > 260 || !re.is_match(trimmed) || trimmed.contains("..") {
        return Err(NmError::InvalidPackageSpec(spec.to_string()));
    }
    Ok(())
}

pub fn compute_dir_size(path: &Path) -> u64 {
    let mut total: u64 = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            // Skip symlinks to prevent double counting or cycles.
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            } else if meta.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    total
}

pub fn lts_codename_for_major(major: u64) -> Option<String> {
    let name = match major {
        16 => "Gallium",
        18 => "Hydrogen",
        20 => "Iron",
        22 => "Jod",
        24 => "Krypton",
        26 => "Lithium",
        _ => return None,
    };
    Some(name.to_string())
}
