# Releasing Review Helper for macOS

Public artifacts must be Developer ID signed, notarized by Apple, stapled, and
verified. Unsigned or ad-hoc artifacts are development builds and must never be
attached to a public release.

## One-time repository setup

Export the **Developer ID Application** certificate as a password-protected
`.p12`, then add these GitHub Actions repository secrets:

- `APPLE_CERTIFICATE` — base64-encoded `.p12` contents
- `APPLE_CERTIFICATE_PASSWORD` — the `.p12` export password
- `APPLE_SIGNING_IDENTITY` — full `Developer ID Application: … (TEAMID)` identity
- `APPLE_ID` — the Apple account used for notarization
- `APPLE_PASSWORD` — an app-specific password, not the account password
- `APPLE_TEAM_ID` — the ten-character Developer Team ID

Generate the certificate value without line wrapping:

```sh
openssl base64 -A -in DeveloperIDApplication.p12 -out certificate-base64.txt
```

Never commit the certificate, its password, or Apple credentials.

## Automated release

1. Update and commit the version in `package.json`, `src-tauri/Cargo.toml`, and
   `src-tauri/tauri.conf.json`.
2. Run the full local verification suite.
3. Push a matching annotated tag such as `v0.2.0`.
4. The Release workflow builds the `.app` and `.dmg`. Tauri imports the
   certificate, applies the hardened-runtime signature, submits the artifacts
   to Apple, waits for notarization, and staples the tickets.
5. `scripts/verify-macos-release.sh` rejects the build unless `codesign`,
   `stapler`, and Gatekeeper assessments all pass. It then creates the ZIP and
   `SHA256SUMS`.
6. Inspect the generated draft GitHub release and publish it only after a clean
   Mac install-and-launch smoke test.

The workflow deliberately fails when any credential is missing. It does not
publish an unsigned fallback.

## Local credential-holder build

The same Tauri path can be run locally with all six environment variables set:

```sh
npm ci
npm run tauri build -- --bundles app,dmg
scripts/verify-macos-release.sh v0.2.0
```

The final verification must report a Developer ID authority, hardened runtime,
valid staple, and Gatekeeper acceptance for both the app and disk image.
