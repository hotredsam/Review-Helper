# Review Helper remediation — 2026-07-13

This pass addressed the July repository audit without rebuilding completed
product phases. Finding IDs below match that audit.

## Finding disposition

| ID | Disposition | Evidence |
|---|---|---|
| RH-001 | Fixed | Destructive sync apply consumes a server-held, opaque, single-use preview ID. Renderer-provided action lists are no longer accepted. Project, repository, branch, plan, issue actions, generated files, deletion paths, and branch head are revalidated immediately before mutation. |
| RH-002 | Fixed | Default model requests expose only `Read`, `Grep`, and `Glob`. Web tools require the explicit, labeled learning fallback; regression tests cover both paths. |
| RH-003 | Fixed | Authenticated Git operations accept only the canonical GitHub HTTPS clone URL reconstructed from server-fetched repository identity. Redirects, ambient credential helpers/config, alternate hosts, user-info, queries, fragments, and unsafe refs are rejected. |
| RH-004 | Pipeline fixed; credential proof pending | Tag releases now fail when any Apple secret is absent. Tauri signs/notarizes with those secrets, and a post-build script requires Developer ID authority, hardened runtime, stapled tickets, Gatekeeper acceptance, and valid checksums before a draft release is created. A final signed artifact cannot be produced or proven without the credential holder's certificate and notary account. |
| RH-005 | Fixed | Node 20 is pinned for CI; test storage and Tauri event mocks are deterministic. The frontend suite is 103/103 green. |
| RH-006 | Fixed | The audit workflow targets the real Rust lockfile and installs before auditing the complete npm tree. Known high-severity PDF/XML advisories were removed by upgrading `pdf-extract`/`lopdf`, `plist`/`quick-xml`, and the fixable `anyhow` warning. npm and RustSec report zero vulnerability-class advisories. |
| RH-007 | Fixed | Uploaded-subject creation and retrieval-index rows commit in one SQLite transaction after extraction/chunking/embedding. Forced storage failure proves the subject row rolls back. |
| RH-008 | Fixed | Planning-file changes publish through one non-force Git ref update. Issue progress is durably journaled around every remote action, stale previews are consumed, and partial outcomes require fresh reconciliation. |
| RH-009 | Fixed | The Rust tree is formatted. CI runs `cargo fmt --check` and Clippy across all targets with warnings denied. |
| RH-010 | Fixed in the current tree | Generated `graphify-out/` artifacts are removed and ignored. Published Git history was not rewritten because that is a coordinated destructive repository operation requiring separate approval. |
| RH-011 | Owner decision required | No repository license was invented. Choosing legal distribution terms remains with the owner. |
| RH-012 | Fixed | README, security model, engineering handoff, plan index, and release guide now reflect the current implementation, test counts, trust boundaries, CI, sync recovery, bundle policy, and release process. |
| RH-013 | Fixed | Feature panes are lazy-loaded. The largest production JavaScript chunk fell from about 534 KB to about 230 KB, and a 500 KiB build budget is enforced. |

## Verification record

- Frontend: 22 files, 103 tests passed.
- Backend: 166 tests passed, 13 credential/model/hardware tests ignored by default.
- Rust formatting: clean.
- Clippy: clean with warnings denied across all targets.
- npm audit: zero vulnerabilities.
- RustSec: zero vulnerability-class advisories; remaining informational warnings
  are incompatible transitive platform families without a direct upgrade path.
- Production frontend: largest JavaScript chunk about 225 KiB.
- Layout QA: 14 representative panes at both 1200×800 and 900×640; 28/28
  combinations passed runtime-error, viewport-clipping, horizontal-overflow, and
  vertical-scroll reachability checks.
- Native packaging: unsigned local `.app` bundling completed. Signed/notarized
  verification remains credential-gated as described under RH-004.
- Workflow YAML, release shell syntax, bundle/layout scripts, and secrets gate:
  clean.

The release flow follows the current [Tauri macOS signing guidance](https://v2.tauri.app/distribute/sign/macos/)
and Apple's [notarization workflow guidance](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow).
