# Review Helper — engineering handoff

_Updated 2026-07-13 on `codex/review-helper-remediation`._

Review Helper is a native macOS planning and study app. Code mode assesses a
repository, grills missing requirements, records decisions, builds a phased
plan, and synchronizes that plan to GitHub. Learning mode turns documents or a
described goal into scoped modules, notes, flashcards, quizzes, and a grounded
tutor.

## Current health

- Frontend: React 19, TypeScript 5.8, Tailwind 4, Zustand 5, Vite 8.
- Backend: Tauri 2, Rust 2021, bundled SQLite through `rusqlite`.
- Tests: 103 frontend tests; 166 Rust tests pass and 13 credential/model/hardware
  tests are ignored by default.
- Build: section-level lazy loading; the largest production JavaScript chunk is
  about 225 KiB and a 500 KiB budget is enforced after every build.
- Dependencies: npm audit reports zero known vulnerabilities. RustSec reports
  zero known vulnerabilities; informational warnings remain in transitive
  platform crates.
- Native packaging: an unsigned local `.app` bundle builds successfully.
  Public release verification still requires the Apple secrets in `RELEASE.md`.

All original phases through 21 remain complete. The current branch is a focused
remediation pass over the existing implementation, not a rebuild of those
phases.

## Commands

```sh
npm ci
npm run tauri dev
npm run qa:layout        # with `npm run dev` already running on port 1420

npm test
npm run build
npm audit --audit-level=high

cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo audit --file src-tauri/Cargo.lock

python3 scripts/scan_secrets.py $(git ls-files)
```

The first native build is slow because SQLite and whisper.cpp compile from
source. CI installs CMake before Rust compilation. Vite uses strict port 1420 in
development.

## Architecture

The React renderer owns presentation and intent. Typed wrappers in `src/api/`
invoke Rust commands; feature stores in `src/store/` own client state. The main
feature panes are lazy-loaded in `MainPane.tsx`, while direct pane imports remain
available to isolated tests.

Rust owns every privileged boundary:

- `db.rs` opens one mutex-protected SQLite connection, applies idempotent
  migrations through `user_version = 10`, and enables foreign keys, WAL,
  `synchronous=NORMAL`, and a busy timeout.
- `model/` exposes one provider interface. Default requests allow only
  `Read`, `Grep`, and `Glob`; shell/write tools are denied. Web tools require the
  explicit learning fallback constructor.
- `github/` owns Keychain access, canonical repository validation, GitHub HTTP,
  and hardened clone/refresh commands.
- `sync/` computes previews, holds opaque preview IDs in Rust memory, journals
  issue progress, and publishes planning files atomically through one Git ref
  update.
- `learning/` prepares extraction/chunks/embeddings without a DB lock and then
  commits subject plus index rows in one transaction.
- `profile/` records bounded behavioral evidence and maintains editable local
  Markdown profile files.
- `transcribe/` captures the microphone and runs local Whisper inference.

Long model and network operations must never hold the database mutex. Gather
bounded state under a short lock, release it, perform the slow call, then use a
short transaction for validated results.

## Security invariants

These are implementation constraints, not documentation promises:

1. Model requests that inspect user repositories are read-only and offline.
2. Repository or document text is untrusted data, even for a local app.
3. The renderer cannot authorize destructive work by returning an action list.
4. GitHub credentials may reach only canonical `github.com/<owner>/<repo>.git`
   operations reconstructed and revalidated in Rust.
5. Model suggestions remain pending until explicit approval.
6. Planning deletions are confined to generated `.planning/phases/` paths.
7. A sync preview is single-use, time-bounded, project-bound, and revalidated
   against current local and remote state immediately before mutation.
8. Subject and retrieval-index creation succeed or roll back together.
9. Public release artifacts must be Developer ID signed, notarized, stapled,
   Gatekeeper-accepted, and checksummed; there is no unsigned fallback.

See `SECURITY.md` for the detailed threat model.

