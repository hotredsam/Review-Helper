//! GitHub sync-out — render the planning package (the `.planning/` docs + a
//! per-project CLAUDE.md) from the current plan/decisions/stack, then push it
//! and the per-phase issues behind a confirmed preview (idempotent). T1 is the
//! pure package renderer; T2–T4 add the GitHub writes.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub mod commands;
pub mod issues;

use crate::plan::store::{get_plan, PhaseView, PlanView};
use issues::{reconcile, IssueAction, IssueRef, PhasePlan};

/// One file in the planning package: a repo-relative path + its full contents.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PackageFile {
    pub path: String,
    pub content: String,
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.extend(ch.to_lowercase());
            prev_dash = false;
        } else if !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    let t = out.trim_matches('-');
    if t.is_empty() {
        "phase".into()
    } else {
        t.chars().take(40).collect()
    }
}

fn marker(status: &str) -> &'static str {
    match status {
        "done" => "[x]",
        "in_progress" => "[~]",
        _ => "[ ]",
    }
}

fn phase_filename(i: usize, title: &str) -> String {
    format!(".planning/phases/phase-{:02}-{}.md", i + 1, slug(title))
}

/// The package files for the current plan. Returns an empty Vec if there's no
/// plan yet (nothing to sync).
pub fn package(conn: &Connection, project_id: i64) -> Result<Vec<PackageFile>, String> {
    let project_name: String = conn
        .query_row(
            "SELECT name FROM projects WHERE id = ?1",
            [project_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let plan = match get_plan(conn, project_id)? {
        Some(p) => p,
        None => return Ok(vec![]),
    };
    Ok(render_package(&project_name, &plan))
}

/// Render the package from an in-memory plan (pure — easy to test).
pub fn render_package(project_name: &str, plan: &PlanView) -> Vec<PackageFile> {
    let mut files = vec![PackageFile {
        path: ".planning/PLAN.md".into(),
        content: render_plan_md(project_name, plan),
    }];
    for (i, ph) in plan.phases.iter().enumerate() {
        files.push(PackageFile {
            path: phase_filename(i, &ph.title),
            content: render_phase_md(i, ph),
        });
    }
    files.push(PackageFile {
        path: "CLAUDE.md".into(),
        content: render_claude_md(project_name, plan),
    });
    files
}

fn render_plan_md(project_name: &str, plan: &PlanView) -> String {
    let resume = plan
        .phases
        .iter()
        .find(|p| p.status != "done")
        .map(|p| format!("Resume at “{}”.", p.title))
        .unwrap_or_else(|| "All phases complete.".into());

    let mut s = format!("# Plan — {project_name}\n\n");
    s.push_str(&format!(
        "> {resume} Plan version {}. Managed by Review Helper.\n\n",
        plan.version
    ));
    if let Some(cs) = plan
        .current_state
        .as_deref()
        .filter(|c| !c.trim().is_empty())
    {
        s.push_str(&format!("## Current state\n\n{}\n\n", cs.trim()));
    }
    if let Some(body) = plan.body_md.as_deref().filter(|b| !b.trim().is_empty()) {
        s.push_str(&format!("## Overview\n\n{}\n\n", body.trim()));
    }
    s.push_str("## Phases\n\n| # | Phase | Status |\n|---|-------|--------|\n");
    for (i, ph) in plan.phases.iter().enumerate() {
        s.push_str(&format!(
            "| {} | {} | {} {} |\n",
            i + 1,
            ph.title,
            marker(&ph.status),
            ph.status
        ));
    }
    if !plan.decisions.is_empty() {
        s.push_str("\n## Decisions\n\n");
        for d in &plan.decisions {
            s.push_str(&format!("- **{}**: {}", d.topic, d.choice));
            if let Some(r) = d.rationale.as_deref().filter(|r| !r.is_empty()) {
                s.push_str(&format!(" — {r}"));
            }
            s.push('\n');
        }
    }
    let stack: Vec<&crate::plan::store::StackView> =
        plan.stack.iter().filter(|s| s.choice.is_some()).collect();
    if !stack.is_empty() {
        s.push_str("\n## Stack\n\n");
        for st in stack {
            s.push_str(&format!(
                "- {}: {}\n",
                st.pane,
                st.choice.as_deref().unwrap_or("")
            ));
        }
    }
    s
}

fn render_phase_md(i: usize, ph: &PhaseView) -> String {
    let mut s = format!("# Phase {}: {}\nStatus: {}\n", i + 1, ph.title, ph.status);
    if let Some(g) = ph.goal.as_deref().filter(|g| !g.trim().is_empty()) {
        s.push_str(&format!("\n{}\n", g.trim()));
    }
    s.push_str("\n## Tasks\n");
    for t in &ph.tasks {
        s.push_str(&format!("- {} {}", marker(&t.status), t.title));
        if let Some(v) = t.verification.as_deref().filter(|v| !v.trim().is_empty()) {
            s.push_str(&format!(" — Done when: {}", v.trim()));
        }
        s.push('\n');
    }
    s
}

/// Parse `owner` + `repo` from a GitHub https/ssh URL (or `owner/repo`).
pub fn parse_owner_repo(url: &str) -> Option<(String, String)> {
    let s = url.trim().trim_end_matches(".git");
    let rest = match s.split_once("github.com") {
        Some((_, r)) => r.trim_start_matches([':', '/']),
        None => s,
    };
    let mut parts = rest.split('/').filter(|p| !p.is_empty());
    let owner = parts.next()?.to_string();
    let repo = parts.next()?.to_string();
    (!owner.is_empty() && !repo.is_empty()).then_some((owner, repo))
}

fn owner_repo(conn: &Connection, project_id: i64) -> Result<(String, String, String), String> {
    let project = crate::projects::get(conn, project_id)?.ok_or("Project not found.")?;
    let url = project
        .github_repo_url
        .ok_or("Connect a GitHub repo first.")?;
    let (owner, repo) = parse_owner_repo(&url).ok_or("Couldn't parse the repo from its URL.")?;
    let default_branch = project.default_branch.unwrap_or_else(|| "main".into());
    Ok((owner, repo, default_branch))
}

/// Write the package files to a branch (idempotent — update in place by sha).
fn push_files(owner: &str, repo: &str, branch: &str, files: &[PackageFile]) -> Result<(), String> {
    for f in files {
        let sha = crate::github::api::file_sha(owner, repo, &f.path, branch)?;
        crate::github::api::put_file(
            owner,
            repo,
            &f.path,
            &f.content,
            &format!("Review Helper: sync {}", f.path),
            branch,
            sha.as_deref(),
        )?;
    }
    Ok(())
}

/// Push the planning package to the `planning` branch (created from the default
/// branch head if missing). Idempotent.
pub fn push_planning_branch(db: &crate::db::Db, project_id: i64) -> Result<usize, String> {
    // Read everything under a short lock, then drop it — the GitHub calls below
    // must never run while holding the global DB mutex (the apply_main_sync
    // discipline; holding it froze every other feature for the whole push).
    let (owner, repo, default_branch, files) = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        let (owner, repo, default_branch) = owner_repo(&conn, project_id)?;
        let files = package(&conn, project_id)?;
        (owner, repo, default_branch, files)
    };
    if files.is_empty() {
        return Err("No plan to sync yet — analyze or kick off a plan first.".into());
    }
    let head = crate::github::api::branch_head_sha(&owner, &repo, &default_branch)?;
    crate::github::api::ensure_branch(&owner, &repo, "planning", &head)?;
    push_files(&owner, &repo, "planning", &files)?;
    Ok(files.len())
}

fn latest_version(conn: &Connection, project_id: i64) -> Result<Option<i64>, String> {
    conn.query_row(
        "SELECT MAX(version) FROM plans WHERE project_id = ?1",
        [project_id],
        |r| r.get(0),
    )
    .optional()
    .map_err(|e| e.to_string())
    .map(Option::flatten)
}

/// The phases of the latest plan version as PhasePlans (for issue sync),
/// including any recorded issue number so matching survives renames.
fn phase_plans(conn: &Connection, project_id: i64) -> Result<Vec<PhasePlan>, String> {
    let Some(version) = latest_version(conn, project_id)? else {
        return Ok(vec![]);
    };
    type PhaseRow = (i64, String, String, Option<String>, String, Option<i64>);
    let rows: Vec<PhaseRow> = {
        let mut stmt = conn
            .prepare("SELECT id, marker, title, goal, status, github_issue_number FROM phases WHERE project_id = ?1 AND plan_version = ?2 ORDER BY idx")
            .map_err(|e| e.to_string())?;
        stmt.query_map(params![project_id, version], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })
        .and_then(Iterator::collect)
        .map_err(|e| e.to_string())?
    };
    let mut out = Vec::new();
    for (id, marker, title, goal, status, issue) in rows {
        let mut ts = conn
            .prepare("SELECT title, status FROM tasks WHERE phase_id = ?1 ORDER BY idx")
            .map_err(|e| e.to_string())?;
        let tasks: Vec<(String, String)> = ts
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))
            .and_then(Iterator::collect)
            .map_err(|e| e.to_string())?;
        out.push(PhasePlan {
            marker,
            title,
            goal,
            status,
            tasks,
            issue_number: issue.map(|n| n as u64),
        });
    }
    Ok(out)
}

