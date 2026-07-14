# Security model

Review Helper is a local, single-user macOS application, but repositories,
documents, model output, renderer messages, and remote GitHub state are all
treated as untrusted across their boundaries.

## Enforced trust boundaries

- **The model is read-only on repositories.** Normal planning, assessment,
  grill, chat, and learning requests can use only `Read`, `Grep`, and `Glob`.
  Shell and write/edit tools are denied centrally in the model request layer.
- **Web access is off by default.** Repository content and ordinary uploaded
  documents cannot silently activate `WebSearch` or `WebFetch`. The only web
  path is the visibly labeled, per-subject learning fallback the user enables.
- **The renderer is not an authority.** React asks Rust commands to perform
  filesystem, subprocess, database, Keychain, and GitHub operations. It never
  supplies a destructive sync action list to apply.
- **Model output is proposed, not executed.** Suggested decisions, features,
  and stack changes remain pending until the user approves them. Structured
  output is type-checked and length-bounded before persistence.
- **Database locks never span model or network calls.** Commands gather bounded
  state, release the connection mutex, perform slow work, then reacquire it for
  a short transaction.

Prompt fencing and labels are useful defense in depth, not the primary control.
The hard controls are tool allow-lists, server-side validation, path confinement,
transactions, and explicit confirmation.

## Repository import and GitHub credentials

The app imports the current `gh` CLI token into the macOS Keychain. The token is
never embedded in a clone URL, persisted in Git config, logged, or sent to the
renderer.

Before a token can reach Git, Rust re-fetches repository metadata from GitHub
and reconstructs the exact canonical URL:

```text
https://github.com/<owner>/<repo>.git
```

Clone and refresh reject alternate hosts, user-info, query strings, fragments,
and unsafe ref names. Git redirects and ambient credential helpers/config are
disabled for the authenticated operation. Imported source scanning refuses
symlinks that escape the clone root.

The token's scope is whatever the user's `gh auth login` granted. Private-repo
write and issue sync require meaningful GitHub access, so users should review
that authorization and sign out in Review Helper when it is no longer needed.

## GitHub sync safety

Sync uses an opaque, single-use preview ID stored only in Rust memory. Apply
never trusts actions returned by the renderer. Immediately before mutation it
revalidates the project, canonical repository, branch, plan version, generated
files, allowed deletion paths, issue actions, and current branch head.

Planning-file changes are assembled through GitHub's Git Data API and published
with one non-force branch reference move. Issue work is journaled durably before
remote writes and after each action so a partial remote result is visible and
recoverable. A consumed, expired, cross-project, stale, or replayed preview is
rejected and must be regenerated.

## Uploaded study material

Text extraction, chunking, and optional embedding happen before acquiring the
database lock. Subject creation plus document/chunk persistence commit in one
SQLite transaction; an indexing failure rolls back the subject instead of
reporting a false success. Retrieved excerpts are bounded and marked as
untrusted data before entering a prompt.

## Secrets and release credentials

- GitHub credentials live in the macOS Keychain.
- Apple certificates and notarization credentials live in GitHub Actions
  secrets or the credential holder's environment; they are never committed.
- `scripts/scan_secrets.py` runs in CI and should be run against every tracked
  file before release.
- The release workflow has no unsigned fallback. A tag build fails if any Apple
  credential is absent, and uploaded artifacts must pass strict `codesign`,
  `stapler`, Gatekeeper, and checksum verification.

## Dependency and code-quality gates

CI runs the frontend build and tests, Rust tests, `cargo fmt --check`, Clippy
with warnings denied, and the secrets scanner. A scheduled audit checks the
complete npm tree and `src-tauri/Cargo.lock` with RustSec. Local equivalents:

```sh
npm ci
npm test
npm run build
npm audit --audit-level=high
cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo audit --file src-tauri/Cargo.lock
python3 scripts/scan_secrets.py $(git ls-files)
```

RustSec may report informational warnings for transitive platform crates that
have no fixed upgrade path. Known vulnerabilities are release-blocking.

## Reporting a vulnerability

Do not open a public issue containing credentials, private repository content,
or a working exploit against user data. Contact the repository owner privately
with affected versions, impact, reproduction steps, and a minimal proof of
concept.