## GitHub sync flow

`sync_main_preview` returns presentation data plus an opaque preview ID. The
action plan itself stays server-side. `sync_main_apply` consumes that ID once,
then checks the project, canonical repository, branch, plan version, generated
files, deletion confinement, issue actions, and branch head again.

Issue mutations are not transactionally atomic with GitHub's issue API. To make
partial outcomes recoverable, the app writes a durable operation journal before
remote work and advances it after each issue action. Planning files move only
after all issue actions succeed, using Git blobs/tree/commit followed by one
non-force ref update. Any retry starts with a fresh preview.

## Data and persistence

The database lives in the Tauri app-data directory. Repository clones live
under its `clones/` child. Profile Markdown lives under `profile/`. The GitHub
token uses macOS Keychain service `com.reviewhelper.app`.

Do not casually change the Tauri identifier `com.reviewhelper.app`: although
Tauri warns about the `.app` suffix, changing it also changes the app-data
location. A future rename needs an explicit database/profile/clone migration and
Keychain compatibility plan.

The schema has evolved beyond the original `.planning/schema.sql` through ten
idempotent migrations. Add new schema changes as a new migration and regression
test; never edit an existing user's database shape in place.

## CI and release

`.github/workflows/ci.yml` runs on `macos-15` and gates secrets, frontend build,
frontend tests, Rust tests, Rust formatting, Clippy with warnings denied, and a
backend build. `.github/workflows/audit.yml` checks the full npm tree and the
actual `src-tauri/Cargo.lock` each week.

Tag releases use `.github/workflows/release.yml`. The tag must match all three
application version files. Six Apple secrets are required; Tauri signs and
notarizes, then `scripts/verify-macos-release.sh` verifies the app and DMG before
creating the ZIP and checksums. GitHub receives a draft release only.

## Repository map

```text
src/                         React renderer
  api/                       typed Tauri command wrappers
  components/                shell and feature panes
  components/learning/       study workspace
  store/                     Zustand feature stores
  test/                      Vitest/Testing Library suites
src-tauri/
  src/lib.rs                 app setup and command registry
  src/db.rs                  connection policy and migrations
  src/model/                 provider boundary and tool policy
  src/github/                auth, API, clone hardening
  src/sync/                  preview/apply and operation journal
  src/learning/              ingest, retrieval, study engine
scripts/
  check-bundle-size.mjs      production chunk budget
  scan_secrets.py            deterministic secret gate
  verify-macos-release.sh    signature/notary/Gatekeeper checks
.github/workflows/           CI, dependency audit, CodeQL, release
.planning/                   historical plan, decisions, phase records
```

Generated `graphify-out/` reports are ignored and no longer belong in source
control. History was not rewritten; removing old generated blobs from published
Git history would require a separately approved coordinated rewrite.

## Remaining owner or credential decisions

- Add the Apple repository secrets and run a clean-Mac signed/notarized launch
  before publishing the first public release.
- Choose the repository's license. No license has been inferred or added because
  that changes the legal terms under which the project is distributed.
- The local chat-provider slot remains intentionally unavailable; Claude CLI is
  the implemented model provider and Ollama is used only for optional embeddings.
- GitHub issue sync remains one-way by product decision.
- App Store distribution remains out of scope.

## Engineering conventions

- Read `AGENTS.md`, `CLAUDE.md`, and the relevant current plan before changing
  behavior.
- Do not rebuild phases marked done; add a bounded remediation or new phase.
- Keep command names and argument keys synchronized across Rust registration and
  `src/api/`; the IPC contract test enforces this.
- Build model work through the central request constructors so tool policy cannot
  drift at call sites.
- Preserve explicit cancellation and hard timeouts for model work.
- Use theme tokens, keyboard semantics, and accessible labels for UI changes.
- Add a regression test that fails on the old behavior for every bug fix.
- Commit logical slices only after the secrets gate and relevant tests pass.
