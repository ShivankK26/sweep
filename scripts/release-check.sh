#!/bin/sh
# Checks, before a tag, that it would be made from the right commit. Run by hand:
#
#   scripts/release-check.sh 37 38 39     # the pull requests that must be in it
#
# It passes only if
#   - the tag would go on the newest commit of origin/main, and HEAD of this checkout is it,
#   - the last CI run on main is for exactly that commit and succeeded, and nothing runs,
#   - every pull request named is merged, and its commit is in origin/main.
# It also lists what is new since the last tag, so you can see what the release holds.
# It changes nothing, and prints the command that makes the tag.
set -eu

repo=ShivankK26/undust

fail() {
  echo "release-check.sh: $*" >&2
  exit 1
}

command -v gh > /dev/null || fail "needs the GitHub CLI 'gh'"
git fetch --quiet --tags origin main
main=$(git rev-parse origin/main)
[ "$(git rev-parse HEAD)" = "$main" ] ||
  fail "HEAD is $(git rev-parse --short HEAD), origin/main is $(git rev-parse --short "$main"). Check out origin/main first"

pulls="$*"
read -r sha status conclusion <<RUN
$(gh run list --repo "$repo" --branch main --workflow CI --limit 1 \
  --json headSha,status,conclusion --jq '.[0] | "\(.headSha) \(.status) \(.conclusion)"')
RUN
[ "$sha" = "$main" ] || fail "the last CI run on main is for ${sha:-nothing}, not for $main. Wait for it"
[ "$status" = completed ] || fail "CI on main is still $status. Wait for it"
[ "$conclusion" = success ] || fail "CI on main ended with '$conclusion'. Fix main first"

for pull in $pulls; do
  read -r state commit <<PULL
$(gh pr view "$pull" --repo "$repo" --json state,mergeCommit --jq '"\(.state) \(.mergeCommit.oid)"')
PULL
  [ "$state" = MERGED ] || fail "#$pull is $state, not merged"
  git merge-base --is-ancestor "$commit" "$main" || fail "#$pull ($commit) is not in origin/main"
  echo "#$pull is in it"
done

last=$(git describe --tags --abbrev=0 "$main" 2> /dev/null || true)
echo
echo "New since ${last:-the first commit}:"
if [ -n "$last" ]; then git log --oneline "$last..$main"; else git log --oneline "$main"; fi
echo
echo "CI on main is green for $(git rev-parse --short "$main"). Tag it with:"
echo "  git tag <version> $main && git push origin <version>"
