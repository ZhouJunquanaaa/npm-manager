use nm_core::env::{
    parse_delimited_env, parse_npmrc_prefix_str, parse_semver_loose, validate_package_name,
    validate_package_spec, validate_version_spec, EnvContext,
};
use nm_core::models::{AppConfig, MigrationVersionStrategy, ProviderKind};
use nm_core::npm::migrator::{format_migration_spec, plan_migration};
use nm_core::npm::scanner::scan_node_modules;
use nm_core::providers::brew::BrewProvider;
use nm_core::providers::fnm::FnmProvider;
use nm_core::providers::nvm_unix::{resolve_nvm_default_version, NvmUnixProvider};
use nm_core::providers::nvm_win::NvmWindowsProvider;
use nm_core::providers::{strip_ansi, DiscoveryRegistry};
use nm_core::remote::nodejs::parse_node_index_json;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn write_pkg(node_modules: &Path, rel_dir: &str, pkg_json: &str) {
    let dir = node_modules.join(rel_dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("package.json"), pkg_json).unwrap();
}

#[test]
fn test_nvm_unix_discovery_aliases_and_packages() {
    let tmp = TempDir::new().unwrap();
    let nvm_root = tmp.path().join(".nvm");
    fs::create_dir_all(&nvm_root).unwrap();
    fs::write(nvm_root.join("nvm.sh"), "#!/bin/sh\n").unwrap();

    // Create two Node versions: v20.20.2 and v22.23.2
    for ver in ["v20.20.2", "v22.23.2"] {
        let ver_dir = nvm_root.join("versions").join("node").join(ver);
        fs::create_dir_all(ver_dir.join("bin")).unwrap();
        fs::write(ver_dir.join("bin").join("node"), "").unwrap();
        fs::write(ver_dir.join("bin").join("npm"), "").unwrap();
        let npm_cli = ver_dir
            .join("lib")
            .join("node_modules")
            .join("npm")
            .join("bin");
        fs::create_dir_all(&npm_cli).unwrap();
        fs::write(npm_cli.join("npm-cli.js"), "").unwrap();
        write_pkg(
            &ver_dir.join("lib").join("node_modules"),
            "npm",
            r#"{"name":"npm","version":"10.9.0","bin":{"npm":"bin/npm-cli.js","npx":"bin/npx-cli.js"}}"#,
        );
    }

    // Add user packages (normal + scoped) to v20.20.2
    let v20_mods = nvm_root
        .join("versions")
        .join("node")
        .join("v20.20.2")
        .join("lib")
        .join("node_modules");
    write_pkg(
        &v20_mods,
        "typescript",
        r#"{"name":"typescript","version":"5.7.2","description":"TypeScript compiler","bin":{"tsc":"bin/tsc","tsserver":"bin/tsserver"}}"#,
    );
    write_pkg(
        &v20_mods,
        "@anthropic-ai/claude-code",
        r#"{"name":"@anthropic-ai/claude-code","version":"1.2.3","bin":"cli.js"}"#,
    );
    write_pkg(
        &v20_mods,
        "pnpm",
        r#"{"name":"pnpm","version":"10.1.0","bin":{"pnpm":"bin/pnpm.cjs"}}"#,
    );

    // Also install pnpm on v22.23.2 so migration planner detects already-installed package
    let v22_mods = nvm_root
        .join("versions")
        .join("node")
        .join("v22.23.2")
        .join("lib")
        .join("node_modules");
    write_pkg(
        &v22_mods,
        "pnpm",
        r#"{"name":"pnpm","version":"10.2.0","bin":{"pnpm":"bin/pnpm.cjs"}}"#,
    );

    // Test partial major alias ("22" -> v22.23.2)
    fs::create_dir_all(nvm_root.join("alias")).unwrap();
    fs::write(nvm_root.join("alias").join("default"), "22\n").unwrap();

    let detected = NvmUnixProvider::detect_at_dir(&nvm_root).expect("should detect nvm");
    assert_eq!(detected.kind, ProviderKind::Nvm);
    assert!(detected.executable_path.is_some());

    let versions = NvmUnixProvider::scan_versions_in_dir(&nvm_root, None).unwrap();
    assert_eq!(versions.len(), 2);

    let v22 = versions.iter().find(|v| v.version == "v22.23.2").unwrap();
    let v20 = versions.iter().find(|v| v.version == "v20.20.2").unwrap();
    assert!(v22.is_default, "alias '22' should resolve to v22.23.2");
    assert!(!v20.is_default);
    assert_eq!(v20.package_count, 3);
    assert_eq!(v20.total_package_count, 4);
    assert_eq!(v22.package_count, 1);

    // Test nested LTS alias chain (on Unix also verify literal `lts/*` alias file;
    // Windows forbids `*` in filenames so test `lts/iron` directly cross-platform)
    fs::create_dir_all(nvm_root.join("alias").join("lts")).unwrap();
    fs::write(nvm_root.join("alias").join("lts").join("iron"), "v20.20.2\n").unwrap();
    fs::write(nvm_root.join("alias").join("default"), "lts/iron\n").unwrap();
    let resolved = resolve_nvm_default_version(&nvm_root, &versions);
    assert_eq!(resolved.as_deref(), Some("v20.20.2"));

    #[cfg(unix)]
    {
        fs::write(nvm_root.join("alias").join("default"), "lts/*\n").unwrap();
        fs::write(nvm_root.join("alias").join("lts").join("*"), "lts/iron\n").unwrap();
        let resolved_star = resolve_nvm_default_version(&nvm_root, &versions);
        assert_eq!(resolved_star.as_deref(), Some("v20.20.2"));
    }

    // Verify package scanning details (scoped + single bin string + map bins + builtin)
    let pkgs = scan_node_modules(&v20_mods);
    let claude = pkgs.iter().find(|p| p.name == "@anthropic-ai/claude-code").unwrap();
    assert!(claude.is_scoped);
    assert!(!claude.is_builtin);
    assert_eq!(claude.bins, vec!["claude-code"]);

    let ts = pkgs.iter().find(|p| p.name == "typescript").unwrap();
    assert_eq!(ts.bins, vec!["tsc", "tsserver"]);

    let npm = pkgs.iter().find(|p| p.name == "npm").unwrap();
    assert!(npm.is_builtin);

    // Verify migration plan from v20 -> v22
    let plan = plan_migration(v20, v22);
    assert!(plan.warnings.is_empty());
    let plan_ts = plan.items.iter().find(|i| i.name == "typescript").unwrap();
    assert!(plan_ts.recommended_selected);
    assert!(plan_ts.target_version.is_none());

    let plan_pnpm = plan.items.iter().find(|i| i.name == "pnpm").unwrap();
    assert!(!plan_pnpm.recommended_selected);
    assert_eq!(plan_pnpm.target_version.as_deref(), Some("10.2.0"));

    let plan_npm = plan.items.iter().find(|i| i.name == "npm").unwrap();
    assert!(!plan_npm.recommended_selected);
    assert!(plan_npm.is_builtin);
}

