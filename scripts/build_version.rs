fn clean_build_version(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
    {
        Some(trimmed.to_owned())
    } else {
        None
    }
}

fn git_commit_hash(root: &std::path::Path) -> String {
    if let Ok(sha) = std::env::var("GITHUB_SHA") {
        let trimmed = sha.trim();
        if trimmed.len() >= 7 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
            return trimmed
                .chars()
                .take(12)
                .collect::<String>()
                .to_ascii_lowercase();
        }
    }
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--short=12", "HEAD"])
        .output();
    if let Ok(output) = output
        && output.status.success()
    {
        let hash = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if !hash.is_empty() && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return hash.to_ascii_lowercase();
        }
    }
    "unknown".to_owned()
}

fn compute_build_version(root: &std::path::Path) -> String {
    if let Ok(value) = std::env::var("MANAGEZ_BUILD_VERSION")
        && let Some(cleaned) = clean_build_version(&value)
    {
        return cleaned;
    }
    if let Ok(value) = std::fs::read_to_string(root.join(".managez-build-version"))
        && let Some(cleaned) = clean_build_version(&value)
    {
        return cleaned;
    }
    let package_version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_owned());
    format!("{package_version}+{}", git_commit_hash(root))
}

fn emit_build_version_rerun(root: &std::path::Path) {
    println!("cargo:rerun-if-env-changed=MANAGEZ_BUILD_VERSION");
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");
    println!(
        "cargo:rerun-if-changed={}",
        root.join(".managez-build-version").display()
    );
    let git_dir = root.join(".git");
    println!(
        "cargo:rerun-if-changed={}",
        git_dir.join("HEAD").display()
    );
    if let Ok(head) = std::fs::read_to_string(git_dir.join("HEAD"))
        && let Some(reference) = head.trim().strip_prefix("ref: ")
    {
        println!(
            "cargo:rerun-if-changed={}",
            git_dir.join(reference).display()
        );
        println!(
            "cargo:rerun-if-changed={}",
            git_dir.join("packed-refs").display()
        );
    }
}