const PREVIEW_TTL: std::time::Duration = std::time::Duration::from_secs(10 * 60);
const MAX_ACTIVE_PREVIEWS: usize = 32;

/// Everything a push-to-main would change — issue actions AND file deletions —
/// so the user previews ALL destructive operations before confirming. The
/// renderer receives an opaque id, never an apply-able action payload.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SyncPreview {
    pub preview_id: String,
    pub project_id: i64,
    pub expires_in_seconds: u64,
    pub issue_actions: Vec<IssueAction>,
    pub file_deletions: Vec<String>,
}

#[derive(Debug, Clone)]
struct StoredSyncPreview {
    view: SyncPreview,
    owner: String,
    repo: String,
    default_branch: String,
    branch_head: String,
    plan_version: i64,
    plans: Vec<PhasePlan>,
    files: Vec<PackageFile>,
    created: std::time::Instant,
}

/// Short-lived, process-local authorization records. Apply consumes a record
/// exactly once, so a renderer cannot forge, alter, replay, or cross-apply a
/// destructive action list.
#[derive(Default)]
pub struct SyncPreviewStore(std::sync::Mutex<std::collections::HashMap<String, StoredSyncPreview>>);

impl SyncPreviewStore {
    fn insert(&self, preview: StoredSyncPreview) -> Result<(), String> {
        let mut records = self.0.lock().map_err(|e| e.to_string())?;
        records.retain(|_, value| value.created.elapsed() <= PREVIEW_TTL);
        if records.len() >= MAX_ACTIVE_PREVIEWS {
            return Err("Too many active sync previews. Wait for an older preview to expire, then try again.".into());
        }
        records.insert(preview.view.preview_id.clone(), preview);
        Ok(())
    }

