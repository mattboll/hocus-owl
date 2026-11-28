#!/bin/sh
# What must not become public, in two scans (opening.md, section 5.2):
# secrets (gitleaks, its default rules and .gitleaks.toml's) and mail
# addresses (packaging/scan-addresses.py and its allowlist).
#
#   packaging/scan.sh [BASE]          the commits BASE..HEAD (default
#                                     origin/main): before each pull
#                                     request, and in CI
#   packaging/scan.sh --all OUTDIR    everything that would become public:
#                                     a mirror of origin with its pull
#                                     requests' heads, this clone's own
#                                     branches, the issues', pull
#                                     requests' and releases' texts and
#                                     the Actions logs (gh); the findings
#                                     written into OUTDIR, a new folder
#
# Needs git, python3 and gitleaks (8.26 or later); --all needs gh too.
# Exits 1 when either scan finds something.
set -eu

top=$(cd "$(dirname "$0")/.." && pwd)
config=$top/.gitleaks.toml
command -v gitleaks > /dev/null || {
    echo "scan: gitleaks is missing (Debian: apt install gitleaks)" >&2
    exit 2
}

if [ "${1:-}" != --all ]; then
    base=${1:-origin/main}
    found=0
    echo "secrets, $base..HEAD:" >&2
    gitleaks git --no-banner --redact --config "$config" \
        --log-opts="$base..HEAD" "$top" >&2 || found=1
    echo "addresses, $base..HEAD:" >&2
    python3 "$top/packaging/scan-addresses.py" --git-dir "$(git -C "$top" rev-parse --absolute-git-dir)" \
        --range "$base..HEAD" || found=1
    [ "$found" = 0 ] && echo "scan: nothing found" >&2
    exit "$found"
fi

[ $# -eq 2 ] || { sed -n '2,20p' "$0"; exit 2; }
out=$(realpath -m "$2")
# A new folder each time: nothing of an older scan is mixed in.
[ ! -e "$out" ] || { echo "scan: $out exists already" >&2; exit 2; }
mirror=$out/mirror.git
texts=$out/texts
mkdir -p "$texts"

# A mirror takes every ref GitHub keeps, the read-only refs/pull/* too;
# this clone's branches go beside them, its HEAD standing for the head.
url=$(git -C "$top" remote get-url origin)
echo "mirroring $url" >&2
git clone --quiet --mirror "$url" "$mirror"
git -C "$mirror" fetch --quiet "$top" '+refs/heads/*:refs/local/*'
head=$(git -C "$top" rev-parse HEAD)

# What GitHub shows beside the code: issues and pull requests (one list),
# their comments, the reviews and their comments, the releases, and the
# Actions runs' logs ("visible to everyone" once public).
repo=$(gh repo view "$url" --json nameWithOwner --jq .nameWithOwner)
echo "reading the texts of $repo" >&2
gh api --paginate "repos/$repo/issues?state=all&per_page=100" > "$texts/issues.json"
gh api --paginate "repos/$repo/issues/comments?per_page=100" > "$texts/issue-comments.json"
gh api --paginate "repos/$repo/pulls/comments?per_page=100" > "$texts/review-comments.json"
gh api --paginate "repos/$repo/releases?per_page=100" > "$texts/releases.json"
mkdir -p "$texts/reviews"
gh api --paginate "repos/$repo/pulls?state=all&per_page=100" --jq '.[].number' |
    while read -r number; do
        gh api --paginate "repos/$repo/pulls/$number/reviews?per_page=100" \
            > "$texts/reviews/$number.json"
    done
mkdir -p "$texts/logs"
gh run list --repo "$repo" --limit 1000 --status completed --json databaseId --jq '.[].databaseId' |
    while read -r run; do
        gh run view "$run" --repo "$repo" --log > "$texts/logs/$run.txt" 2> /dev/null ||
            echo "scan: no log for run $run (expired?)" >&2
    done

found=0
echo "secrets, every commit:" >&2
gitleaks git --no-banner --redact --config "$config" --log-opts="--all" \
    --report-format csv --report-path "$out/secrets-commits.csv" "$mirror" >&2 || found=1
echo "secrets, the texts:" >&2
gitleaks dir --no-banner --redact --config "$config" \
    --report-format csv --report-path "$out/secrets-texts.csv" "$texts" >&2 || found=1
echo "addresses, every commit and the texts:" >&2
python3 "$top/packaging/scan-addresses.py" --git-dir "$mirror" --all --head "$head" \
    --texts "$texts" > "$out/addresses.txt" || found=1

echo "head: $(git -C "$top" log -1 --format='%h %s' "$head")" >&2
echo "addresses (address, where, head or history): $out/addresses.txt" >&2
echo "  $(grep -c "	head$" "$out/addresses.txt" || true) at the head," \
    "$(grep -c "	history$" "$out/addresses.txt" || true) in history only," \
    "$(grep -c "	-$" "$out/addresses.txt" || true) in messages and texts" >&2
echo "secrets: $out/secrets-commits.csv, $out/secrets-texts.csv" >&2
exit "$found"
