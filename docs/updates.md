# Signed updates for Windows x64

## First release

1. Use a trusted checkout of `oshoubber/Silah` on a machine with Node.js and the GitHub CLI. Authenticate with `gh auth login` using an account that manages repository Actions secrets.
2. From the repository root, run `node scripts/setup-update-key.mjs` **once**, before publishing an updater-enabled version. The script generates an Ed25519 pair, sends the base64 PKCS#8 private key through stdin to the repository Actions secret `SILAH_UPDATE_KEY`, and writes only the 32-byte public key to `assets/update.pub`. The initial development pin has no retained private key and must be replaced. Never commit a private key. Restrict write access to the release workflow and main branch.
3. Commit the new public key with the updater. Check that the numeric version in `Cargo.toml` and `Cargo.lock` is newer than all existing version tags. Push to `main`. The Windows release workflow checks formatting, runs tests and Clippy, packages the app and signs the final EXE metadata. It refuses a missing or mismatched key. An existing or higher tag skips publication.
4. Check the release for `Silah.exe`, `Silah-win-x64.zip`, `SHA256SUMS.txt`, `update.json` and `update.json.sig`. Users on older releases need to download the first updater-enabled build once. For the next release, bump the version and push to main as usual.

Do not regenerate the signing key for each build. Clients trust the key compiled into their EXE. Losing the secret requires a new manual bootstrap. The manifest signature is separate from Windows Authenticode.

## Checks and recovery

The host reads the public GitHub latest-release endpoint in a background worker. It stores daily check preferences, the successful check time and any offered version in `%LOCALAPPDATA%\Silah\updates.json`. Offline automatic checks retry quietly with backoff. Manual checks report failures. Checks send no settings or readings.

After a click, the host fetches metadata and a raw 64-byte Ed25519 signature from the selected version tag. The signature covers the original JSON bytes. The app checks identity, target, portable distribution, version, filename, byte count and SHA-256. It stages the EXE in a sibling folder ending in `.silah-update`. A copy of the running build verifies again and waits for the editor and controller to exit cleanly. Normal device shutdown releases managed outputs and stops the display worker. Control can pause during restart.

The helper keeps `previous.exe` until the restarted host has heard from the editor. A failed replacement or launch reopens the prior build. It never kills a running controller. If startup stalls, the backup is retained. If interrupted before replacement, the original EXE remains in place. After a power loss, open the original path first. If it cannot start, exit Silah and recover the verified previous release from the backup or GitHub. The next healthy startup cleans stale staging files.

Run `cargo test --locked --offline` for version, signature, payload, scheduling, draft, control and staging tests. Use `./scripts/package.ps1 -StageOnly` for local build verification without replacing the working EXE. Keep disposable test keys, simulated downloads and test processes isolated from the actual installation.

To exercise the complete update on Windows, run `pwsh -File scripts/tests/update/run.ps1` with Node.js and the release build tools installed. It builds two disposable versions under `target`, replaces networking in those copies with a local reader, and runs only simulated hosts and panels on an invisible desktop. It checks process counts, read-only relaunch, restored drafts, hashes and failure cases. The test prints the screenshot directory.