#[test]
fn test_nvm_windows_layout_and_settings() {
    let tmp = TempDir::new().unwrap();
    let nvm_home = tmp.path().join("nvm-win");
    fs::create_dir_all(&nvm_home).unwrap();
    fs::write(nvm_home.join("nvm.exe"), "").unwrap();
    fs::write(
        nvm_home.join("settings.txt"),
        "root: C:\\nvm\r\npath: C:\\Program Files\\nodejs\r\narch: 64\r\n",
    )
    .unwrap();

    let parsed = NvmWindowsProvider::parse_settings_txt(
        &fs::read_to_string(nvm_home.join("settings.txt")).unwrap(),
    );
    assert_eq!(
        parsed.root.unwrap().to_string_lossy(),
        r"C:\nvm"
    );
    assert_eq!(
        parsed.symlink_path.unwrap().to_string_lossy(),
        r"C:\Program Files\nodejs"
    );

    let v22 = nvm_home.join("v22.14.0");
    fs::create_dir_all(v22.join("node_modules")).unwrap();
    fs::write(v22.join("node.exe"), "").unwrap();
    fs::write(v22.join("npm.cmd"), "").unwrap();
    write_pkg(
        &v22.join("node_modules"),
        "yarn",
        r#"{"name":"yarn","version":"1.22.22","bin":{"yarn":"bin/yarn.js"}}"#,
    );

    let versions = NvmWindowsProvider::scan_versions_in_dir(&nvm_home, None, None).unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].version, "v22.14.0");
    assert_eq!(versions[0].package_count, 1);
}

#[test]
fn test_fnm_unix_and_windows_layouts() {
    let tmp = TempDir::new().unwrap();

    // Unix fnm layout
    let fnm_unix = tmp.path().join("fnm-unix");
    let inst_u = fnm_unix
        .join("node-versions")
        .join("v24.1.0")
        .join("installation");
    fs::create_dir_all(inst_u.join("bin")).unwrap();
    fs::write(inst_u.join("bin").join("node"), "").unwrap();
    write_pkg(
        &inst_u.join("lib").join("node_modules"),
        "tsx",
        r#"{"name":"tsx","version":"4.19.0","bin":{"tsx":"dist/cli.mjs"}}"#,
    );
    let versions_u = FnmProvider::scan_versions_in_dir(&fnm_unix, false, None).unwrap();
    assert_eq!(versions_u.len(), 1);
    assert_eq!(versions_u[0].id, "fnm:v24.1.0");
    assert_eq!(versions_u[0].package_count, 1);

    // Windows fnm layout
    let fnm_win = tmp.path().join("fnm-win");
    let inst_w = fnm_win
        .join("node-versions")
        .join("v22.12.0")
        .join("installation");
    fs::create_dir_all(&inst_w).unwrap();
    fs::write(inst_w.join("node.exe"), "").unwrap();
    write_pkg(
        &inst_w.join("node_modules"),
        "vite",
        r#"{"name":"vite","version":"6.0.0"}"#,
    );
    let versions_w = FnmProvider::scan_versions_in_dir(&fnm_win, true, None).unwrap();
    assert_eq!(versions_w.len(), 1);
    assert_eq!(versions_w[0].id, "fnm:v22.12.0");
    assert_eq!(versions_w[0].package_count, 1);
}

#[test]
fn test_brew_cellar_and_shared_prefix() {
    let tmp = TempDir::new().unwrap();
    let prefix = tmp.path().join("homebrew");
    fs::create_dir_all(prefix.join("bin")).unwrap();
    fs::write(prefix.join("bin").join("brew"), "").unwrap();

    // Shared global node_modules under <prefix>/lib/node_modules
    let shared_mods = prefix.join("lib").join("node_modules");
    write_pkg(
        &shared_mods,
        "eslint",
        r#"{"name":"eslint","version":"9.20.0"}"#,
    );

    // Keg: Cellar/node@22/22.14.0_1
    let keg = prefix.join("Cellar").join("node@22").join("22.14.0_1");
    fs::create_dir_all(keg.join("bin")).unwrap();
    fs::write(keg.join("bin").join("node"), "").unwrap();
    let keg_npm_dir = keg.join("lib").join("node_modules").join("npm");
    fs::create_dir_all(&keg_npm_dir).unwrap();
    fs::write(
        keg_npm_dir.join("npmrc"),
        format!("prefix = {}\n", prefix.display()),
    )
    .unwrap();

    let detected = BrewProvider::detect_at_prefix(&prefix).expect("should detect brew");
    assert_eq!(detected.kind, ProviderKind::Brew);

    let versions = BrewProvider::scan_versions_in_prefix(&prefix, None).unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].version, "v22.14.0");
    assert_eq!(versions[0].formula_name.as_deref(), Some("node@22"));
    assert!(versions[0].is_shared_global_prefix);
    assert_eq!(versions[0].package_count, 1);
}

#[test]
fn test_validation_and_parsers() {
    // Version spec validation
    assert!(validate_version_spec("v22.14.0").is_ok());
    assert!(validate_version_spec("22").is_ok());
    assert!(validate_version_spec("lts/*").is_ok());
    assert!(validate_version_spec("v22.0.0; rm -rf /").is_err());
    assert!(validate_version_spec("$(whoami)").is_err());

    // Package spec validation
    assert!(validate_package_name("typescript").is_ok());
    assert!(validate_package_name("@anthropic-ai/claude-code").is_ok());
    assert!(validate_package_name("pkg && echo hi").is_err());
    assert!(validate_package_spec("@scope/pkg@1.2.3").is_ok());
    assert!(validate_package_spec("pkg@latest").is_ok());
    assert!(validate_package_spec("../evil").is_err());

    // SemVer parser
    assert_eq!(parse_semver_loose("v26.14.0"), Some((26, 14, 0)));
    assert_eq!(parse_semver_loose("20.18.1-rc.1"), Some((20, 18, 1)));
    assert_eq!(parse_semver_loose("invalid"), None);

    // Migration spec formatting
    assert_eq!(
        format_migration_spec("typescript", "5.5.0", MigrationVersionStrategy::Latest),
        "typescript@latest"
    );
    assert_eq!(
        format_migration_spec("typescript", "5.5.0", MigrationVersionStrategy::Exact),
        "typescript@5.5.0"
    );

    // npmrc prefix parsing
    let home = Path::new("/Users/tester");
    let prefix = parse_npmrc_prefix_str("# comment\nprefix=~/.npm-global\n", Some(home));
    assert_eq!(prefix.unwrap(), Path::new("/Users/tester/.npm-global"));

    // ANSI strip & env delimiter parse
    assert_eq!(strip_ansi("\x1b[32mInstalled\x1b[0m v22"), "Installed v22");
    let env_map = parse_delimited_env(
        "motd noise\n__NM_ENV_START__\nNVM_DIR=/Users/a/.nvm\nPATH=/usr/bin\n__NM_ENV_END__\n",
    )
    .unwrap();
    assert_eq!(env_map.get("NVM_DIR").map(String::as_str), Some("/Users/a/.nvm"));
}

#[test]
fn test_parse_remote_node_index_json() {
    let sample = r#"[
        {"version":"v24.1.0","date":"2026-05-01","files":["osx-arm64-tar","win-x64-zip","linux-x64"],"npm":"11.3.0","v8":"13.6","lts":false,"security":false},
        {"version":"v22.15.0","date":"2026-04-20","files":["osx-arm64-tar","win-x64-zip","linux-x64"],"npm":"10.9.2","v8":"12.4","lts":"Jod","security":true}
    ]"#;
    let releases = parse_node_index_json(sample).unwrap();
    assert_eq!(releases.len(), 2);
    assert_eq!(releases[0].version, "v24.1.0");
    assert!(releases[0].lts.is_none());
    assert_eq!(releases[1].lts.as_deref(), Some("Jod"));
    assert!(releases[1].security);
}

