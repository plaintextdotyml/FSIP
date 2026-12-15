#!/usr/bin/env bash
# Creates a clean public repository from the current commit: the tree of HEAD (or another
# revision) without history, checked for private data, as a single commit on branch `main`.
#
#   scripts/export-public.sh TARGET_DIR
#   scripts/export-public.sh --patterns ~/private-patterns.txt TARGET_DIR
#   scripts/export-public.sh --rev v0.1.0 --author "Jane Doe <jane@example.org>" TARGET_DIR
#
# Options:
#   --patterns FILE   project-specific private terms for scripts/check-private-data.sh
#                     (one extended regex per line; keep the file outside the repository;
#                     also read from FSIP_PRIVATE_PATTERNS)
#   --rev REV         revision to export (default: HEAD; uncommitted changes are NOT exported)
#   --author "N <E>"  author and committer of the commit (default: "The FSIP Authors <>")
#   --message MSG     commit message (default: "Initial public release")
#   --date DATE       commit date (default: now)
#   --force           replace TARGET_DIR if it already exists
#
# The export fails, and nothing is committed, if the private-data check finds anything.
set -euo pipefail
export LC_ALL=C

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REV=HEAD
AUTHOR="The FSIP Authors <>"
MESSAGE="Initial public release"
DATE=""
FORCE=0
PATTERNS="${FSIP_PRIVATE_PATTERNS:-}"
TARGET=""

die() { printf 'export-public: %s\n' "$*" >&2; exit 1; }

while (($#)); do
  case "$1" in
    --patterns) shift; PATTERNS="${1:-}" ;;
    --rev) shift; REV="${1:-}" ;;
    --author) shift; AUTHOR="${1:-}" ;;
    --message) shift; MESSAGE="${1:-}" ;;
    --date) shift; DATE="${1:-}" ;;
    --force) FORCE=1 ;;
    -h|--help) sed -n '2,20p' "$0"; exit 0 ;;
    -*) die "unknown option: $1 (see --help)" ;;
    *) TARGET="$1" ;;
  esac
  shift
done
[[ -n "$TARGET" ]] || die "missing TARGET_DIR (see --help)"
[[ "$AUTHOR" =~ ^(.+)\ \<(.*)\>$ ]] || die "--author must look like \"Name <email>\" (email may be empty)"
NAME="${BASH_REMATCH[1]}"
EMAIL="${BASH_REMATCH[2]}"

git -C "$ROOT" rev-parse --verify --quiet "$REV^{commit}" >/dev/null || die "unknown revision: $REV"
if [[ "$REV" == HEAD ]] && [[ -n "$(git -C "$ROOT" status --porcelain --untracked-files=no)" ]]; then
  echo "export-public: note: uncommitted changes in $ROOT are not part of the export" >&2
fi

TARGET="$(mkdir -p "$(dirname "$TARGET")" && cd "$(dirname "$TARGET")" && pwd)/$(basename "$TARGET")"
case "$TARGET/" in "$ROOT/"*) die "TARGET_DIR must be outside the repository" ;; esac
if [[ -e "$TARGET" ]]; then
  ((FORCE)) || die "$TARGET already exists (use --force to replace it)"
  rm -rf "$TARGET"
fi

STAGE="$(mktemp -d "${TARGET}.tmp.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT

echo "== Exporting $(git -C "$ROOT" rev-parse --short "$REV") into $TARGET"
git -C "$ROOT" archive --format=tar "$REV" | tar -x -C "$STAGE"

echo "== Checking for private data"
CHECK_ARGS=()
[[ -n "$PATTERNS" ]] && CHECK_ARGS=(--patterns "$PATTERNS")
"$STAGE/scripts/check-private-data.sh" ${CHECK_ARGS[@]+"${CHECK_ARGS[@]}"} "$STAGE" \
  || die "private-data check failed; nothing was exported"

echo "== Creating the repository"
git -C "$STAGE" init --quiet -b main
git -C "$STAGE" add --all
# Re-run the check on exactly the files that will be committed.
"$STAGE/scripts/check-private-data.sh" ${CHECK_ARGS[@]+"${CHECK_ARGS[@]}"} "$STAGE" >/dev/null \
  || die "private-data check failed on the staged files; nothing was exported"
COMMIT_ENV=(GIT_AUTHOR_NAME="$NAME" GIT_AUTHOR_EMAIL="$EMAIL" GIT_COMMITTER_NAME="$NAME" GIT_COMMITTER_EMAIL="$EMAIL")
if [[ -n "$DATE" ]]; then COMMIT_ENV+=(GIT_AUTHOR_DATE="$DATE" GIT_COMMITTER_DATE="$DATE"); fi
env "${COMMIT_ENV[@]}" git -C "$STAGE" -c commit.gpgsign=false -c user.useConfigOnly=false \
  commit --quiet --no-verify -m "$MESSAGE"

mv "$STAGE" "$TARGET"
trap - EXIT
echo "== Done: $(git -C "$TARGET" rev-list --count HEAD) commit, $(git -C "$TARGET" ls-files | wc -l | tr -d ' ') files"
git -C "$TARGET" log --format='   %h %an <%ae> %s' -1
echo "   Next: cd $TARGET && git remote add origin git@github.com:<owner>/<repo>.git && git push -u origin main"
