#!/usr/bin/env bash
# Makes the GitHub release for a version tag and uploads the exe the build job kept. Run by CI's
# release:github, once mirror:github has pushed the tag.
#
# usage: ci/github-release.sh EXE
#
# Needs CI_COMMIT_TAG, CI_COMMIT_TAG_MESSAGE (the notes), GH_TOKEN and GITHUB_REPO (owner/name).
# GITHUB_API and GITHUB_UPLOADS name other servers, for a test.
#
# The release starts as a draft, so nobody sees one with no exe, and it is taken down again if the
# upload fails, so the job can run again.
set -euo pipefail

exe="${1:?usage: $0 EXE}"
: "${CI_COMMIT_TAG:?this runs for a tag}"
: "${GH_TOKEN:?GH_TOKEN is not set for this pipeline}"
: "${GITHUB_REPO:?GITHUB_REPO is not set}"
api="${GITHUB_API:-https://api.github.com}"
uploads="${GITHUB_UPLOADS:-https://uploads.github.com}"

if [ -z "${CI_COMMIT_TAG_MESSAGE:-}" ]; then
  echo "The tag $CI_COMMIT_TAG has no message, and the message is the release's notes: use git tag -a." >&2
  exit 1
fi
[ -f "$exe" ] || {
  echo "No exe at $exe." >&2
  exit 1
}

github() {
  curl --silent --show-error --fail-with-body \
    -H "Authorization: Bearer $GH_TOKEN" \
    -H "Accept: application/vnd.github+json" \
    -H "X-GitHub-Api-Version: 2022-11-28" \
    "$@"
}

# The notes, and a link to what changed since the version before this one, if there is one.
notes="$CI_COMMIT_TAG_MESSAGE"
tags="$(github "$api/repos/$GITHUB_REPO/tags?per_page=100" | jq -r '.[].name' | grep -E '^v[0-9]' || true)"
previous="$(printf '%s\n%s\n' "$tags" "$CI_COMMIT_TAG" | grep -v '^$' | sort -uV | grep -B1 -xF "$CI_COMMIT_TAG" | head -n1)"
if [ -n "$previous" ] && [ "$previous" != "$CI_COMMIT_TAG" ]; then
  notes="$notes

**Changes since $previous:** https://github.com/$GITHUB_REPO/compare/$previous...$CI_COMMIT_TAG"
fi

draft="$(jq -n --arg tag "$CI_COMMIT_TAG" --arg body "$notes" \
  '{tag_name: $tag, name: $tag, body: $body, draft: true}' |
  github -X POST --data-binary @- "$api/repos/$GITHUB_REPO/releases")"
id="$(jq -er '.id' <<<"$draft")"

take_down() {
  echo "Taking the draft release down." >&2
  github -X DELETE "$api/repos/$GITHUB_REPO/releases/$id" >/dev/null || true
}
trap take_down EXIT

name="Hive-$CI_COMMIT_TAG.exe"
github -X POST -H "Content-Type: application/octet-stream" --data-binary "@$exe" \
  "$uploads/repos/$GITHUB_REPO/releases/$id/assets?name=$name" >/dev/null
github -X PATCH -d '{"draft": false}' "$api/repos/$GITHUB_REPO/releases/$id" >/dev/null

trap - EXIT
echo "Released $CI_COMMIT_TAG with $name: https://github.com/$GITHUB_REPO/releases/tag/$CI_COMMIT_TAG"