#[tokio::test]
async fn test_discovery_registry_smoke_on_host() {
    let ctx = EnvContext::resolve(AppConfig::default()).await;
    let registry = DiscoveryRegistry::new();
    let overview = registry.discover_environment(&ctx).await;
    // Smoke check: discovery completes without panicking and produces valid OS info
    assert!(!overview.os.is_empty());
    assert!(!overview.arch.is_empty());
}

#[cfg(unix)]
#[test]
fn test_symlink_package_detection_and_migration_skip() {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new().unwrap();
    let local_dev_pkg = tmp.path().join("my-local-cli");
    fs::create_dir_all(&local_dev_pkg).unwrap();
    fs::write(
        local_dev_pkg.join("package.json"),
        r#"{"name":"my-local-cli","version":"0.1.0","bin":{"mycli":"index.js"}}"#,
    )
    .unwrap();

    let nvm_root = tmp.path().join(".nvm");
    for ver in ["v20.10.0", "v22.10.0"] {
        let ver_dir = nvm_root.join("versions").join("node").join(ver);
        fs::create_dir_all(ver_dir.join("bin")).unwrap();
        fs::write(ver_dir.join("bin").join("node"), "").unwrap();
        fs::create_dir_all(ver_dir.join("lib").join("node_modules")).unwrap();
    }

    let v20_mods = nvm_root
        .join("versions")
        .join("node")
        .join("v20.10.0")
        .join("lib")
        .join("node_modules");
    symlink(&local_dev_pkg, v20_mods.join("my-local-cli")).unwrap();

    let pkgs = scan_node_modules(&v20_mods);
    assert_eq!(pkgs.len(), 1);
    assert!(pkgs[0].is_symlink);
    assert_eq!(pkgs[0].symlink_target.as_deref(), Some(local_dev_pkg.as_path()));

    let versions = NvmUnixProvider::scan_versions_in_dir(&nvm_root, None).unwrap();
    let v20 = versions.iter().find(|v| v.version == "v20.10.0").unwrap();
    let v22 = versions.iter().find(|v| v.version == "v22.10.0").unwrap();

    let plan = plan_migration(v20, v22);
    assert_eq!(plan.items.len(), 1);
    assert!(plan.items[0].is_symlink);
    assert!(!plan.items[0].recommended_selected);
    assert!(plan.items[0]
        .skip_reason
        .as_deref()
        .unwrap()
        .contains("npm link"));
}

#[test]
fn test_shared_prefix_migration_warning() {
    let tmp = TempDir::new().unwrap();
    let shared_prefix = tmp.path().join("shared-npm");
    fs::create_dir_all(shared_prefix.join("lib").join("node_modules")).unwrap();

    let nvm_root = tmp.path().join(".nvm");
    for ver in ["v20.10.0", "v22.10.0"] {
        let ver_dir = nvm_root.join("versions").join("node").join(ver);
        fs::create_dir_all(ver_dir.join("bin")).unwrap();
        fs::write(ver_dir.join("bin").join("node"), "").unwrap();
    }

    let versions =
        NvmUnixProvider::scan_versions_in_dir(&nvm_root, Some(&shared_prefix)).unwrap();
    assert_eq!(versions.len(), 2);
    assert!(versions[0].is_shared_global_prefix);

    let v20 = versions.iter().find(|v| v.version == "v20.10.0").unwrap();
    let v22 = versions.iter().find(|v| v.version == "v22.10.0").unwrap();
    let plan = plan_migration(v20, v22);
    assert!(plan.warnings.iter().any(|w| w.contains("共享同一个")));
}

#[test]
fn test_detect_npmrc_prefix_ignores_npm_run_injected_prefix() {
    use nm_core::env::detect_npmrc_prefix;
    use std::collections::HashMap;

    let tmp = TempDir::new().unwrap();

    // Case 1: `npm run tauri dev` injects `npm_config_prefix` + `npm_lifecycle_event`
    let mut env_npm_run = HashMap::new();
    env_npm_run.insert(
        "npm_config_prefix".to_string(),
        "/Users/test/.nvm/versions/node/v26.14.0".to_string(),
    );
    env_npm_run.insert("npm_lifecycle_event".to_string(), "tauri".to_string());
    assert_eq!(detect_npmrc_prefix(Some(tmp.path()), &env_npm_run), None);

    // Case 2: Genuine custom NPM_CONFIG_PREFIX outside npm lifecycle is still detected
    let mut env_custom = HashMap::new();
    env_custom.insert("NPM_CONFIG_PREFIX".to_string(), "/opt/my-npm-global".to_string());
    assert_eq!(
        detect_npmrc_prefix(Some(tmp.path()), &env_custom),
        Some(std::path::PathBuf::from("/opt/my-npm-global"))
    );

    // Case 3: Explicit `prefix=` in ~/.npmrc is always detected
    fs::write(tmp.path().join(".npmrc"), "prefix=~/.npm-global\n").unwrap();
    assert_eq!(
        detect_npmrc_prefix(Some(tmp.path()), &env_npm_run),
        Some(tmp.path().join(".npm-global"))
    );
}

#[test]
fn test_mirror_config_editors_and_parsers() {
    use nm_core::mirrors::{
        parse_npmrc_registry, parse_npmrc_scoped_registries, parse_nvm_windows_node_mirror,
        parse_shell_export_var, update_npmrc_registry_str, update_nvm_windows_settings_mirror,
        upsert_managed_shell_block, validate_mirror_url,
    };

    // URL validation
    assert!(validate_mirror_url("https://registry.npmmirror.com/").is_ok());
    assert!(validate_mirror_url("ftp://bad.example.com").is_err());
    assert!(validate_mirror_url("https://ok.com; rm -rf /").is_err());

    // ~/.npmrc preserves unrelated lines & auth tokens while updating registry
    let orig_npmrc = "//registry.npmjs.org/:_authToken=secret\n@myorg:registry=https://npm.myorg.dev/\nregistry=https://registry.npmjs.org/\n";
    assert_eq!(
        parse_npmrc_registry(orig_npmrc).as_deref(),
        Some("https://registry.npmjs.org/")
    );
    let scoped = parse_npmrc_scoped_registries(orig_npmrc);
    assert_eq!(
        scoped.get("@myorg").map(String::as_str),
        Some("https://npm.myorg.dev/")
    );

    let updated_npmrc = update_npmrc_registry_str(orig_npmrc, "https://registry.npmmirror.com/");
    assert!(updated_npmrc.contains("//registry.npmjs.org/:_authToken=secret"));
    assert!(updated_npmrc.contains("@myorg:registry=https://npm.myorg.dev/"));
    assert_eq!(
        parse_npmrc_registry(&updated_npmrc).as_deref(),
        Some("https://registry.npmmirror.com/")
    );

    // Managed shell block idempotent upsert & clean removal
    let rc_orig = "export PATH=\"$HOME/bin:$PATH\"\n";
    let rc_with_nvm = upsert_managed_shell_block(
        rc_orig,
        "# >>> npm-manager nvm mirror >>>",
        "# <<< npm-manager nvm mirror <<<",
        Some("export NVM_NODEJS_ORG_MIRROR=\"https://npmmirror.com/mirrors/node\""),
    );
    assert_eq!(
        parse_shell_export_var(&rc_with_nvm, "NVM_NODEJS_ORG_MIRROR").as_deref(),
        Some("https://npmmirror.com/mirrors/node")
    );
    let rc_updated = upsert_managed_shell_block(
        &rc_with_nvm,
        "# >>> npm-manager nvm mirror >>>",
        "# <<< npm-manager nvm mirror <<<",
        Some("export NVM_NODEJS_ORG_MIRROR=\"https://mirrors.tuna.tsinghua.edu.cn/nodejs-release\""),
    );
    assert_eq!(
        rc_updated.matches("# >>> npm-manager nvm mirror >>>").count(),
        1
    );
    assert_eq!(
        parse_shell_export_var(&rc_updated, "NVM_NODEJS_ORG_MIRROR").as_deref(),
        Some("https://mirrors.tuna.tsinghua.edu.cn/nodejs-release")
    );
    let rc_removed = upsert_managed_shell_block(
        &rc_updated,
        "# >>> npm-manager nvm mirror >>>",
        "# <<< npm-manager nvm mirror <<<",
        None,
    );
    assert!(parse_shell_export_var(&rc_removed, "NVM_NODEJS_ORG_MIRROR").is_none());
    assert!(rc_removed.contains("export PATH=\"$HOME/bin:$PATH\""));

    // Fish shell export parsing
    assert_eq!(
        parse_shell_export_var(
            "set -gx FNM_NODE_DIST_MIRROR \"https://npmmirror.com/mirrors/node\"\n",
            "FNM_NODE_DIST_MIRROR"
        )
        .as_deref(),
        Some("https://npmmirror.com/mirrors/node")
    );

    // nvm-windows settings.txt node_mirror
    let win_settings = "root: C:\\nvm\r\npath: C:\\Program Files\\nodejs\r\n";
    let win_updated =
        update_nvm_windows_settings_mirror(win_settings, Some("https://npmmirror.com/mirrors/node"));
    assert_eq!(
        parse_nvm_windows_node_mirror(&win_updated).as_deref(),
        Some("https://npmmirror.com/mirrors/node")
    );
    let win_cleared = update_nvm_windows_settings_mirror(&win_updated, None);
    assert!(parse_nvm_windows_node_mirror(&win_cleared).is_none());
}

