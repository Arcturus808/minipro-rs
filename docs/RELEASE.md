# Release Procedure

Full release-prep procedure for minipro-rs. The invariants that apply to
everyday work (`[skip ci]` on all commits, never commit to `main`, never
push tags casually, version fields must match) are in AGENTS.md — this doc
is the how-to for the release task itself.

## Keep GUI and CLI versions in sync

All version numbers in the repo must match for any given release:

| File | Field | Example |
|------|-------|---------|
| `Cargo.toml` (workspace root) | `version` | `0.2.4` |
| `gui/src-tauri/Cargo.toml` | `version` | `0.2.4` |
| `gui/src-tauri/tauri.conf.json` | `version` | `0.2.4` |
| `gui/package.json` | `version` | `0.2.4` |

**Why:** The project is a monorepo with a single tag (`v0.2.4`) that
triggers builds for both the CLI and GUI. If versions drift:

- GUI installer filenames will show the wrong version (e.g.,
  `MINIPRO-RS_0.2.0_x64.msi` inside a `v0.2.3` release)
- Users get confused about which version they have
- Changelogs become unreliable

**CI version verification:** The GitHub Actions release workflow has a
`verify-versions` job that runs before any builds. It checks that all four
version fields match the tag name. If any file is out of sync, the build
fails immediately with a clear error message.

## Local Linux verification (run before the checklist)

**MSRV policy:** the CLI/core floor tracks the rustc shipped in current
Debian stable (1.85 as of Trixie — see AGENTS.md). `minipro-tui` floors at
1.88 via ratatui 0.30 and is excluded from every 1.85 command below;
`gui/src-tauri` declares 1.88 in its own workspace. These recipes run
check + test + clippy on 1.85 — deliberately stricter than the GitLab
`msrv` job (check only), so lint-level divergence gets fixed at release
prep rather than rediscovered on the next MSRV bump.

Before tagging, verify the CLI workspace builds and passes tests on Linux.
This catches MSRV regressions, missing system deps, and `cfg(unix)` issues
before they burn release-pipeline minutes. This is a maintainer
optimization — external contributors never trigger our CI (GitLab runs on
`main` pushes, GitHub Actions on tags), so it is not a contribution gate.

**Scope:** this validates the CLI/core workspace only. The Tauri GUI's
Linux build has heavier system dependencies and is covered separately
below as an optional step. On the 1.85 toolchain `minipro-tui` is
excluded from every command (`--workspace --exclude minipro-tui`) —
ratatui 0.30 floors it at Rust 1.88, mirroring the CI `msrv` job.

Pick whichever recipe matches your platform:

### One-command check (recommended)

```bash
scripts/msrv-check.sh
```

Runs the full gate — check + test + clippy on 1.85 — via a `wslc`
`rust:1.85` container on Git Bash/Windows, or `cargo +1.85` (rustup) on
Linux. Encapsulates `RUSTUP_TOOLCHAIN` and the `minipro-tui` exclusion so
they can't be forgotten. The manual recipes below cover environments the
script doesn't (plain WSL distro without `wslc`, non-rustup setups).

### Native Linux

```bash
cargo +1.85 check --workspace --exclude minipro-tui --locked && \
  cargo test --all --locked && \
  cargo clippy --all-targets -- -D warnings
```

### WSL (Windows — default distro)

Build inside the WSL filesystem, not `/mnt/c`: `/mnt` paths are slow (9P
bridge) and inherit Windows case-insensitivity, which can mask path-case
bugs that would fail on real Linux. For release verification, clone the
repo inside WSL — this also validates the committed tree (what CI sees)
rather than a possibly-dirty working copy.