    fn take(&self, preview_id: &str, project_id: i64) -> Result<StoredSyncPreview, String> {
        let mut records = self.0.lock().map_err(|e| e.to_string())?;
        let Some(record) = records.get(preview_id) else {
            return Err(
                "That sync preview is unknown or was already applied. Generate a new preview."
                    .into(),
            );
        };
        if record.created.elapsed() > PREVIEW_TTL {
            records.remove(preview_id);
            return Err("That sync preview expired. Generate and confirm a new preview.".into());
        }
        if record.view.project_id != project_id {
            return Err("That sync preview belongs to a different project.".into());
        }
        records
            .remove(preview_id)
            .ok_or_else(|| "That sync preview was already applied.".to_string())
    }
}

fn secure_id(prefix: &str) -> Result<String, String> {
    use std::io::Read;

    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|e| format!("Could not create a secure sync preview id: {e}"))?;
    let random: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("{prefix}_{random}"))
}

fn valid_planning_deletion(path: &str) -> bool {
    path.starts_with(".planning/phases/")
        && path.len() > ".planning/phases/".len()
        && !path.contains("..")
        && !path.contains('\\')
}

fn remote_preview(
    owner: &str,
    repo: &str,
    default_branch: &str,
    plans: &[PhasePlan],
    files: &[PackageFile],
) -> Result<(Vec<IssueAction>, Vec<String>), String> {
    let mut existing: Vec<IssueRef> = crate::github::api::list_issues(owner, repo)?
        .into_iter()
        .map(|issue| IssueRef {
            number: issue.number,
            title: issue.title,
            body: issue.body,
            state: issue.state,
            labels: issue.labels,
        })
        .collect();
    existing.sort_by_key(|issue| issue.number);
    let issue_actions = reconcile(&existing, plans);

    let keep: std::collections::HashSet<&str> =
        files.iter().map(|file| file.path.as_str()).collect();
    let mut file_deletions: Vec<String> =
        crate::github::api::list_dir(owner, repo, ".planning/phases", default_branch)?
            .into_iter()
            .map(|(path, _)| path)
            .filter(|path| !keep.contains(path.as_str()))
            .collect();
    if file_deletions
        .iter()
        .any(|path| !valid_planning_deletion(path))
    {
        return Err(
            "GitHub returned an unsafe planning-file deletion path; nothing was applied.".into(),
        );
    }
    file_deletions.sort();
    Ok((issue_actions, file_deletions))
}

