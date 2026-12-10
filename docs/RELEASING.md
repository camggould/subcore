# Releasing & Code Signing Subcore

Subcore keeps a single public repository with **zero personal Apple Team IDs, bundle IDs, or certificates committed to git**.

---

## 1. Local iOS Builds & TestFlight (`ios/`)

Xcode reads `ios/Signing.xcconfig`, which defaults to `com.subcore.companion` and optionally includes the gitignored `ios/LocalSigning.xcconfig`.

1. Copy the template once:
   ```bash
   cp ios/LocalSigning.xcconfig.example ios/LocalSigning.xcconfig
   ```
2. Fill in your Apple Developer Team ID and unique Bundle ID inside `ios/LocalSigning.xcconfig`:
   ```xcconfig
   DEVELOPMENT_TEAM = YOUR_TEAM_ID
   PRODUCT_BUNDLE_IDENTIFIER = com.yourname.subcore
   ```
3. Build & install directly onto your connected iPhone:
   ```bash
   ./scripts/deploy-ios.sh
   ```
4. Archive & upload to TestFlight (optional):
   ```bash
   cp ios/ExportOptions.plist.example ios/ExportOptions.plist
   # Replace YOUR_APPLE_TEAM_ID in ios/ExportOptions.plist (gitignored)
   ./scripts/deploy-ios.sh archive
   ```

---

## 2. Cutting a Signed & Notarized macOS `.dmg` Release

Every push of a `v*` tag triggers [`.github/workflows/release.yml`](../.github/workflows/release.yml), which tests, packages `Subcore.app` + `.dmg` for Apple Silicon, and creates a draft GitHub Release.

### One-Time Apple Developer ID Setup (for zero Gatekeeper warnings)

1. In **Xcode → Settings → Accounts → Manage Certificates → +**, create a **Developer ID Application** certificate (not "Apple Distribution", which is App Store only).
2. Open **Keychain Access**, select your `Developer ID Application: ...` certificate + its private key, right-click → **Export 2 items…** as `subcore-dev-id.p12` with a strong export password.
3. Base64-encode the `.p12` to your clipboard:
   ```bash
   base64 -i subcore-dev-id.p12 | pbcopy
   ```
4. Create an App-Specific Password at [account.apple.com](https://account.apple.com) → Sign-In and Security → App-Specific Passwords (for `notarytool`).
5. Add these 6 Repository Secrets in **GitHub → Settings → Secrets and variables → Actions**:
   - `APPLE_CERTIFICATE` — base64 contents of `subcore-dev-id.p12`
   - `APPLE_CERTIFICATE_PASSWORD` — password chosen in step 2
   - `APPLE_SIGNING_IDENTITY` — exact common name, e.g. `Developer ID Application: Your Name (TEAMID)`
   - `APPLE_ID` — your Apple Developer account email
   - `APPLE_PASSWORD` — the app-specific password from step 4
   - `APPLE_TEAM_ID` — your 10-character Apple Team ID

*(If those secrets are omitted, the workflow still builds an unsigned `.dmg` cleanly.)*

### Publish a Release

```bash
# Bump version in src-tauri/tauri.conf.json and src-tauri/Cargo.toml, commit, then tag:
git tag v0.2.0
git push origin v0.2.0
```

Review the generated draft release in GitHub Releases and click **Publish release**.