#[test]
fn test_npm_update_classification_and_encoding() {
    use nm_core::models::UpdateKind;
    use nm_core::npm::updates::{classify_update, encode_package_for_registry};

    assert_eq!(
        encode_package_for_registry("@anthropic-ai/claude-code"),
        "@anthropic-ai%2Fclaude-code"
    );
    assert_eq!(encode_package_for_registry("pnpm"), "pnpm");

    assert_eq!(classify_update("12.15.0", "12.15.0"), (false, UpdateKind::UpToDate));
    assert_eq!(classify_update("12.26.0", "12.15.0"), (false, UpdateKind::UpToDate));
    assert_eq!(classify_update("12.15.0", "12.15.3"), (true, UpdateKind::Patch));
    assert_eq!(classify_update("12.15.0", "12.26.0"), (true, UpdateKind::Minor));
    assert_eq!(classify_update("11.9.0", "12.0.0"), (true, UpdateKind::Major));
    assert_eq!(
        classify_update("0.2.3-alpha.4", "0.2.3-alpha.5"),
        (true, UpdateKind::Prerelease)
    );

    use nm_core::npm::updates::extract_latest_version_from_packument;
    let standard = serde_json::json!({"dist-tags": {"latest": "2.1.340", "next": "2.2.0-beta.1"}});
    assert_eq!(
        extract_latest_version_from_packument(&standard).as_deref(),
        Some("2.1.340")
    );
    let single_doc = serde_json::json!({"version": "1.5.0"});
    assert_eq!(
        extract_latest_version_from_packument(&single_doc).as_deref(),
        Some("1.5.0")
    );
    let prerelease_only =
        serde_json::json!({"dist-tags": {"alpha": "0.2.3-alpha.4", "canary": "0.2.4-alpha.1"}});
    assert_eq!(
        extract_latest_version_from_packument(&prerelease_only).as_deref(),
        Some("0.2.4-alpha.1")
    );
}