/// The outcome of an applied sync (partial-success aware).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SyncResult {
    pub operation_id: String,
    pub status: String,
    pub files_pushed: usize,
    pub issues_applied: usize,
    pub files_deleted: usize,
    pub failures: Vec<String>,
    pub recovery: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SyncOperation {
    pub operation_id: String,
    pub project_id: i64,
    pub repository: String,
    pub branch: String,
    pub plan_version: i64,
    pub status: String,
    pub issue_actions_total: usize,
    pub next_issue_index: usize,
    pub issues_applied: usize,
    pub files_total: usize,
    pub deletions_total: usize,
    pub files_committed: bool,
    pub failures: Vec<String>,
    pub started_at_unix: u64,
    pub updated_at_unix: u64,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn operation_key(project_id: i64) -> String {
    format!("sync.operation.{project_id}")
}

fn save_operation(db: &crate::db::Db, operation: &mut SyncOperation) -> Result<(), String> {
    operation.updated_at_unix = unix_now();
    let json = serde_json::to_string(operation).map_err(|e| e.to_string())?;
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    crate::settings::set(&conn, &operation_key(operation.project_id), &json)
}

pub fn last_sync_operation(
    db: &crate::db::Db,
    project_id: i64,
) -> Result<Option<SyncOperation>, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    crate::settings::get(&conn, &operation_key(project_id))?
        .map(|json| serde_json::from_str(&json).map_err(|e| e.to_string()))
        .transpose()
}

/// Read-only preview of the push-to-main: issue reconciliation + the stale
/// phase docs that would be pruned. Nothing is written.
pub fn preview_main_sync(
    db: &crate::db::Db,
    previews: &SyncPreviewStore,
    project_id: i64,
) -> Result<SyncPreview, String> {
    // Same lock discipline as apply/push: short lock for reads, no lock during
    // the GitHub network calls.
    let (owner, repo, default_branch, plan_version, plans, files) = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        let (owner, repo, default_branch) = owner_repo(&conn, project_id)?;
        let plan_version = latest_version(&conn, project_id)?.ok_or("No plan to sync.")?;
        let plans = phase_plans(&conn, project_id)?;
        let files = package(&conn, project_id)?;
        (owner, repo, default_branch, plan_version, plans, files)
    };
    if files.is_empty() {
        return Err("No plan to sync yet — analyze or kick off a plan first.".into());
    }
    let branch_head = crate::github::api::branch_head_sha(&owner, &repo, &default_branch)?;
    let (issue_actions, file_deletions) =
        remote_preview(&owner, &repo, &default_branch, &plans, &files)?;
    let head_after = crate::github::api::branch_head_sha(&owner, &repo, &default_branch)?;
    if branch_head != head_after {
        return Err(
            "The GitHub branch changed while the preview was being generated. Try again.".into(),
        );
    }

    let view = SyncPreview {
        preview_id: secure_id("preview")?,
        project_id,
        expires_in_seconds: PREVIEW_TTL.as_secs(),
        issue_actions,
        file_deletions,
    };
    previews.insert(StoredSyncPreview {
        view: view.clone(),
        owner,
        repo,
        default_branch,
        branch_head,
        plan_version,
        plans,
        files,
        created: std::time::Instant::now(),
    })?;
    Ok(view)
}