```bash
# one-time setup:
wsl -d Ubuntu -u root -- apt install -y build-essential pkg-config libssl-dev
wsl -d Ubuntu -- curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
wsl -d Ubuntu -- bash -c "source ~/.cargo/env && rustup install 1.85"

# the check itself:
wsl -d Ubuntu -- bash -c "source ~/.cargo/env && \
  git clone /mnt/<your-repo-path> ~/minipro-rs-check && \
  cd ~/minipro-rs-check && \
  cargo +1.85 check --workspace --exclude minipro-tui --locked && \
  cargo test --all --locked && \
  cargo clippy --all-targets -- -D warnings"
```

### WSL containers (wslc) — Windows, no Docker needed

WSL ≥ 2.9.3 ships `wslc.exe` — Microsoft's built-in Linux-container CLI
(GA 2026-09-29). Same `rust:1.85` image, no Docker Desktop install:

```bash
MSYS_NO_PATHCONV=1 wslc run --rm \
  -v "C:/path/to/minipro-rs:/src" \
  -v wslc-cargo-registry:/usr/local/cargo/registry \
  -e CARGO_TARGET_DIR=/cargo-target -e RUSTUP_TOOLCHAIN=1.85 \
  -w /src rust:1.85 \
  sh -c "cargo check --workspace --exclude minipro-tui --locked && \
         cargo test --workspace --exclude minipro-tui --locked && \
         cargo clippy --workspace --exclude minipro-tui --all-targets -- -D warnings"
```

Notes:

- The host side of `-v` takes a **Windows path** (`D:/...` or `C:\...`).
  `MSYS_NO_PATHCONV=1` is required from Git Bash — without it Git Bash
  mangles the `host:container` spec into a Windows path list. From
  PowerShell/cmd, drop the prefix (it doesn't parse there anyway).
- **`RUSTUP_TOOLCHAIN=1.85` is required** — modern `rust:` images are
  rustup-based, and the repo's `rust-toolchain.toml` (pinned to the dev
  toolchain, not the MSRV) overrides the image tag. Without the env var
  the check silently runs on the dev toolchain and proves nothing about
  MSRV. `CARGO_TARGET_DIR` keeps Linux build artifacts out of the
  mounted `target/` dir so they can't mix with Windows ones.
- The named `wslc-cargo-registry` volume persists the crate cache across
  runs; otherwise every run re-downloads all dependencies (~1–2 min
  extra on a fast connection).
- The mount reports as `drvfs` (same bridge as WSL `/mnt`), so file I/O
  is Windows-mount speed — fine for this check's scale.

### Docker (any platform with Docker Desktop / Engine)

```bash
docker run --rm -v "$PWD:/src" -w /src \
  -e CARGO_TARGET_DIR=/cargo-target -e RUSTUP_TOOLCHAIN=1.85 \
  rust:1.85 \
  sh -c "cargo check --workspace --exclude minipro-tui --locked && \
         cargo test --workspace --exclude minipro-tui --locked && \
         cargo clippy --workspace --exclude minipro-tui --all-targets -- -D warnings"
```

Uses the same `rust:1.85` image as the GitLab `msrv` job, so results match
CI closely. `RUSTUP_TOOLCHAIN=1.85` is required for the same reason as in
the wslc recipe — `rust-toolchain.toml` would otherwise override the image
tag. (On Windows/macOS the bind mount is slower than a native filesystem —
for a pure release check, cloning inside the container is equally valid.)

### GUI workspace check (conditional — evaluate mechanically)

The `gui/src-tauri` workspace needs Tauri's Linux system dependencies
(webkit2gtk, appindicator — see `gui/README.md` for the current package
list, which drifts between distros).

**Decide whether to run this by checking what changed since the last
release tag** — do not treat it as discretionary:

```bash
git diff --name-only v<last-tag>..HEAD -- \
  gui/src-tauri/Cargo.toml gui/src-tauri/Cargo.lock \
  gui/package.json gui/src-tauri/tauri.conf.json \
  .github/workflows/ .gitlab-ci.yml
```