#[test]
fn test_npm_multi_dist_tags_extraction_channel_awareness_and_specs() {
    use nm_core::models::UpdateKind;
    use nm_core::npm::updates::{
        build_package_update_info, extract_dist_tags_from_packument, format_upgrade_spec,
        read_installed_package_version,
    };

    // Packument with multiple dist-tags (e.g. dsh: latest, next, alpha + custom tags)
    let dsh_packument = serde_json::json!({
        "dist-tags": {
            "alpha": "2.0.0-alpha.5",
            "legacy-v0": "0.9.4",
            "latest": "1.2.0",
            "next": "1.3.0-next.2",
            "v1-lts": "1.1.9"
        }
    });
    let fetched = extract_dist_tags_from_packument(&dsh_packument).expect("should parse dist-tags");
    assert_eq!(fetched.latest_version, "1.2.0");
    let tag_names: Vec<&str> = fetched.tags.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(tag_names, vec!["latest", "next", "alpha", "v1-lts", "legacy-v0"]);

    // Case 1: Installed 1.1.0 (older than latest) -> latest recommended, all 3 main tags have updates
    let info_old = build_package_update_info("dsh", "1.1.0", &fetched);
    assert!(info_old.has_update);
    assert_eq!(info_old.recommended_tag.as_deref(), Some("latest"));
    assert_eq!(info_old.update_kind, UpdateKind::Minor);
    assert_eq!(info_old.dist_tags.len(), 5);
    assert!(info_old.dist_tags[0].has_update && !info_old.dist_tags[0].is_current);
    assert!(info_old.dist_tags[1].has_update);
    assert!(info_old.dist_tags[2].has_update);

    // Case 2: Installed 1.2.0 (matches latest) -> stable up-to-date, but next & alpha expose updates
    let info_latest = build_package_update_info("dsh", "1.2.0", &fetched);
    assert!(!info_latest.has_update);
    assert_eq!(info_latest.recommended_tag.as_deref(), Some("latest"));
    assert!(info_latest.dist_tags[0].is_current && !info_latest.dist_tags[0].has_update);
    assert!(info_latest.dist_tags[1].has_update && info_latest.dist_tags[1].tag == "next");
    assert!(info_latest.dist_tags[2].has_update && info_latest.dist_tags[2].tag == "alpha");

    // Case 3: Installed 2.0.0-alpha.3 -> tracks alpha channel and recommends alpha (2.0.0-alpha.5)
    let info_alpha_old = build_package_update_info("dsh", "2.0.0-alpha.3", &fetched);
    assert!(info_alpha_old.has_update);
    assert_eq!(info_alpha_old.recommended_tag.as_deref(), Some("alpha"));
    assert_eq!(info_alpha_old.update_kind, UpdateKind::Prerelease);
    let alpha_tag = info_alpha_old.dist_tags.iter().find(|t| t.tag == "alpha").unwrap();
    assert!(alpha_tag.has_update && !alpha_tag.is_current);

    // Case 4: Installed 2.0.0-alpha.5 -> up-to-date on alpha channel, alpha marked current
    let info_alpha_cur = build_package_update_info("dsh", "2.0.0-alpha.5", &fetched);
    assert!(!info_alpha_cur.has_update);
    assert_eq!(info_alpha_cur.recommended_tag.as_deref(), Some("alpha"));
    let alpha_cur = info_alpha_cur.dist_tags.iter().find(|t| t.tag == "alpha").unwrap();
    assert!(alpha_cur.is_current && !alpha_cur.has_update);

    // Case 5: Prerelease graduated to stable latest (2.0.0 >= 2.0.0-alpha.5)
    let graduated = extract_dist_tags_from_packument(&serde_json::json!({
        "dist-tags": {
            "latest": "2.0.0",
            "alpha": "2.0.0-alpha.5"
        }
    }))
    .unwrap();
    let info_grad = build_package_update_info("dsh", "2.0.0-alpha.3", &graduated);
    assert!(info_grad.has_update);
    assert_eq!(info_grad.recommended_tag.as_deref(), Some("latest"));

    // Upgrade spec formatting
    assert_eq!(
        format_upgrade_spec("dsh", None),
        ("latest".to_string(), "dsh@latest".to_string())
    );
    assert_eq!(
        format_upgrade_spec("dsh", Some("alpha")),
        ("alpha".to_string(), "dsh@alpha".to_string())
    );
    assert_eq!(
        format_upgrade_spec("@scope/tool", Some("next")),
        ("next".to_string(), "@scope/tool@next".to_string())
    );

    // Reading installed version from disk (normal & scoped)
    let tmp = TempDir::new().unwrap();
    write_pkg(tmp.path(), "dsh", r#"{"name":"dsh","version":"2.0.0-alpha.5"}"#);
    write_pkg(
        tmp.path(),
        "@scope/tool",
        r#"{"name":"@scope/tool","version":"1.3.0-next.2"}"#,
    );
    assert_eq!(
        read_installed_package_version(tmp.path(), "dsh").as_deref(),
        Some("2.0.0-alpha.5")
    );
    assert_eq!(
        read_installed_package_version(tmp.path(), "@scope/tool").as_deref(),
        Some("1.3.0-next.2")
    );
}

#[test]
fn test_builtin_npm_allows_latest_upgrade_only_and_blocks_other_tags() {
    use nm_core::models::UpdateKind;
    use nm_core::npm::updates::{
        build_package_update_info, extract_dist_tags_from_packument, resolve_upgrade_spec,
    };
    use nm_core::NmError;

    let npm_packument = serde_json::json!({
        "dist-tags": {
            "latest": "11.3.0",
            "next-10": "10.9.5-next.1",
            "alpha": "12.0.0-alpha.1",
            "latest-9": "9.9.4"
        }
    });
    let fetched = extract_dist_tags_from_packument(&npm_packument).unwrap();

    // Built-in `npm` only exposes the `latest` tag for update checks
    let npm_old = build_package_update_info("npm", "10.9.0", &fetched);
    assert!(npm_old.has_update);
    assert_eq!(npm_old.update_kind, UpdateKind::Major);
    assert_eq!(npm_old.recommended_tag.as_deref(), Some("latest"));
    assert_eq!(npm_old.dist_tags.len(), 1);
    assert_eq!(npm_old.dist_tags[0].tag, "latest");
    assert_eq!(npm_old.dist_tags[0].version, "11.3.0");
    assert!(npm_old.dist_tags[0].has_update);

    // Even when `npm` is up-to-date on latest, `alpha` (12.0.0-alpha.1) is NOT exposed
    let npm_latest = build_package_update_info("npm", "11.3.0", &fetched);
    assert!(!npm_latest.has_update);
    assert_eq!(npm_latest.dist_tags.len(), 1);
    assert!(npm_latest.dist_tags[0].is_current);

    // Upgrade spec resolution: `npm` allows None / "latest", rejects any other tag/version
    assert_eq!(
        resolve_upgrade_spec("npm", None).unwrap(),
        ("latest".to_string(), "npm@latest".to_string())
    );
    assert_eq!(
        resolve_upgrade_spec("npm", Some("latest")).unwrap(),
        ("latest".to_string(), "npm@latest".to_string())
    );
    for forbidden in ["next", "alpha", "next-10", "10.9.0"] {
        let err = resolve_upgrade_spec("npm", Some(forbidden)).unwrap_err();
        assert!(
            matches!(err, NmError::UnsupportedOperation(_)),
            "expected UnsupportedOperation for npm@{forbidden}, got {err:?}"
        );
    }

    // Non-builtin packages (including `corepack` and `dsh`) remain unrestricted
    assert_eq!(
        resolve_upgrade_spec("corepack", Some("next")).unwrap(),
        ("next".to_string(), "corepack@next".to_string())
    );
    assert_eq!(
        resolve_upgrade_spec("dsh", Some("alpha")).unwrap(),
        ("alpha".to_string(), "dsh@alpha".to_string())
    );
}

#[test]
fn test_startup_cleanup_removes_only_owned_updater_and_stale_temp_dirs() {
    use nm_core::cleanup::{
        cleanup_stale_index_caches, cleanup_temp_dir_at, is_app_updater_temp_dir,
        is_manager_setup_temp_dir,
    };
    use std::time::{Duration, SystemTime};

    let app_names = ["npm-manager", "npm-manager-app"];
    assert!(is_app_updater_temp_dir("npm-manager-0.1.5-updater-AbCdEf", &app_names));
    assert!(is_app_updater_temp_dir("npm-manager-app-0.1.5-updater-123", &app_names));
    assert!(!is_app_updater_temp_dir("other-app-0.1.5-updater-AbCdEf", &app_names));
    assert!(!is_app_updater_temp_dir("npm-manager-notes", &app_names));

    let current_pid = 42424u32;
    assert!(is_manager_setup_temp_dir("npm-manager-fnm-11111-1700000", current_pid));
    assert!(is_manager_setup_temp_dir("npm-manager-nvm-win-11111-1700000", current_pid));
    assert!(!is_manager_setup_temp_dir("npm-manager-fnm-42424-1700000", current_pid));
    assert!(!is_manager_setup_temp_dir("unrelated-dir", current_pid));

    let tmp = TempDir::new().unwrap();
    let temp_root = tmp.path().join("temp");
    fs::create_dir_all(&temp_root).unwrap();

    // 1. Windows NSIS updater leftover -> should be deleted
    let win_updater = temp_root.join("npm-manager-0.1.5-updater-xYz987");
    fs::create_dir_all(&win_updater).unwrap();
    fs::write(win_updater.join("npm-manager-0.1.5-installer.exe"), vec![0u8; 4096]).unwrap();

    // 2. Old crashed manager setup temp dir -> should be deleted
    let old_setup = temp_root.join("npm-manager-fnm-11111-1700000");
    fs::create_dir_all(&old_setup).unwrap();
    fs::write(old_setup.join("fnm.zip"), vec![1u8; 1024]).unwrap();

    // 3. Active process's own manager setup dir -> must be preserved
    let live_setup = temp_root.join("npm-manager-fnm-42424-1700000");
    fs::create_dir_all(&live_setup).unwrap();
    fs::write(live_setup.join("fnm.zip"), vec![1u8; 512]).unwrap();

    // 4. Unrelated app's updater temp dir -> must be preserved
    let other_updater = temp_root.join("some-other-app-1.0.0-updater-abc");
    fs::create_dir_all(&other_updater).unwrap();
    fs::write(other_updater.join("setup.exe"), vec![2u8; 512]).unwrap();

    // 5. macOS updater dir owned by our bundle ID (test with future `now` so age > 5 min)
    let owned_mac = temp_root.join("tauri_updated_appXYZ");
    fs::create_dir_all(owned_mac.join("Contents")).unwrap();
    fs::write(
        owned_mac.join("Contents").join("Info.plist"),
        "<string>com.npmmanager.desktop</string>",
    )
    .unwrap();

    // 6. macOS updater dir owned by another Tauri app -> must be preserved
    let foreign_mac = temp_root.join("tauri_updated_appOTHER");
    fs::create_dir_all(foreign_mac.join("Contents")).unwrap();
    fs::write(
        foreign_mac.join("Contents").join("Info.plist"),
        "<string>com.example.otherapp</string>",
    )
    .unwrap();

    let future_now = SystemTime::now() + Duration::from_secs(600);
    let report = cleanup_temp_dir_at(&temp_root, &app_names, current_pid, future_now);
    assert_eq!(report.removed_entries, 3);
    assert!(report.freed_bytes >= 4096 + 1024);
    assert!(report.pending_retry.is_empty());

    assert!(!win_updater.exists());
    assert!(!old_setup.exists());
    assert!(!owned_mac.exists());
    assert!(live_setup.exists());
    assert!(other_updater.exists());
    assert!(foreign_mac.exists());

    // 7. Stale remote index cache cleanup
    let cache_dir = tmp.path().join("cache");
    fs::create_dir_all(&cache_dir).unwrap();
    let idx_file = cache_dir.join("node_index_nodejs_org.json");
    let unrelated = cache_dir.join("config.json");
    fs::write(&idx_file, "{}").unwrap();
    fs::write(&unrelated, "{}").unwrap();

    // Fresh cache is preserved
    let (removed_fresh, _) =
        cleanup_stale_index_caches(&cache_dir, SystemTime::now(), Duration::from_secs(3600));
    assert_eq!(removed_fresh, 0);
    assert!(idx_file.exists());

    // Stale cache (simulated 8 days later) is pruned while config.json stays intact
    let eight_days_later = SystemTime::now() + Duration::from_secs(8 * 24 * 3600);
    let (removed_stale, freed_stale) = cleanup_stale_index_caches(
        &cache_dir,
        eight_days_later,
        Duration::from_secs(7 * 24 * 3600),
    );
    assert_eq!(removed_stale, 1);
    assert_eq!(freed_stale, 2);
    assert!(!idx_file.exists());
    assert!(unrelated.exists());
}

#[test]
fn test_migration_copy_and_move_safety_guards() {
    use nm_core::models::MigrationMode;
    use nm_core::npm::migrator::should_remove_source_package;

    let tmp = TempDir::new().unwrap();
    let nvm_root = tmp.path().join(".nvm");
    for ver in ["v20.10.0", "v22.10.0"] {
        let ver_dir = nvm_root.join("versions").join("node").join(ver);
        fs::create_dir_all(ver_dir.join("bin")).unwrap();
        fs::write(ver_dir.join("bin").join("node"), "").unwrap();
        fs::create_dir_all(ver_dir.join("lib").join("node_modules")).unwrap();
    }

    let versions = NvmUnixProvider::scan_versions_in_dir(&nvm_root, None).unwrap();
    let v20 = versions.iter().find(|v| v.version == "v20.10.0").unwrap();
    let v22 = versions.iter().find(|v| v.version == "v22.10.0").unwrap();

    // Copy mode never removes source packages
    assert!(!should_remove_source_package(
        MigrationMode::Copy,
        v20,
        v22,
        "typescript"
    ));

    // Move mode removes normal user packages between distinct isolated Node versions
    assert!(should_remove_source_package(
        MigrationMode::Move,
        v20,
        v22,
        "typescript"
    ));

    // Move mode never removes built-in npm or when source == target,
    // while non-npm packages like corepack are not protected and can be managed/moved freely
    assert!(!should_remove_source_package(
        MigrationMode::Move,
        v20,
        v22,
        "npm"
    ));
    assert!(should_remove_source_package(
        MigrationMode::Move,
        v20,
        v22,
        "corepack"
    ));
    assert!(!nm_core::npm::scanner::is_builtin_package("corepack"));
    assert!(nm_core::npm::scanner::is_builtin_package("npm"));
    assert!(!should_remove_source_package(
        MigrationMode::Move,
        v20,
        v20,
        "typescript"
    ));

    // Move mode never removes when sharing the same global node_modules directory
    let shared_prefix = tmp.path().join("shared-prefix");
    fs::create_dir_all(shared_prefix.join("lib").join("node_modules")).unwrap();
    let shared_versions =
        NvmUnixProvider::scan_versions_in_dir(&nvm_root, Some(&shared_prefix)).unwrap();
    let sv20 = shared_versions
        .iter()
        .find(|v| v.version == "v20.10.0")
        .unwrap();
    let sv22 = shared_versions
        .iter()
        .find(|v| v.version == "v22.10.0")
        .unwrap();
    assert!(!should_remove_source_package(
        MigrationMode::Move,
        sv20,
        sv22,
        "typescript"
    ));

    // Legacy config JSON without `defaultMigrationMode` deserializes cleanly to Copy
    let legacy_json = r#"{"nodeMirror":"https://nodejs.org/dist","npmRegistry":null,"customNvmDir":null,"customFnmDir":null,"customBrewPrefix":null,"defaultMigrationStrategy":"latest","theme":"system"}"#;
    let parsed: AppConfig = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(parsed.default_migration_mode, MigrationMode::Copy);
}

#[test]
fn test_manager_installer_single_conflict_guard() {
    use nm_core::manager_installer::ensure_no_existing_provider;
    use nm_core::models::{
        DetectedProvider, EnvironmentOverview, NodeInstallMode, ProviderCapabilities, ProviderKind,
    };
    use nm_core::NmError;
    use std::path::PathBuf;

    let empty = EnvironmentOverview {
        os: "macos".to_string(),
        arch: "aarch64".to_string(),
        providers: vec![],
        primary_provider_id: None,
        versions: vec![],
        active_node_path: None,
        active_node_version: None,
        npmrc_prefix_override: None,
        warnings: vec![],
    };
    assert!(ensure_no_existing_provider(&empty).is_ok());

    for (kind, id, name) in [
        (ProviderKind::System, "system", "系统 Node"),
        (ProviderKind::Nvm, "nvm", "nvm"),
        (ProviderKind::Fnm, "fnm", "fnm"),
        (ProviderKind::Brew, "brew", "Homebrew"),
    ] {
        let mut with_one = empty.clone();
        with_one.providers.push(DetectedProvider {
            id: id.to_string(),
            kind,
            display_name: name.to_string(),
            root_dir: PathBuf::from("/tmp/mock"),
            executable_path: None,
            is_primary: true,
            version_count: 0,
            capabilities: ProviderCapabilities {
                can_install_node: kind != ProviderKind::System,
                can_uninstall_node: kind != ProviderKind::System,
                can_set_default: matches!(kind, ProviderKind::Nvm | ProviderKind::Fnm),
                install_mode: NodeInstallMode::ExactSemver,
                supports_mirror: true,
            },
            notes: vec![],
        });
        let err = ensure_no_existing_provider(&with_one).unwrap_err();
        match err {
            NmError::ManagerAlreadyExists(msg) => assert!(msg.contains(name)),
            other => panic!("expected ManagerAlreadyExists for {name}, got {other:?}"),
        }
    }
}

#[test]
fn test_manager_installer_os_assets_and_shell_blocks() {
    use nm_core::manager_installer::{
        build_brew_shell_init_block, build_fnm_shell_init_block, build_nvm_shell_init_block,
        detect_shell_kind_from_rc, fnm_release_asset_name, is_manager_supported_on_os,
        FNM_INIT_END, FNM_INIT_START,
    };
    use nm_core::mirrors::upsert_managed_shell_block;
    use nm_core::models::ManagerInstallerKind;
    use std::path::Path;

    assert!(is_manager_supported_on_os(ManagerInstallerKind::Fnm, "macos"));
    assert!(is_manager_supported_on_os(ManagerInstallerKind::Fnm, "linux"));
    assert!(is_manager_supported_on_os(ManagerInstallerKind::Fnm, "windows"));
    assert!(is_manager_supported_on_os(ManagerInstallerKind::Nvm, "windows"));
    assert!(is_manager_supported_on_os(ManagerInstallerKind::Brew, "macos"));
    assert!(is_manager_supported_on_os(ManagerInstallerKind::Brew, "linux"));
    assert!(!is_manager_supported_on_os(ManagerInstallerKind::Brew, "windows"));

    assert_eq!(fnm_release_asset_name("macos", "aarch64").unwrap(), "fnm-macos.zip");
    assert_eq!(fnm_release_asset_name("macos", "x86_64").unwrap(), "fnm-macos.zip");
    assert_eq!(fnm_release_asset_name("windows", "x86_64").unwrap(), "fnm-windows.zip");
    assert_eq!(fnm_release_asset_name("linux", "x86_64").unwrap(), "fnm-linux.zip");
    assert_eq!(fnm_release_asset_name("linux", "aarch64").unwrap(), "fnm-arm64.zip");

    assert_eq!(detect_shell_kind_from_rc(Path::new("/Users/u/.zshrc")), "zsh");
    assert_eq!(detect_shell_kind_from_rc(Path::new("/home/u/.bashrc")), "bash");
    assert_eq!(detect_shell_kind_from_rc(Path::new("/home/u/.config/fish/config.fish")), "fish");

    let fnm_zsh = build_fnm_shell_init_block(Path::new("/Users/u/.local/share/fnm"), "zsh");
    assert!(fnm_zsh.contains("FNM_DIR=\"/Users/u/.local/share/fnm\""));
    assert!(fnm_zsh.contains("fnm env --use-on-cd --shell zsh"));

    let fnm_fish = build_fnm_shell_init_block(Path::new("/Users/u/.local/share/fnm"), "fish");
    assert!(fnm_fish.contains("fish_add_path"));
    assert!(fnm_fish.contains("fnm env --use-on-cd --shell fish | source"));

    let rc1 = upsert_managed_shell_block("", FNM_INIT_START, FNM_INIT_END, Some(&fnm_zsh));
    let rc2 = upsert_managed_shell_block(&rc1, FNM_INIT_START, FNM_INIT_END, Some(&fnm_zsh));
    assert_eq!(rc2.matches(FNM_INIT_START).count(), 1);

    let nvm_block = build_nvm_shell_init_block(Path::new("/Users/u/.nvm"));
    assert!(nvm_block.contains("export NVM_DIR=\"/Users/u/.nvm\""));
    assert!(nvm_block.contains("$NVM_DIR/nvm.sh"));

    let brew_zsh = build_brew_shell_init_block(Path::new("/opt/homebrew/bin/brew"), "zsh");
    assert!(brew_zsh.contains("\"/opt/homebrew/bin/brew\" shellenv"));
    let brew_fish = build_brew_shell_init_block(Path::new("/opt/homebrew/bin/brew"), "fish");
    assert!(brew_fish.contains("eval (\"/opt/homebrew/bin/brew\" shellenv)"));
}

#[test]
fn test_auto_update_config_normalization() {
    use nm_core::models::AutoUpdateConfig;

    let raw = AutoUpdateConfig {
        enabled: true,
        interval_minutes: 1,
        auto_upgrade: true,
        skip_major: false,
        include_builtin_npm: false,
        excluded_packages: vec![
            "  typescript ".into(),
            "".into(),
            "typescript".into(),
            "@angular/cli".into(),
        ],
        target_version_ids: vec![" nvm:v22.14.0 ".into(), "nvm:v22.14.0".into(), "".into()],
    };
    let norm = raw.normalized();
    assert_eq!(norm.interval_minutes, 5);
    assert_eq!(norm.excluded_packages, vec!["typescript", "@angular/cli"]);
    assert_eq!(norm.target_version_ids, vec!["nvm:v22.14.0"]);

    let huge = AutoUpdateConfig {
        interval_minutes: 999_999,
        ..AutoUpdateConfig::default()
    };
    assert_eq!(huge.normalized().interval_minutes, 43_200);
}

#[test]
fn test_auto_update_plan_rules_and_builtin_npm_policy() {
    use nm_core::auto_update::{plan_auto_upgrades, reconcile_check_result_after_upgrades};
    use nm_core::models::{
        AllUpdatesCheckResult, AutoUpdateConfig, MigrationItemStatus, PackageDistTag,
        PackageUpdateInfo, UpdateKind, UpgradeItemResult, UpgradeReport, VersionUpdateCheckResult,
    };

    let mut check_res = AllUpdatesCheckResult {
        total_checked: 5,
        total_outdated: 4,
        total_failed: 0,
        registry_used: "https://registry.npmjs.org".into(),
        versions: vec![VersionUpdateCheckResult {
            version_id: "nvm:v22.14.0".into(),
            version: "v22.14.0".into(),
            provider_id: "nvm".into(),
            checked_count: 5,
            outdated_count: 4,
            packages: vec![
                PackageUpdateInfo {
                    name: "npm".into(),
                    current_version: "10.9.0".into(),
                    latest_version: Some("10.9.2".into()),
                    recommended_tag: Some("latest".into()),
                    dist_tags: vec![PackageDistTag {
                        tag: "latest".into(),
                        version: "10.9.2".into(),
                        has_update: true,
                        update_kind: UpdateKind::Patch,
                        is_current: false,
                    }],
                    has_update: true,
                    update_kind: UpdateKind::Patch,
                    error: None,
                },
                PackageUpdateInfo {
                    name: "typescript".into(),
                    current_version: "5.7.0".into(),
                    latest_version: Some("5.8.2".into()),
                    recommended_tag: Some("latest".into()),
                    dist_tags: vec![PackageDistTag {
                        tag: "latest".into(),
                        version: "5.8.2".into(),
                        has_update: true,
                        update_kind: UpdateKind::Minor,
                        is_current: false,
                    }],
                    has_update: true,
                    update_kind: UpdateKind::Minor,
                    error: None,
                },
                PackageUpdateInfo {
                    name: "eslint".into(),
                    current_version: "8.57.0".into(),
                    latest_version: Some("9.20.0".into()),
                    recommended_tag: Some("latest".into()),
                    dist_tags: vec![PackageDistTag {
                        tag: "latest".into(),
                        version: "9.20.0".into(),
                        has_update: true,
                        update_kind: UpdateKind::Major,
                        is_current: false,
                    }],
                    has_update: true,
                    update_kind: UpdateKind::Major,
                    error: None,
                },
                PackageUpdateInfo {
                    name: "dsh".into(),
                    current_version: "2.0.0-alpha.1".into(),
                    latest_version: Some("1.5.0".into()),
                    recommended_tag: Some("alpha".into()),
                    dist_tags: vec![
                        PackageDistTag {
                            tag: "latest".into(),
                            version: "1.5.0".into(),
                            has_update: false,
                            update_kind: UpdateKind::UpToDate,
                            is_current: false,
                        },
                        PackageDistTag {
                            tag: "alpha".into(),
                            version: "2.0.0-alpha.5".into(),
                            has_update: true,
                            update_kind: UpdateKind::Prerelease,
                            is_current: false,
                        },
                    ],
                    has_update: true,
                    update_kind: UpdateKind::Prerelease,
                    error: None,
                },
                PackageUpdateInfo {
                    name: "pnpm".into(),
                    current_version: "10.2.0".into(),
                    latest_version: Some("10.2.0".into()),
                    recommended_tag: Some("latest".into()),
                    dist_tags: vec![PackageDistTag {
                        tag: "latest".into(),
                        version: "10.2.0".into(),
                        has_update: false,
                        update_kind: UpdateKind::UpToDate,
                        is_current: true,
                    }],
                    has_update: false,
                    update_kind: UpdateKind::UpToDate,
                    error: None,
                },
            ],
        }],
    };

    // Policy 1: skip_major = true, include_builtin_npm = false, exclude typescript
    let cfg1 = AutoUpdateConfig {
        enabled: true,
        interval_minutes: 60,
        auto_upgrade: true,
        skip_major: true,
        include_builtin_npm: false,
        excluded_packages: vec!["typescript".into()],
        target_version_ids: vec![],
    };
    let (groups1, skipped1) = plan_auto_upgrades(&check_res, &cfg1);
    assert_eq!(groups1.len(), 1);
    assert_eq!(groups1[0].packages.len(), 1);
    assert_eq!(groups1[0].packages[0].name, "dsh");
    assert_eq!(groups1[0].packages[0].tag.as_deref(), Some("alpha"));
    assert_eq!(skipped1.len(), 3);
    assert!(skipped1.iter().any(|s| s.name == "npm"));
    assert!(skipped1.iter().any(|s| s.name == "typescript"));
    assert!(skipped1.iter().any(|s| s.name == "eslint"));

    // Policy 2: include_builtin_npm = true, skip_major = false
    let cfg2 = AutoUpdateConfig {
        enabled: true,
        interval_minutes: 60,
        auto_upgrade: true,
        skip_major: false,
        include_builtin_npm: true,
        excluded_packages: vec![],
        target_version_ids: vec![],
    };
    let (groups2, skipped2) = plan_auto_upgrades(&check_res, &cfg2);
    assert!(skipped2.is_empty());
    assert_eq!(groups2[0].packages.len(), 4);
    let npm_target = groups2[0]
        .packages
        .iter()
        .find(|p| p.name == "npm")
        .expect("npm should be included");
    assert_eq!(npm_target.tag.as_deref(), Some("latest"));

    // Test post-upgrade cache reconciliation
    let report = UpgradeReport {
        succeeded: vec![UpgradeItemResult {
            version_id: "nvm:v22.14.0".into(),
            version_label: "v22.14.0".into(),
            name: "dsh".into(),
            tag: Some("alpha".into()),
            installed_version: Some("2.0.0-alpha.5".into()),
            status: MigrationItemStatus::Success,
            error: None,
        }],
        failed: vec![],
        cancelled: false,
    };
    reconcile_check_result_after_upgrades(&mut check_res, &report);
    assert_eq!(check_res.total_outdated, 3);
    let dsh = check_res.versions[0]
        .packages
        .iter()
        .find(|p| p.name == "dsh")
        .unwrap();
    assert_eq!(dsh.current_version, "2.0.0-alpha.5");
    assert!(!dsh.has_update);
}

#[test]
fn test_auto_update_history_persistence_and_cap() {
    use chrono::Utc;
    use nm_core::auto_update::{
        load_auto_update_history_from, save_auto_update_history_to, MAX_AUTO_UPDATE_HISTORY,
    };
    use nm_core::models::{AutoUpdateRunRecord, AutoUpdateRunTrigger};

    let tmp = TempDir::new().unwrap();
    let hist_path = tmp.path().join("auto_update_history.json");

    let mut records = Vec::new();
    for i in 0..(MAX_AUTO_UPDATE_HISTORY + 10) {
        records.push(AutoUpdateRunRecord {
            id: format!("run-{i}"),
            trigger: AutoUpdateRunTrigger::Scheduled,
            started_at: Utc::now(),
            finished_at: Utc::now(),
            duration_ms: 1200,
            checked_versions: 1,
            checked_packages: 5,
            outdated_found: 0,
            auto_upgrade_enabled: true,
            upgraded: vec![],
            failed: vec![],
            skipped: vec![],
            error: None,
            summary: format!("Run #{i}"),
        });
    }

    save_auto_update_history_to(&hist_path, &records).unwrap();
    let loaded = load_auto_update_history_from(&hist_path);
    assert_eq!(loaded.len(), MAX_AUTO_UPDATE_HISTORY);
    assert_eq!(loaded[0].id, "run-0");
}

#[test]
fn test_npm_executor_self_healing_helpers() {
    use nm_core::npm::executor::{
        cleanup_stale_npm_temp_dirs, extract_package_name_from_spec, is_cache_permission_error,
        is_enotempty_error, is_transient_network_error,
    };

    assert_eq!(extract_package_name_from_spec("typescript@latest"), "typescript");
    assert_eq!(
        extract_package_name_from_spec("@anthropic-ai/claude-code@latest"),
        "@anthropic-ai/claude-code"
    );
    assert_eq!(
        extract_package_name_from_spec("@scope/pkg"),
        "@scope/pkg"
    );

    assert!(is_enotempty_error("npm error code ENOTEMPTY\nnpm error syscall rename"));
    assert!(!is_enotempty_error("npm error code E404"));

    assert!(is_cache_permission_error(
        "npm error Your cache folder contains root-owned files, due to a bug in previous versions of npm"
    ));
    assert!(is_cache_permission_error(
        "npm error EACCES: permission denied, open '/home/ubuntu/.npm/_cacache/tmp/abc'"
    ));
    assert!(!is_cache_permission_error(
        "npm error EACCES: permission denied, mkdir '/usr/lib/node_modules/typescript'"
    ));

    assert!(is_transient_network_error("npm error code ETIMEDOUT"));
    assert!(is_transient_network_error("request failed, reason: socket hang up"));
    assert!(is_transient_network_error("npm error code E503"));
    assert!(!is_transient_network_error("npm error code E404 Not Found"));

    // Test cleaning stale `.pkg-*` temp directories for both normal and scoped packages
    let tmp = TempDir::new().unwrap();
    let mods = tmp.path().join("node_modules");
    let real_pkg = mods.join("typescript");
    let stale_pkg = mods.join(".typescript-aBcDeFgH");
    let unrelated_hidden = mods.join(".bin");
    let real_scoped = mods.join("@scope").join("cli");
    let stale_scoped = mods.join("@scope").join(".cli-12345678");

    fs::create_dir_all(&real_pkg).unwrap();
    fs::create_dir_all(&stale_pkg).unwrap();
    fs::create_dir_all(&unrelated_hidden).unwrap();
    fs::create_dir_all(&real_scoped).unwrap();
    fs::create_dir_all(&stale_scoped).unwrap();

    let removed = cleanup_stale_npm_temp_dirs(
        &mods,
        &[
            "typescript@latest".to_string(),
            "@scope/cli@next".to_string(),
        ],
    );
    assert_eq!(removed.len(), 2);
    assert!(!stale_pkg.exists());
    assert!(!stale_scoped.exists());
    assert!(real_pkg.exists());
    assert!(real_scoped.exists());
    assert!(unrelated_hidden.exists());
}

#[cfg(unix)]
#[test]
fn test_select_unix_login_shell_avoids_missing_shell() {
    use nm_core::env::select_unix_login_shell;
    let chosen = select_unix_login_shell(Some("/nonexistent/shell-bin"));
    assert!(
        std::path::Path::new(&chosen).is_file(),
        "fallback shell {chosen} should exist on Unix"
    );
    let chosen_none = select_unix_login_shell(None);
    assert!(
        std::path::Path::new(&chosen_none).is_file(),
        "default shell {chosen_none} should exist on Unix"
    );
}