/// Apply the CONFIRMED preview: push the package, replay the exact issue actions
/// the user saw, and delete exactly the files shown. Re-runs/partials are safe
/// (idempotent); failures are collected, not silently swallowed.
///
/// Takes the `Db` (not a held connection) on purpose: the global DB mutex is
/// locked only for the brief reads up front and the issue-number write at the
/// end — never across the slow GitHub network I/O in between, so a sync (or a
/// hung request) can't freeze the rest of the app.
pub fn apply_main_sync(
    db: &crate::db::Db,
    previews: &SyncPreviewStore,
    project_id: i64,
    preview_id: &str,
) -> Result<SyncResult, String> {
    let preview = previews.take(preview_id, project_id)?;
    // Read everything the network phase needs under a short lock, then drop it.
    let (owner, repo, default_branch, version, plans, files) = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        let (owner, repo, default_branch) = owner_repo(&conn, project_id)?;
        let version = latest_version(&conn, project_id)?.ok_or("No plan to sync.")?;
        let plans = phase_plans(&conn, project_id)?;
        let files = package(&conn, project_id)?;
        (owner, repo, default_branch, version, plans, files)
    };
    if files.is_empty() {
        return Err("No plan to sync yet — analyze or kick off a plan first.".into());
    }
    if owner != preview.owner
        || repo != preview.repo
        || default_branch != preview.default_branch
        || version != preview.plan_version
        || plans != preview.plans
        || files != preview.files
    {
        return Err(
            "The project or plan changed after this preview. Generate and confirm a new preview."
                .into(),
        );
    }

    let branch_head = crate::github::api::branch_head_sha(&owner, &repo, &default_branch)?;
    if branch_head != preview.branch_head {
        return Err(
            "The GitHub branch changed after this preview. Generate and confirm a new preview."
                .into(),
        );
    }
    let (current_actions, current_deletions) =
        remote_preview(&owner, &repo, &default_branch, &plans, &files)?;
    let head_after = crate::github::api::branch_head_sha(&owner, &repo, &default_branch)?;
    if head_after != preview.branch_head
        || current_actions != preview.view.issue_actions
        || current_deletions != preview.view.file_deletions
    {
        return Err(
            "GitHub changed after this preview. Generate and confirm a new preview.".into(),
        );
    }

    let started_at_unix = unix_now();
    let mut operation = SyncOperation {
        operation_id: secure_id("sync")?,
        project_id,
        repository: format!("{owner}/{repo}"),
        branch: default_branch.clone(),
        plan_version: version,
        status: "in_progress".into(),
        issue_actions_total: preview.view.issue_actions.len(),
        next_issue_index: 0,
        issues_applied: 0,
        files_total: files.len(),
        deletions_total: preview.view.file_deletions.len(),
        files_committed: false,
        failures: vec![],
        started_at_unix,
        updated_at_unix: started_at_unix,
    };
    // The journal must exist before the first remote mutation.
    save_operation(db, &mut operation)?;

    let mut failures = Vec::new();

    // Apply issue actions first. Each action is idempotent or marker-addressable,
    // and progress is journaled before and after the network call. Planning files
    // do not move until every issue action succeeds.
    let mut recorded: Vec<(String, u64)> = Vec::new();
    let mut issues_applied = 0;
    for (index, action) in preview.view.issue_actions.iter().enumerate() {
        operation.next_issue_index = index;
        if let Err(error) = save_operation(db, &mut operation) {
            failures.push(format!(
                "journal before issue action {}: {error}",
                index + 1
            ));
            break;
        }
        match action {
            IssueAction::Create {
                marker,
                title,
                body,
                state,
                labels,
            } => {
                let lab: Vec<&str> = labels.iter().map(String::as_str).collect();
                match crate::github::api::create_issue(&owner, &repo, title, body, &lab) {
                    Ok(num) => {
                        recorded.push((marker.clone(), num)); // record even if the close below fails
                        if state == "closed" {
                            if let Err(e) = crate::github::api::close_issue(&owner, &repo, num) {
                                failures.push(format!("close new #{num}: {e}"));
                            }
                        }
                        issues_applied += 1;
                    }
                    Err(e) => failures.push(format!("create '{title}': {e}")),
                }
            }
            IssueAction::Update {
                number,
                marker,
                title,
                body,
                state,
                labels,
            } => {
                if *number == 0 {
                    failures.push(format!("update '{title}': invalid issue number 0, skipped"));
                    continue;
                }
                let lab: Vec<&str> = labels.iter().map(String::as_str).collect();
                match crate::github::api::update_issue(
                    &owner, &repo, *number, title, body, state, &lab,
                ) {
                    Ok(()) => {
                        recorded.push((marker.clone(), *number));
                        issues_applied += 1;
                    }
                    Err(e) => failures.push(format!("update #{number}: {e}")),
                }
            }
            IssueAction::Close { number, .. } => {
                if *number == 0 {
                    failures.push("close: invalid issue number 0, skipped".into());
                    continue;
                }
                match crate::github::api::close_issue(&owner, &repo, *number) {
                    Ok(()) => issues_applied += 1,
                    Err(e) => failures.push(format!("close #{number}: {e}")),
                }
            }
        }
        operation.next_issue_index = index + 1;
        operation.issues_applied = issues_applied;
        operation.failures = failures.clone();
        if let Err(error) = save_operation(db, &mut operation) {
            failures.push(format!("journal after issue action {}: {error}", index + 1));
            break;
        }
    }
    if !recorded.is_empty() {
        // Re-acquire the lock only for this short write — never held during the
        // network calls above.
        let mut conn = db.0.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for (marker, number) in &recorded {
            tx.execute(
                "UPDATE phases SET github_issue_number = ?1 WHERE project_id = ?2 AND plan_version = ?3 AND marker = ?4",
                params![*number as i64, project_id, version, marker],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
    }

    // Land all planning file updates and stale-file deletions in one Git commit
    // and one non-force ref move. A failure leaves the branch entirely unchanged.
    let mut files_pushed = 0;
    let mut files_deleted = 0;
    if failures.is_empty() {
        let file_payload: Vec<(String, String)> = files
            .iter()
            .map(|file| (file.path.clone(), file.content.clone()))
            .collect();
        match crate::github::api::commit_files_atomically(
            &owner,
            &repo,
            &default_branch,
            &preview.branch_head,
            &file_payload,
            &preview.view.file_deletions,
            "Review Helper: sync planning package",
        ) {
            Ok(()) => {
                files_pushed = files.len();
                files_deleted = preview.view.file_deletions.len();
                operation.files_committed = true;
            }
            Err(error) => failures.push(format!("atomic planning commit: {error}")),
        }
    }

    operation.status = if failures.is_empty() {
        "completed".into()
    } else {
        "partial".into()
    };
    operation.issues_applied = issues_applied;
    operation.failures = failures.clone();
    if let Err(error) = save_operation(db, &mut operation) {
        failures.push(format!("finalize sync journal: {error}"));
        operation.status = "partial".into();
    }
    let recovery = if failures.is_empty() {
        "Sync completed; no recovery is required.".to_string()
    } else {
        "Generate a new preview. Review Helper will reconcile marker-owned issues and will only move planning files in one atomic commit after the remaining issue actions succeed.".to_string()
    };

    Ok(SyncResult {
        operation_id: operation.operation_id,
        status: operation.status,
        files_pushed,
        issues_applied,
        files_deleted,
        failures,
        recovery,
    })
}

fn render_claude_md(project_name: &str, plan: &PlanView) -> String {
    let mut s = format!(
        "# CLAUDE.md — {project_name}\n\nStanding rules for building this project. Generated by Review Helper from the plan; re-read before each task.\n\n"
    );
    s.push_str("## How to work\n\n- Work one phase at a time, in order; see `.planning/PLAN.md` and the phase files.\n- Tick a task only when its \"Done when\" check passes. Keep commits atomic.\n- Small, single-responsibility files; handle the unhappy paths as you build.\n\n");
    let stack: Vec<&crate::plan::store::StackView> =
        plan.stack.iter().filter(|s| s.choice.is_some()).collect();
    if !stack.is_empty() {
        s.push_str("## Stack\n\n");
        for st in stack {
            s.push_str(&format!(
                "- {}: {}\n",
                st.pane,
                st.choice.as_deref().unwrap_or("")
            ));
        }
        s.push('\n');
    }
    if !plan.decisions.is_empty() {
        s.push_str("## Key decisions\n\n");
        for d in &plan.decisions {
            s.push_str(&format!("- {}: {}", d.topic, d.choice));
            if let Some(r) = d.rationale.as_deref().filter(|r| !r.is_empty()) {
                s.push_str(&format!(" — {r}"));
            }
            s.push('\n');
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_connection;
    use crate::plan::parse::{GenDecision, GenPhase, GenStack, GenTask, GeneratedPlan};
    use crate::plan::store::save_generated_plan;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        init_connection(&conn).unwrap();
        conn
    }

    #[test]
    fn package_reflects_plan_and_carries_status_markers() {
        let mut conn = db();
        conn.execute(
            "INSERT INTO projects (name, kind) VALUES ('Demo','new')",
            [],
        )
        .unwrap();
        let pid = conn.last_insert_rowid();
        let plan = GeneratedPlan {
            current_state: "Early scaffold.".into(),
            body_md: "## Arc".into(),
            confidence: "low".into(),
            notes: "".into(),
            phases: vec![
                GenPhase {
                    title: "Setup".into(),
                    goal: "Runs".into(),
                    tasks: vec![GenTask {
                        title: "Init".into(),
                        body: "".into(),
                        verification: "it runs".into(),
                    }],
                },
                GenPhase {
                    title: "Build".into(),
                    goal: "Core".into(),
                    tasks: vec![GenTask {
                        title: "Core".into(),
                        body: "".into(),
                        verification: "works".into(),
                    }],
                },
            ],
            decisions: vec![GenDecision {
                topic: "DB".into(),
                choice: "SQLite".into(),
                rationale: "simple".into(),
                alternatives: "".into(),
                consequences: "".into(),
            }],
            stack: GenStack {
                frontend: Some("React".into()),
                backend: None,
                database: Some("SQLite".into()),
                deployment: None,
                pipes: None,
            },
        };
        let v = save_generated_plan(&mut conn, pid, &plan).unwrap();
        // Complete the first phase so the package shows a status marker + resume.
        conn.execute("UPDATE phases SET status='done' WHERE project_id=?1 AND plan_version=?2 AND title='Setup'", rusqlite::params![pid, v]).unwrap();

        let files = package(&conn, pid).unwrap();
        let plan_md = &files
            .iter()
            .find(|f| f.path == ".planning/PLAN.md")
            .unwrap()
            .content;
        assert!(plan_md.contains("[x] done"), "done marker present");
        assert!(
            plan_md.contains("[ ] not_started"),
            "not-started marker present"
        );
        assert!(
            plan_md.contains("Resume at “Build”."),
            "resume points to first not-done phase"
        );
        assert!(plan_md.contains("DB") && plan_md.contains("SQLite"));

        assert!(files
            .iter()
            .any(|f| f.path == ".planning/phases/phase-01-setup.md"));
        assert!(files
            .iter()
            .any(|f| f.path == ".planning/phases/phase-02-build.md"));
        let claude = &files
            .iter()
            .find(|f| f.path == "CLAUDE.md")
            .unwrap()
            .content;
        assert!(claude.contains("Stack") && claude.contains("React"));
    }

    #[test]
    fn parses_owner_repo_from_various_urls() {
        assert_eq!(
            parse_owner_repo("https://github.com/hotredsam/Review-Helper.git"),
            Some(("hotredsam".into(), "Review-Helper".into()))
        );
        assert_eq!(
            parse_owner_repo("https://github.com/o/r"),
            Some(("o".into(), "r".into()))
        );
        assert_eq!(
            parse_owner_repo("git@github.com:o/r.git"),
            Some(("o".into(), "r".into()))
        );
        assert_eq!(parse_owner_repo("o/r"), Some(("o".into(), "r".into())));
        assert_eq!(parse_owner_repo("not a url"), None);
    }

    #[test]
    fn no_plan_yields_empty_package() {
        let conn = db();
        conn.execute(
            "INSERT INTO projects (name, kind) VALUES ('Empty','new')",
            [],
        )
        .unwrap();
        let pid = conn.last_insert_rowid();
        assert!(package(&conn, pid).unwrap().is_empty());
    }

    #[test]
    fn preview_store_rejects_cross_project_use_and_replay() {
        let store = SyncPreviewStore::default();
        let view = SyncPreview {
            preview_id: "test-preview".into(),
            project_id: 1,
            expires_in_seconds: PREVIEW_TTL.as_secs(),
            issue_actions: vec![IssueAction::Close {
                number: 9,
                title: "Old".into(),
            }],
            file_deletions: vec![".planning/phases/phase-01.md".into()],
        };
        store
            .insert(StoredSyncPreview {
                view,
                owner: "owner".into(),
                repo: "repo".into(),
                default_branch: "main".into(),
                branch_head: "abc".into(),
                plan_version: 1,
                plans: vec![],
                files: vec![],
                created: std::time::Instant::now(),
            })
            .unwrap();

        let wrong_project = store.take("test-preview", 2).unwrap_err();
        assert!(wrong_project.contains("different project"));
        assert!(store.take("test-preview", 1).is_ok());
        let replay = store.take("test-preview", 1).unwrap_err();
        assert!(replay.contains("already applied"));
    }

    #[test]
    fn deletion_paths_are_confined_to_generated_phase_files() {
        assert!(valid_planning_deletion(
            ".planning/phases/phase-01-setup.md"
        ));
        for bad in [
            "README.md",
            ".planning/PLAN.md",
            ".planning/phases/../PLAN.md",
            ".planning/phases\\phase-01.md",
        ] {
            assert!(!valid_planning_deletion(bad), "accepted {bad}");
        }
    }

    #[test]
    fn sync_operation_journal_round_trips_in_durable_settings() {
        let db = crate::db::Db(std::sync::Mutex::new(db()));
        let mut operation = SyncOperation {
            operation_id: "sync-test".into(),
            project_id: 7,
            repository: "owner/repo".into(),
            branch: "main".into(),
            plan_version: 3,
            status: "partial".into(),
            issue_actions_total: 4,
            next_issue_index: 2,
            issues_applied: 2,
            files_total: 5,
            deletions_total: 1,
            files_committed: false,
            failures: vec!["network unavailable".into()],
            started_at_unix: 1,
            updated_at_unix: 1,
        };
        save_operation(&db, &mut operation).unwrap();
        assert_eq!(last_sync_operation(&db, 7).unwrap(), Some(operation));
        assert!(last_sync_operation(&db, 8).unwrap().is_none());
    }
}