- **Diff empty** → skip; the release pipeline covers GUI bundling anyway.
- **Diff non-empty AND Tauri system deps already installed** → run:
  `cargo check --locked --manifest-path gui/src-tauri/Cargo.toml`
- **Diff non-empty AND deps not installed** → do NOT install the Tauri dep
  stack just for this check (large detour). Note it in the release commit
  and let CI validate the GUI build.

This check validates code compilation, not .deb/.AppImage bundling — the
release pipeline remains the authority on packaging.

## Release checklist

1. Update all four version fields above, plus the `minipro-core = "X.Y"`
   example in `README.md` ("Third-party GUIs" + "Using `minipro-core` as a
   library" — it drifts silently otherwise).
2. Add a `## [X.Y.Z]` section to `CHANGELOG.md` (CI extracts this for
   release notes).
3. Resync the lockfiles' workspace-member version entries and stage
   `Cargo.lock` + `gui/src-tauri/Cargo.lock`. Any cargo resolution command
   does this minimally — `cargo metadata --format-version 1 > /dev/null`
   in the root and again in `gui/src-tauri`; the resulting diff should be
   only the bumped `version` lines (a handful per lockfile). Do **not** use
   `cargo generate-lockfile` for this — it regenerates from scratch and
   drifts every dependency to its newest semver-compatible release,
   including crates requiring a rustc newer than the MSRV floor (observed
   at the 0.16.0 release: it pulled `tauri-plugin-dialog` 2.9.0, which
   requires Rust 1.94 against the GUI's 1.88 floor — and even the 1.93
   dev toolchain).
4. Run `cargo deny check` (supply-chain audit — see below).
5. **Refresh stale screenshots** (`docs/screenshots/` — the same PNGs are
   embedded in the README and the forum post). Two drift causes:
   - *Version-bearing shots are stale every release by definition* —
     the GUI top bar and TUI border title render the version. Current
     set: `minipro_rs_dark.png`, `minipro_rs_light.png`,
     `minipro_rs_tui.png`, `hex_editor_tui.png`, `config_view_tui.png`
     (every full-window TUI capture carries the border title — the
     set is derived, not memorized: `config_view_tui.png` went
     undocumented as version-bearing until the 0.17.0 prep re-derived
     it). Re-derive it with
     `grep -rn "pkg.version\|CARGO_PKG_VERSION" gui/src crates/minipro-tui`
     in case a new surface picks up a version string.
   - *Appearance drift* — any other PNG showing a UI surface that
     visibly changed since it was captured (the per-change rule in
     AGENTS.md keeps this rare).
   - *Missing coverage* — major UI screens that shipped with no
     screenshot at all (the TUI config editor went seven releases
     uncaptured). Refreshing existing shots does nothing for these;
     check the changelog for new screens and capture them.
   Conventions: same framing as the originals (GUI window 1602×950, TUI
   terminal ~1064×576); follow the capture protocol in
   `docs/SCREENSHOTS.md` — division of labor (agent orchestrates, the
   maintainer executes the physical/UI steps), processing pipeline
   (`scripts/process-screenshot.ps1`, with `-Crop` for terminal captures
   only — never GUI shots), and the scene recipe for every committed
   shot; **mask the serial in every shot** — GUI:
   Settings → Privacy → Mask serial number + a fake value; TUI:
   `MINIPRO_SERIAL_OVERRIDE=<same fake>` (canonical:
   `K7M4Q9X2T6V8P3R5W1Z0HABC`, also the GUI's built-in default). Build
   the bumped binaries first (`npm run tauri -- build` for the GUI exe,
   `cargo build --release -p minipro-tui` for the TUI) so the rendered
   version matches the tag. View each PNG before folding it into the
   release commit to confirm a fake serial is displayed — a real serial
   in a tagged release lives in history permanently.
6. Commit with message like `chore(release): bump version to X.Y.Z`.
   Release commits are the only commits that drop `[skip ci]` — the point
   is to run a full pipeline verifying fmt, clippy, tests, and builds
   before tagging.
7. Create the tag `vX.Y.Z`. **The tagged commit must not carry
   `[skip ci]`** — lightweight tags have no message, so both GitLab and
   GitHub evaluate the marker on the commit the tag points at, and a
   marked commit silently skips both release pipelines (this happened on
   v0.13.0's first tag, which sat on a marked merge commit). Whether the
   tag lands on the bump commit or a merge commit, that commit's message
   must be marker-free.
8. Push the commit and tag to `origin` (GitLab). The GitLab push mirror
   replicates branches and tags to GitHub automatically, but with a delay
   (seconds to minutes).
9. If GitHub Actions doesn't trigger within a few minutes, push the tag
   directly: `git push github vX.Y.Z`.
10. Let CI build and release everything consistently.
11. Post-release: update the EEVblog thread's first post (version header +
    new features). The BBCode source is kept locally, not in the repo —
    layout convention: screenshots arranged in `[table]` grids with
    explicit `width=` sizing and italic captions, not the README's inline
    arrangement. The post's `[img]` URLs load `docs/screenshots/` from
    `main`, so step 5's refreshed PNGs appear automatically — only add
    `[img]` markup for genuinely new shots.

**Release artifact set** (both pipelines): `minipro` CLI + `minipro-tui`
terminal UI — bundled together in the Unix `.tar.gz` and shipped as two
standalone `.exe`s on Windows (see `.github/workflows/release.yml` and
`.gitlab-ci.yml`). The TUI follows the workspace version (`version.workspace`)
so there is no fifth version field to bump; it requires Rust 1.88 (ratatui
0.30) and is excluded from the 1.85 MSRV job.

## crates.io publishing — `publish:crates` job

Every release tag also publishes the library crates (`rar4`,
`minipro-core`) to crates.io via **Trusted Publishing**: the job exchanges
a GitLab OIDC JWT for a short-lived token — no API token is stored
anywhere. The job is `publish:crates` (deploy stage,
`scripts/crates-publish.sh`), runs only on tags, and is **idempotent** —
a version already on crates.io is skipped, so `rar4` (whose
version is deliberately decoupled from the app) doesn't break releases it
doesn't change in, and a failed run can simply be retried.

Publish order is forced: `rar4` → wait for it to appear in the
crates.io *sparse index* → `minipro-core` (`cargo publish` resolves the
`rar4` dep through crates.io; the API can see a fresh version
before the index can, hence the poll).

### One-time setup (per crate)

crates.io → crate page → **Settings → Trusted Publishing → Add → GitLab**:

- **Namespace**: `arcturus8081`
- **Project**: `minipro-rs`
- **Workflow filepath**: `.gitlab-ci.yml`
- **Environment**: `release` (must match the job's `environment:` key)

The crate must exist first — trusted-publishing config lives on the crate
page, so the very first publish of each crate is manual (see below).
Once the auto-publish has shipped a version end-to-end, optionally enable
**"Require trusted publishing for all new versions"** (the checkbox labeled
"Trusted Publishing only" in crates.io docs) — it disables API-token
publishes entirely, so only this pipeline can publish. Enabled for both
`rar4` and `minipro-core` after v0.14.1 proved the OIDC path.

### What the OIDC trust is bound to

The trusted-publisher entry matches an exact identity: GitLab issuer +
repository `arcturus8081/minipro-rs` + workflow filepath `.gitlab-ci.yml`
+ environment `release`. `publish:crates` fails (token exchange rejected)
if it stops running under that identity:

- the project moves to a different GitLab namespace/repo
- the project's CI/CD configuration file changes away from
  `.gitlab-ci.yml` (Settings → CI/CD) — `include:` splits are fine, the
  claim tracks the entry-point file, not included fragments
- the publish job moves into a child/different pipeline file
- the publish moves to another forge entirely (e.g. GitHub Actions —
  a separate GitHub trusted-publisher entry would be needed; crates.io
  supports multiple publishers per crate)

Fix before tagging, not after: update the settings page (crate owners can
always edit it — the "require" checkbox only removes the token *fallback*,
not the ability to change the config) or register the new identity as a
second publisher first. Worst case is a failed publish job — the job is
idempotent, so retrying after the fix just works.

### First publish (manual, one-time)

Both crates need one manual `cargo publish` with a short-lived API token
(crates.io → Account Settings → API Tokens → New Token; scopes
`publish-new` + `publish-update`; shortest expiry offered). Keep the token
out of files and shell history:

```bash
read -s CARGO_REGISTRY_TOKEN && export CARGO_REGISTRY_TOKEN
(cd crates/rar4 && cargo publish)
# wait ~1–2 min for the sparse index to see rar4, then:
(cd crates/minipro-core && cargo publish)
unset CARGO_REGISTRY_TOKEN   # then revoke the token in crates.io settings
```

Run from a clean checkout of the tagged commit — the published tarball
must match the tag, not an arbitrary working tree.

## Supply-chain audit (cargo-deny)

Run `cargo deny check` during release prep to scan for known
vulnerabilities, license issues, and non-crates.io sources. This is a
**local-only** check — no CI job, to conserve compute minutes. The config
is `deny.toml` at the repo root.

```bash
# One-time install:
cargo install cargo-deny

# Check CLI workspace (run from repo root):
cargo deny check

# Check GUI workspace (Tauri has its own Cargo.lock with 530+ crates):
cd gui/src-tauri && cargo deny --config ../../deny.toml check
```

This checks:
- **Advisories** — known vulnerabilities from the
  [RustSec advisory database](https://rustsec.org/advisories/)
- **Licenses** — all dependencies have GPL-3.0-or-later compatible licenses
- **Sources** — all crates come from crates.io (no git dependencies)

If `cargo deny check` reports advisories, evaluate each one:

- **Critical/high severity** — update the affected dependency before
  releasing
- **Low severity / unmaintained** — document in the release notes if
  accepted
- **False positive** — add the advisory ID to `ignore = []` in `deny.toml`
  with a comment explaining why

## Release toolchain pins — update procedures

The release pipelines on both forges pin their executables rather than
floating. GitHub: actions by commit SHA, Node by exact version + SHA-256,
the Tauri CLI as an exact devDependency, appimagetool by SHA-256. GitLab:
`release-cli` by version + SHA-256, all Docker images tag+digest. Each pin
is a deliberate reviewable bump — never update them as a side effect of
unrelated work.

### Node version + hashes (`.nvmrc` + workflow `env`)

`.nvmrc` carries the exact version (e.g. `24.24.0`) and the three
`NODE_SHA256_*` values in `.github/workflows/release.yml` must match the
dist archives of that same version. Bump procedure:

```bash
VERSION=24.X.Y   # the new exact version, without the leading v
# Trust anchor: the release keyring from the nodejs/release-keys repo,
# cross-checked against the key fingerprints documented in the nodejs/node
# README ("Release keys"). Fetch fresh at each bump — releasers rotate.
curl -fsSLo nodejs-keyring.kbx \
  https://github.com/nodejs/release-keys/raw/HEAD/gpg/pubring.kbx
curl -fsSLO "https://nodejs.org/dist/v${VERSION}/SHASUMS256.txt.asc"
gpgv --keyring ./nodejs-keyring.kbx --output SHASUMS256.txt SHASUMS256.txt.asc
# gpgv must report a good signature from a documented Node.js releaser.
grep -E "node-v${VERSION}-(linux-x64.tar.xz|darwin-arm64.tar.gz|win-x64.zip)" SHASUMS256.txt
```

Put the version in `.nvmrc` and the three hashes into the workflow `env`
block in the same commit, then validate the frontend chain locally on the
new runtime. The CI download step compares only — the verification above is
what makes the committed hashes trustworthy.

### Action SHA pins

Every `uses:` in the workflow is `<owner>/<repo>@<full-sha> # <version>`.
To bump one: resolve the upstream tag to its commit (e.g.
`git ls-remote https://github.com/<owner>/<repo> refs/tags/<tag>`), review
the upstream diff since the previously pinned commit, then update the SHA
and the comment together. `dtolnay/rust-toolchain` publishes no versioned
releases — pin a `master` commit and keep the explicit `toolchain: stable`
input (a SHA pin gives the action no ref name to infer the toolchain from).

### Tauri CLI (`@tauri-apps/cli` devDependency)

Exact-pinned in `gui/package.json`. Bump deliberately with
`cd gui && npm install -D --save-exact @tauri-apps/cli@<version>` and keep
it at or ahead of the `tauri` crate version in
`gui/src-tauri/Cargo.lock` — the CLI drives the bundler, backwards not
forwards. `tauri-action` auto-detects the dependency and uses the
lockfile-verified local copy; no workflow change is needed.

### appimagetool SHA-256 (AppImage repair fallback)

The hash guards a rare repair path. When it fails because upstream
published a new continuous build, download the new binary, inspect what it
is (a legitimate appimagetool release, not just a matching hash), and
update the hash with a comment refresh.

### release-cli version + SHA-256 (`scripts/fetch-release-cli.sh`)

The GitLab release job fetches `release-cli` through
`scripts/fetch-release-cli.sh`, pinned by version and hash — never inline
the URL into `.gitlab-ci.yml` or revert to the `latest` package path.
GitLab publishes versioned binaries but **no signed checksums** (verified
2026-12), so the pin is fixity-only, same class as the appimagetool pin:
it detects post-pin substitution of the registry artifact, while pin-time
trust is the TLS download from GitLab's own project plus the binary
self-reporting the expected version. Bump procedure: on the maintainer
machine, download the new version's `release-cli-linux-amd64` from the
versioned package path (`.../generic/release-cli/v<X.Y.Z>/…`), verify it
executes and `--version` reports exactly that version, then update
`VERSION` and `SHA256` in the script together. The script is POSIX sh and
testable in any Linux container before committing:

```bash
docker run --rm -v "$PWD:/src" alpine sh /src/scripts/fetch-release-cli.sh /tmp/rc
# or wslc on Windows — must print "fetched and verified"
```

### Docker image digest pins (`.gitlab-ci.yml`)

Every `image:` in `.gitlab-ci.yml` uses the `name:tag@sha256:` form — the
tag documents intent, the digest enforces fixity (registry tags are
mutable; official images rebuild in place for base-OS CVEs). Bump
procedure: resolve the current digest for the desired tag
(`docker buildx imagetools inspect <name>:<tag>`, or pull + inspect
locally), then update tag and digest **together** in every job that uses
the image. Consequences to understand before relaxing this:

- Digest pins freeze base-image security rebuilds. Accepted deliberately:
  toolchain/distro versions in this repo are already bump events (MSRV
  policy, rust-toolchain channel), so image refreshes ride those same
  deliberate commits rather than arriving unnoticed.
- Very old digests can eventually be garbage-collected upstream; the
  failure mode is a loud image-pull error on the first job, never a silent
  behavioral change. Treat it as a bump prompt.
- The rpm/msi job image is `fedora:<version>` — never `fedora:latest`.
  When Fedora ships a new release, evaluate whether the packaging jobs
  should move and pin the new version+digest in the same commit.

### Validating GitLab CI changes

Everything except the tag-gated `release`/`publish:crates` jobs runs in
any pipeline. After merging CI changes, fire a manual web-trigger pipeline
on `main` (GitLab → Build → Pipelines → Run pipeline) and check every job
goes green — that exercises the digest-pinned image pulls, the rpm
packaging path, and the deploy jobs for real. The tag-only jobs are first
exercised by a real tag; their failure modes are loud and retryable, and
their downloadable pieces (`release-cli`) are covered by the
locally-testable scripts above.

### Validating GitHub workflow changes

`workflow_dispatch` is enabled on the release workflow for exactly this:
after pushing, dispatch it manually against the branch (Actions → Release →
Run workflow). It runs the full matrix, skips the strict tag/version match
(the four version files are still cross-checked against each other), and
produces a **draft** release named after the branch — inspect the logs for
the exact Node/npm/CLI versions and confirm no `npm install -g` occurs,
then **delete the draft release and tag**. Real releases remain tag pushes
only.

## Git remotes — GitLab is primary, GitHub is a push mirror

The repo has multiple remotes. `origin` is GitLab (primary). GitLab has a
push mirror to GitHub (`github` remote). Both branches and tags mirror
automatically, but the mirror has latency — it is not instant. If you need
GitHub Actions to trigger immediately (e.g., for a release), push the tag
directly to `github` instead of waiting for the mirror:

```bash
git push origin main          # GitLab (mirrors to GitHub with delay)
git push origin vX.Y.Z        # GitLab (mirrors to GitHub with delay)
git push github vX.Y.Z        # Immediate — triggers GitHub Actions right away
```

## Rebuild the GUI after bumping

The version badge in the GUI reads from `gui/package.json` at Vite build
time. If you bump `package.json` but only run `cargo build --release`
(without `npm run tauri -- build`), the stale embedded frontend persists. Always
run `npm run tauri -- build` after any frontend or version change.

## Testing installers on a dev machine — clean up afterward

Running the NSIS `.exe` installer with `/D=<path>` to inspect what it lays
down is a **real install**, not a dry run — even pointed at a scratch dir
it writes persistent machine state:

- An Uninstall entry (`HKCU\Software\Microsoft\Windows\CurrentVersion\
  Uninstall\MINIPRO-RS-GUI`) pointing at that path
- The install-state key `HKCU\Software\minipro\MINIPRO-RS-GUI`, whose
  `(default)` value is the INSTDIR — **later installers (MSI included)
  read this as the remembered install location and offer it as the
  default destination**
- Start Menu / Desktop shortcuts targeting that path

If that directory is later deleted without uninstalling (e.g., pointed at
a temp dir that Windows cleans), all three become orphans: Settings →
Apps → Uninstall fails with "cannot find uninstall.exe", the next
installer defaults to the stale path, and the stale same-named shortcut
collides with the new one (MSI **Warning 1946** on `System.AppUserModel.ID`).

**Either** run the produced `uninstall.exe` when finished testing, **or**
test in Windows Sandbox / a VM. If it's already orphaned, remove
`HKCU\Software\minipro\MINIPRO-RS-GUI`, the matching `Uninstall\` entry,
and any `.lnk` targeting the dead path.

## Bumping the MSRV

MSRV: CLI/core 1.85, GUI 1.88. Under the Debian-stable policy the natural
trigger for bumping the CLI/core floor is a new Debian stable release
shipping a newer rustc — not "a dep wants a newer feature" (raising the
floor for a dependency is a deliberate policy decision, not a routine
update). When bumping either, update ALL of these files in the same commit:

1. `Cargo.toml` — root workspace `rust-version` (CLI)
2. `gui/src-tauri/Cargo.toml` — `rust-version` (GUI)
3. `README.md` — Linux support section + badge
4. `gui/README.md` — prerequisites section
5. `AGENTS.md` — the MSRV references in the cross-distro verification notes
   and the tech stack table
6. `.gitlab-ci.yml` — the `msrv:` job's `image: rust:X.Y` tag (if the CLI
   MSRV changes)

Missing any of these causes user-reported discrepancies (see GitLab work
item #5).
