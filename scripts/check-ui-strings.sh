#!/usr/bin/env bash
# Checks the UI texts of the FSIP client (apps/client/ui), of FSIP Studio
# (apps/studio/ui) and of the shared modules (apps/shared-ui/shared):
#  1. no user-facing literal text in *.js outside i18n (German or English),
#  2. every key used with t(), tn(), tOr() or has() exists in the app's table or in
#     the shared table (shared modules: only in the shared table),
#  3. every error code of the cores has a text: client (ClientError::code,
#     ConnectionFailure::code, OpenRefusal::code), Studio (StudioError CODES).
# Exit code 1 on any finding. Needs only bash, grep, sed and sort.
set -euo pipefail
export LC_ALL=C.UTF-8

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
shared="$root/apps/shared-ui/shared"
fail=0
total_keys=0
total_files=0

report() {
  printf 'check-ui-strings: %s\n' "$1" >&2
  fail=1
}

strip_comments() {
  grep -nv -E '^\s*(//|\*|/\*)' "$1" || true
}

# check <name> <source dir> <table>... : literal text and keys of one UI.
check() {
  local name="$1" dir="$2"
  shift 2
  local -a sources known
  mapfile -t sources < <(find "$dir" -maxdepth 2 -name '*.js' -not -path '*/i18n/*' -not -path '*/shared/*' | sort)
  [[ "$dir" == "$shared" ]] && mapfile -t sources < <(find "$dir" -name '*.js' -not -path '*/i18n/*' | sort)
  # 1. Literal text: German characters anywhere; a string literal that starts with a
  #    capital letter and holds two or more words (`"Add server"`, `` `Version ${v}` ``);
  #    a single capitalised word passed as an argument (`h("b", null, "Offline")`).
  for f in "${sources[@]}"; do
    rel="${f#"$root"/}"
    while IFS= read -r line; do
      report "$rel: German text: $line"
    done < <(strip_comments "$f" | grep -E '[äöüÄÖÜß„“]' || true)
    while IFS= read -r line; do
      report "$rel: literal text: $line"
    done < <(strip_comments "$f" \
      | grep -E "\"[A-Z][a-z]+[,:.]? +[A-Za-z][^\"]*\"|'[A-Z][a-z]+[,:.]? +[A-Za-z][^']*'|\`[A-Z][a-z]+[,:.]? +[^\`]*\`|[,(] *\"[A-Z][a-z]{2,}\" *[),]" \
      | grep -v -E 'new Error\(' || true)
  done
  mapfile -t known < <(grep -ohE '^\s*"[a-zA-Z0-9_.]+":' "$@" | sed -E 's/^\s*"//; s/":$//' | sort -u)
  declare -gA have=()
  have=()
  for k in "${known[@]}"; do
    have["$k"]=1
  done
  # 2. Keys used in the code.
  while IFS= read -r use; do
    fn="${use%%(*}"
    key="${use#*\"}"
    key="${key%\"}"
    if [[ "$fn" == "tn" ]]; then
      [[ -n "${have[$key.other]:-}" ]] || report "$name: missing plural key $key.other"
    elif [[ -z "${have[$key]:-}" ]]; then
      report "$name: missing key $key"
    fi
  done < <(grep -ohE '\b(t|tn|tOr|has)\("[a-zA-Z0-9_.]+"' "${sources[@]}" | sort -u)
  total_keys=$((total_keys + ${#known[@]}))
  total_files=$((total_files + ${#sources[@]}))
}

# Error codes of a core function (lines like `Self::Policy(_) => "policy",`).
codes() {
  sed -n "/pub fn $2(/,/^    }/p" "$1" | grep -oE '=> "[a-z_]+"' | sed -E 's/=> "//; s/"$//' | sort -u
}

# Shared modules: only the shared table.
check shared "$shared" "$shared/i18n/en.js"

# Client.
core="$root/apps/client/core/src"
check client "$root/apps/client/ui" "$root/apps/client/ui/i18n/en.js" "$shared/i18n/en.js"
for c in $(codes "$core/error.rs" code); do
  [[ -n "${have[err.$c]:-}" ]] || report "client: missing error text err.$c"
done
for c in $(codes "$core/connection.rs" code); do
  [[ -n "${have[conn.$c]:-}" ]] || report "client: missing connection text conn.$c"
done
for c in $(codes "$core/files.rs" code); do
  [[ -n "${have[open.$c]:-}" ]] || report "client: missing open text open.$c"
done

# FSIP Studio: every code in `CODES` needs `err.<code>` and `err.<code>.fix`.
check studio "$root/apps/studio/ui" "$root/apps/studio/ui/i18n/en.js" "$shared/i18n/en.js"
for f in $(sed -n '/pub const FINDINGS/,/];/p' "$root/apps/studio/core/src/diagnose.rs" | grep -oE '"[a-z_]+\.[a-z_]+"' | tr -d '"'); do
  [[ -n "${have[diag.$f]:-}" ]] || report "studio: missing diagnosis text diag.$f"
  [[ -n "${have[diag.$f.fix]:-}" ]] || report "studio: missing diagnosis hint diag.$f.fix"
done
for c in $(sed -n '/pub const CODES/,/];/p' "$root/apps/studio/core/src/error.rs" | grep -oE '"[a-z_]+"' | tr -d '"'); do
  [[ -n "${have[err.$c]:-}" ]] || report "studio: missing error text err.$c"
  [[ -n "${have[err.$c.fix]:-}" ]] || report "studio: missing error hint err.$c.fix"
done

if [[ "$fail" -ne 0 ]]; then
  exit 1
fi
printf 'check-ui-strings: ok (%d keys, %d files)\n' "$total_keys" "$total_files"
