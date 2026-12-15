#!/usr/bin/env bash
# Replaces the placeholder GitHub repository `fsip-org/fsip` in all tracked text files
# (README badges and links, Cargo metadata, issue templates, changelog, …).
#
#   scripts/set-github-repo.sh OWNER/NAME            replace and list the changed files
#   scripts/set-github-repo.sh --dry-run OWNER/NAME  only list the files that would change
#
# Run it once in the public repository after creating it on GitHub, then review with
# `git diff` and commit.
set -euo pipefail
export LC_ALL=C

PLACEHOLDER="fsip-org/fsip"
DRY=0
REPO=""
while (($#)); do
  case "$1" in
    --dry-run|-n) DRY=1 ;;
    -h|--help) sed -n '2,9p' "$0"; exit 0 ;;
    -*) echo "Unknown option: $1 (see --help)" >&2; exit 2 ;;
    *) REPO="$1" ;;
  esac
  shift
done
[[ "$REPO" =~ ^[A-Za-z0-9][A-Za-z0-9-]*/[A-Za-z0-9._-]+$ ]] || { echo "Usage: $0 [--dry-run] OWNER/NAME" >&2; exit 2; }
if [[ "$REPO" == "$PLACEHOLDER" ]]; then echo "Nothing to do: $REPO is the placeholder itself."; exit 0; fi

cd "$(dirname "${BASH_SOURCE[0]}")/.."
mapfile -t FILES < <(git grep -lI -F "$PLACEHOLDER" -- . ':!scripts/set-github-repo.sh' ':!scripts/set-github-repo.ps1' || true)
if ((${#FILES[@]} == 0)); then echo "No file contains $PLACEHOLDER."; exit 0; fi

for f in "${FILES[@]}"; do
  if ((DRY)); then
    echo "would change: $f"
  else
    # Plain string replacement (no regex), keeps line endings and file mode.
    PLACEHOLDER="$PLACEHOLDER" REPO="$REPO" perl -pi -e 's/\Q$ENV{PLACEHOLDER}\E/$ENV{REPO}/g' "$f"
    echo "changed: $f"
  fi
done
((DRY)) || echo "Done. Review with 'git diff' and commit."
