#!/bin/sh
# Fetches release-cli pinned by version + SHA-256, for the GitLab release job.
#
# GitLab publishes versioned release-cli binaries in the generic package
# registry but NO signed checksums (verified 2026-12 — no .sha256 or
# checksums files exist at any version path). This pin is therefore
# fixity-only, same guarantee class as the appimagetool pin in the GitHub
# workflow: the hash below was verified at pin time on the maintainer
# machine — downloaded twice through independent paths (TLS curl on the
# host + busybox wget inside an alpine container, identical hashes) and the
# binary self-reports the exact pinned version — and CI comparison against
# it detects any post-pin substitution or corruption of the registry
# artifact. It does NOT protect against a compromised-at-source publish;
# that residual is documented in docs/RELEASE.md.
#
# Bumping: download the new version on the maintainer machine, verify the
# binary runs and self-reports the expected version, replace SHA256 and
# VERSION here. Full procedure: docs/RELEASE.md.
#
# Usage: fetch-release-cli.sh [dest]   (default /usr/local/bin/release-cli)
# POSIX sh + wget + sha256sum — runs in alpine (busybox) unchanged.
set -eu

VERSION="0.24.0"
SHA256="f979ef752c648b2804051b052a3a7624e06f6fd278b077905b3a51b6e86f0221"
DEST="${1:-/usr/local/bin/release-cli}"

URL="https://gitlab.com/api/v4/projects/gitlab-org%2Frelease-cli/packages/generic/release-cli/v${VERSION}/release-cli-linux-amd64"

wget -q -O "$DEST" "$URL"
echo "${SHA256}  ${DEST}" | sha256sum -c -
chmod +x "$DEST"

# Sanity assert beyond the hash: the artifact must execute and self-report
# the pinned version. Catches pin/bump mistakes (right hash, wrong version
# in the URL) rather than tampering — the hash already covers content.
reported=$("$DEST" --version 2>/dev/null | grep -o '[0-9][0-9.]*' | head -1)
if [ "$reported" != "$VERSION" ]; then
    echo "error: release-cli self-reports version '${reported}', expected '${VERSION}'" >&2
    exit 1
fi
echo "release-cli ${VERSION} fetched and verified."
