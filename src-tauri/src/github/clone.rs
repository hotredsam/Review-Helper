//! Shallow-clone cache. Clones attached repos under the app data dir using a
//! GIT_ASKPASS helper so the token never appears in argv, the remote URL, or
//! .git/config. Refresh re-pulls the latest commit while staying shallow.

use std::path::{Path, PathBuf};
use std::process::Command;

const ASKPASS: &str = "git-askpass.sh";

fn validate_repo_component(value: &str, label: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 100
        || matches!(value, "." | "..")
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(format!("Invalid GitHub {label}."));
    }
    Ok(())
}

/// Accept only canonical HTTPS GitHub repository URLs before a credential is
/// made available to Git. This deliberately rejects redirects, user-info,
/// alternate hosts, ports, query strings and fragments.
pub fn canonical_github_clone_url(input: &str) -> Result<String, String> {
    let value = input.trim();
    let rest = value
        .strip_prefix("https://github.com/")
        .ok_or("Only canonical https://github.com/owner/repo clone URLs are allowed.")?;
    if rest.contains(['?', '#', '@']) {
        return Err("GitHub clone URLs cannot contain credentials, queries, or fragments.".into());
    }
    let mut parts = rest.split('/');
    let owner = parts.next().unwrap_or_default();
    let raw_repo = parts.next().unwrap_or_default();
    if parts.next().is_some() {
        return Err("A GitHub clone URL must contain exactly an owner and repository.".into());
    }
    let repo = raw_repo.strip_suffix(".git").unwrap_or(raw_repo);
    validate_repo_component(owner, "owner")?;
    validate_repo_component(repo, "repository")?;
    Ok(format!("https://github.com/{owner}/{repo}.git"))
}

/// Reject branch names that Git interprets as options, ref expressions, or
/// malformed refs. The value is still passed as one argv element (never a
/// shell), but validating it prevents ambiguous fetch/reset behavior.
pub fn validate_github_branch(input: &str) -> Result<String, String> {
    let branch = input.trim();
    let invalid_char = branch.chars().any(|c| {
        c.is_control() || c.is_whitespace() || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
    });
    let invalid_segment = branch
        .split('/')
        .any(|part| part.is_empty() || matches!(part, "." | "..") || part.ends_with('.'));
    if branch.is_empty()
        || branch.len() > 255
        || branch.starts_with('-')
        || branch.ends_with('/')
        || branch.ends_with(".lock")
        || branch.contains("..")
        || branch.contains("@{")
        || invalid_char
        || invalid_segment
    {
        return Err("Invalid GitHub default branch name.".into());
    }
    Ok(branch.to_string())
}

/// Write (idempotently) the askpass helper. It returns `x-access-token` for the
/// username prompt and the token — read from the `GH_TOKEN` env var, never
/// embedded in the file — for the password prompt.
fn ensure_askpass(data_dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let path = data_dir.join(ASKPASS);
    let script = "#!/bin/sh\ncase \"$1\" in\n  Username*) printf '%s' 'x-access-token' ;;\n  *) printf '%s' \"$GH_TOKEN\" ;;\nesac\n";
    std::fs::write(&path, script).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    Ok(path)
}

fn run_git(args: &[&str], cwd: Option<&Path>, token: &str, askpass: &Path) -> Result<(), String> {
    use std::io::Read;

    let mut cmd = Command::new("git");
    cmd.args([
        "-c",
        "http.followRedirects=false",
        "-c",
        "http.sslVerify=true",
        "-c",
        "credential.helper=",
        "-c",
        "credential.useHttpPath=true",
    ])
    .args(args)
    .env("GIT_ASKPASS", askpass)
    .env("GH_TOKEN", token)
    .env("GIT_TERMINAL_PROMPT", "0")
    .env("GIT_CONFIG_NOSYSTEM", "1")
    .env("GIT_CONFIG_GLOBAL", "/dev/null")
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::piped());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    // Own process group so a timeout kill also takes out git's helpers
    // (git-remote-https etc.), which would otherwise hold the pipes open.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let mut stderr_handle = child.stderr.take();

    // Bounded wait: a stalled network must error out, not freeze the app.
    let deadline = std::time::Instant::now()
        + std::time::Duration::from_secs(crate::config::NETWORK_TIMEOUT_SECS);
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if std::time::Instant::now() >= deadline => {
                #[cfg(unix)]
                unsafe {
                    let _ = libc::killpg(child.id() as i32, libc::SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "git {} timed out after {}s — check your connection and try again.",
                    args.first().copied().unwrap_or(""),
                    crate::config::NETWORK_TIMEOUT_SECS
                ));
            }
            None => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    };
    let mut stderr = String::new();
    if let Some(handle) = stderr_handle.as_mut() {
        let _ = handle.read_to_string(&mut stderr);
    }
    if !status.success() {
        // stderr can include the repo URL but never the token (askpass keeps it out).
        return Err(format!(
            "git {} failed: {}",
            args.first().copied().unwrap_or(""),
            stderr.trim()
        ));
    }
    Ok(())
}

