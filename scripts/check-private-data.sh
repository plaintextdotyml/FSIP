#!/usr/bin/env bash
# Checks a source tree for data that must not be published: private keys, key files,
# public IP addresses, personal home paths, local rating logos and editor/OS junk.
#
#   scripts/check-private-data.sh [DIR]                     check DIR (default: repository root)
#   scripts/check-private-data.sh --patterns FILE [DIR]     additionally reject every extended
#                                                           regular expression in FILE (one per
#                                                           line, case-insensitive, # comments)
#
# FILE is meant for project-specific private terms (real domains, names, server addresses).
# Keep it OUTSIDE the repository, otherwise it would publish exactly what it protects.
# The environment variable FSIP_PRIVATE_PATTERNS can name the file instead of --patterns.
#
# Exit code 0: nothing found; 1: findings (listed on stderr); 2: usage error.
set -euo pipefail
export LC_ALL=C

PATTERNS="${FSIP_PRIVATE_PATTERNS:-}"
DIR=""
while (($#)); do
  case "$1" in
    --patterns) shift; PATTERNS="${1:-}"; [[ -n "$PATTERNS" ]] || { echo "--patterns needs a file" >&2; exit 2; } ;;
    -h|--help) sed -n '2,15p' "$0"; exit 0 ;;
    -*) echo "Unknown option: $1 (see --help)" >&2; exit 2 ;;
    *) DIR="$1" ;;
  esac
  shift
done
DIR="${DIR:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
[[ -d "$DIR" ]] || { echo "Not a directory: $DIR" >&2; exit 2; }
cd "$DIR"

found=0
report() { printf 'check-private-data: %s\n' "$1" >&2; found=1; }

# Files to scan: tracked files if this is a Git work tree, otherwise every file.
if git rev-parse --is-inside-work-tree >/dev/null 2>&1 && [[ "$(git rev-parse --show-toplevel)" == "$(pwd -P)" ]]; then
  mapfile -d '' FILES < <(git ls-files -z)
else
  mapfile -d '' FILES < <(find . -path ./.git -prune -o -path ./target -prune -o -type f -print0 | sed -z 's|^\./||')
fi

# 1. Files that must never be part of the tree.
for f in "${FILES[@]}"; do
  case "$f" in
    *.key|*.pem|*.p12|*.pfx|*id_rsa*|*id_ed25519*) report "key file: $f" ;;
    *__pycache__/*|*.pyc|*.DS_Store|*Thumbs.db) report "junk file: $f" ;;
    apps/client/ui/ratings/README.md|apps/client/ui/ratings/ratings.example.json) ;;
    apps/client/ui/ratings/*) report "rating logo (licensed, must stay local): $f" ;;
  esac
done

# Text files only from here on.
TEXT=()
for f in "${FILES[@]}"; do
  [[ -f "$f" ]] || continue
  if grep -Iq . "$f" 2>/dev/null; then TEXT+=("$f"); fi
done
((${#TEXT[@]})) || { echo "check-private-data: no text files found" >&2; exit 2; }

scan() { # scan <ERE> -> "file:line:match" for every text file except lock files
  printf '%s\0' "${TEXT[@]}" | grep -zv -E '(^|/)Cargo\.lock$' \
    | xargs -0 grep -HnoE -- "$1" 2>/dev/null || true
}

# 2. Private keys. The only allowed occurrences are throwaway test keys that are
#    marked as such in the code.
ALLOWED_KEY_FILES='^crates/fsip-provision/src/ssh/keys\.rs:'
while IFS= read -r hit; do
  [[ -z "$hit" ]] && continue
  [[ "$hit" =~ $ALLOWED_KEY_FILES ]] && continue
  report "private key material: $hit"
done < <(scan '-----BEGIN [A-Z ]*PRIVATE KEY-----')

# 3. Tokens of common services.
while IFS= read -r hit; do
  [[ -n "$hit" ]] && report "access token: $hit"
done < <(scan '(ghp_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}|xox[abp]-[A-Za-z0-9-]{10,}|sk-[A-Za-z0-9]{32,}|AKIA[0-9A-Z]{16})' \
  | grep -v 'AKIAIOSFODNN7EXAMPLE' || true)   # the access key ID from the AWS documentation

# 4. Public IPv4 addresses. Allowed: private, loopback, link-local, CGNAT, documentation
#    ranges (RFC 5737) and a few well-known test values used in unit tests.
is_allowed_ip() {
  local ip="$1" a b c d
  IFS=. read -r a b c d <<<"$ip"
  for n in "$a" "$b" "$c" "$d"; do ((n <= 255)) || return 0; done   # not an IP (e.g. a version)
  ((a == 0 || a == 10 || a == 127 || a >= 224)) && return 0
  ((a == 169 && b == 254)) && return 0
  ((a == 172 && b >= 16 && b <= 31)) && return 0
  ((a == 192 && b == 168)) && return 0
  ((a == 100 && b >= 64 && b <= 127)) && return 0
  [[ "$a.$b.$c" == 192.0.2 || "$a.$b.$c" == 198.51.100 || "$a.$b.$c" == 203.0.113 ]] && return 0
  case "$ip" in 1.1.1.1|1.2.3.4|2.2.2.2|6.6.6.6|8.8.8.8|8.8.4.4|9.9.9.9|11.0.0.1) return 0 ;; esac
  return 1
}
while IFS= read -r hit; do
  [[ -z "$hit" ]] && continue
  ip="${hit##*:}"
  is_allowed_ip "$ip" || report "public IP address: $hit"
done < <(scan '\b([0-9]{1,3}\.){3}[0-9]{1,3}\b' | grep -vE ':[0-9]+:([0-9]+\.){3}[0-9]+\.[0-9]' || true)

# 5. Personal home directories (generic placeholders are fine).
while IFS= read -r hit; do
  [[ -z "$hit" ]] && continue
  user="${hit##*/}"
  case "$user" in you|alex|anna|user|username|runner|me|example|name|"<user>"|USER|"\$USER") continue ;; esac
  report "personal home path: $hit"
done < <(scan '(/Users|/home)/[A-Za-z0-9_][A-Za-z0-9._-]*' || true)

# 6. Project-specific private terms from a file outside the repository.
if [[ -n "$PATTERNS" ]]; then
  [[ -r "$PATTERNS" ]] || { echo "Pattern file not readable: $PATTERNS" >&2; exit 2; }
  while IFS= read -r pat; do
    [[ -z "$pat" || "$pat" == \#* ]] && continue
    while IFS= read -r hit; do
      [[ -n "$hit" ]] && report "private term: $hit"
    done < <(printf '%s\0' "${TEXT[@]}" | xargs -0 grep -HniE -- "$pat" 2>/dev/null | cut -c1-200 || true)
    # File and folder names too.
    while IFS= read -r name; do
      [[ -n "$name" ]] && report "private term in path: $name"
    done < <(printf '%s\n' "${FILES[@]}" | grep -iE -- "$pat" || true)
  done <"$PATTERNS"
else
  echo "check-private-data: no pattern file given; project-specific terms were not checked" >&2
fi

if ((found)); then
  echo "check-private-data: findings above; nothing may be published until they are fixed" >&2
  exit 1
fi
echo "check-private-data: no private data found in $(pwd)"
