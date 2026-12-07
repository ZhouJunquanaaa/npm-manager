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
}