/// Clone the repo shallowly into `dest`, or refresh it if already cloned.
pub fn clone_or_refresh(
    data_dir: &Path,
    clone_url: &str,
    dest: &Path,
    branch: &str,
    token: &str,
) -> Result<(), String> {
    let clone_url = canonical_github_clone_url(clone_url)?;
    let branch = validate_github_branch(branch)?;
    let askpass = ensure_askpass(data_dir)?;
    if dest.join(".git").is_dir() {
        return refresh(dest, &clone_url, &branch, token, &askpass);
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let dest_str = dest.to_str().ok_or("clone path is not valid UTF-8")?;
    run_git(
        &[
            "clone",
            "--depth",
            "1",
            "--single-branch",
            "--branch",
            &branch,
            &clone_url,
            dest_str,
        ],
        None,
        token,
        &askpass,
    )
}

/// Re-pull the latest commit on `branch`, staying shallow and discarding any
/// local drift (the cache is read-only working state).
pub fn refresh(
    dest: &Path,
    clone_url: &str,
    branch: &str,
    token: &str,
    askpass: &Path,
) -> Result<(), String> {
    let clone_url = canonical_github_clone_url(clone_url)?;
    let branch = validate_github_branch(branch)?;
    // Fetch the validated URL directly. Never trust a persisted `origin` that
    // could have been altered after the first clone.
    run_git(
        &["fetch", "--depth", "1", &clone_url, &branch],
        Some(dest),
        token,
        askpass,
    )?;
    run_git(
        &["reset", "--hard", "FETCH_HEAD"],
        Some(dest),
        token,
        askpass,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn askpass_helper_never_embeds_the_token() {
        let dir = std::env::temp_dir().join(format!("rh-askpass-{}", std::process::id()));
        let path = ensure_askpass(&dir).unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("x-access-token"));
        assert!(content.contains("$GH_TOKEN")); // reads from env
        assert!(!content.contains("gho_")); // no literal token in the file
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn clone_url_is_canonical_and_host_locked() {
        assert_eq!(
            canonical_github_clone_url("https://github.com/example/repo"),
            Ok("https://github.com/example/repo.git".into())
        );
        assert_eq!(
            canonical_github_clone_url("https://github.com/example/repo.git"),
            Ok("https://github.com/example/repo.git".into())
        );
        for bad in [
            "http://github.com/example/repo",
            "https://github.example/example/repo",
            "https://github.com@example.invalid/example/repo",
            "https://github.com:443/example/repo",
            "https://github.com/example/repo/extra",
            "https://github.com/example/repo?x=1",
            "https://github.com/example/repo#fragment",
        ] {
            assert!(canonical_github_clone_url(bad).is_err(), "accepted {bad}");
        }
    }

    #[test]
    fn branch_validation_rejects_ref_and_option_injection() {
        for good in ["main", "release/v1", "feature-safe_1"] {
            assert_eq!(validate_github_branch(good).unwrap(), good);
        }
        for bad in [
            "-c",
            "main..evil",
            "refs/@{upstream}",
            "release//next",
            "feature.lock",
            "bad branch",
            "bad\\branch",
        ] {
            assert!(validate_github_branch(bad).is_err(), "accepted {bad}");
        }
    }

    #[test]
    #[ignore = "clones a private repo + adds a commit to the throwaway smoketest repo; run: cargo test -- --ignored"]
    fn real_clone_and_refresh() {
        use crate::github::http_client;

        fn gh_token() -> String {
            let out = std::process::Command::new("gh")
                .args(["auth", "token"])
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }
        fn head(dest: &Path) -> String {
            let out = std::process::Command::new("git")
                .args(["-C", dest.to_str().unwrap(), "rev-parse", "HEAD"])
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }

        let token = gh_token();
        let base = std::env::temp_dir().join(format!("rh-clone-{}", std::process::id()));
        let dest = base.join("repo");
        let url = "https://github.com/hotredsam/rh-phase3-smoketest.git";

        clone_or_refresh(&base, url, &dest, "main", &token).unwrap();
        assert!(dest.join(".git").is_dir(), "clone should create a .git dir");
        // token must not leak into the saved remote config
        let cfg = std::fs::read_to_string(dest.join(".git").join("config")).unwrap();
        assert!(!cfg.contains(&token), "token leaked into .git/config");
        let before = head(&dest);

        // Create a new commit on the remote via the contents API.
        let path = format!("refresh-probe-{}.txt", std::process::id());
        let put = http_client()
            .unwrap()
            .put(format!(
                "https://api.github.com/repos/hotredsam/rh-phase3-smoketest/contents/{path}"
            ))
            .bearer_auth(&token)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2026-03-10")
            .json(&serde_json::json!({"message":"refresh probe","content":"eA==","branch":"main"}))
            .send()
            .unwrap();
        assert!(
            put.status().is_success(),
            "PUT contents failed: {}",
            put.status()
        );

        clone_or_refresh(&base, url, &dest, "main", &token).unwrap(); // refresh path
        let after = head(&dest);
        assert_ne!(before, after, "refresh should pull the new commit");

        std::fs::remove_dir_all(&base).ok();
    }
}
