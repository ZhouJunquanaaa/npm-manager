use nm_core::npm::scanner::scan_node_modules;
use nm_core::{AppConfig, DiscoveryRegistry, EnvContext};

#[tokio::main]
async fn main() {
    let ctx = EnvContext::resolve(AppConfig::default()).await;
    let registry = DiscoveryRegistry::new();
    let overview = registry.discover_environment(&ctx).await;

    println!("OS: {} ({})", overview.os, overview.arch);
    println!("Primary Provider: {:?}", overview.primary_provider_id);
    println!(
        "Active Node: {:?} ({:?})",
        overview.active_node_version, overview.active_node_path
    );
    println!("\nDetected Providers ({}):", overview.providers.len());
    for p in &overview.providers {
        println!(
            "  - [{}] {} | primary={} | versions={} | root={}",
            p.id,
            p.display_name,
            p.is_primary,
            p.version_count,
            p.root_dir.display()
        );
    }

    println!("\nInstalled Node Versions ({}):", overview.versions.len());
    for v in &overview.versions {
        println!(
            "  - {} ({}) | active={} default={} | user_pkgs={} | dir={}",
            v.version,
            v.provider_id,
            v.is_active,
            v.is_default,
            v.package_count,
            v.install_dir.display()
        );
        let pkgs = scan_node_modules(&v.global_node_modules);
        let user_names: Vec<String> = pkgs
            .iter()
            .filter(|p| !p.is_builtin)
            .map(|p| format!("{}@{}", p.name, p.version))
            .collect();
        if !user_names.is_empty() {
            println!("      packages: {}", user_names.join(", "));
        }
    }

    if !overview.warnings.is_empty() {
        println!("\nWarnings:");
        for w in &overview.warnings {
            println!("  ! {w}");
        }
    }
}
