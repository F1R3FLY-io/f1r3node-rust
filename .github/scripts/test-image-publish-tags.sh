#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

ruby -ryaml - "$ROOT/.github/workflows/ci.yml" "$TMP" <<'RUBY'
  doc = YAML.load_file(ARGV[0])
  abort "master RC tags must not start legacy release CI" unless (doc["on"] || doc[true]).dig("push", "tags") == ["**", "!v*-rc.*"]
  env_step = doc.dig("jobs", "build_base", "steps").find { |item| item["id"] == "env" }
  abort "build_base env step not found" unless env_step && env_step["run"].is_a?(String)
  branch = env_step["run"][/# Derive BRANCH.*?echo "BRANCH=\$BRANCH" >> "\$GITHUB_OUTPUT"\n/m]
  abort "BRANCH derivation not found" unless branch
  File.write(File.join(ARGV[1], "branch.sh"), branch)
  publisher = doc.dig("jobs", "release_docker_image")
  condition = publisher.fetch("if")
  abort "only CA tags may publish CA images" if condition.include?("refs/heads/ca-") || !condition.include?("refs/tags/ca-v")
  steps = publisher.fetch("steps")
  gate = steps.index { |step| step["id"] != "publish_gate" && step["run"].to_s.include?("tag-ca-release.sh --verify") }
  login = steps.index { |step| step["uses"].to_s.start_with?("docker/login-action@") }
  abort "verify the CA soak before login" unless gate && login && gate < login
  File.write(File.join(ARGV[1], "tip.sh"), steps.first.fetch("run"))
  version = env_step["run"][/VERSION="\$\(git describe.*?echo "VERSION=\$VERSION" >> "\$GITHUB_OUTPUT"\n/m]
  File.write(File.join(ARGV[1], "version.sh"), version)
  { "Publish Docker Image" => "dockerhub.sh", "Publish to OCIR" => "ocir.sh" }.each do |name, file|
    step = steps.find { |item| item["name"] == name }
    abort "#{name} step not found" unless step && step["run"].is_a?(String)
    run = step["run"].gsub(/\$\{\{\s*secrets\.(\w+)\s*\}\}/) { "fake-#{$1.downcase}" }
    File.write(File.join(ARGV[1], file), run)
  end
RUBY

mkdir -p "$TMP/bin"
cat >"$TMP/bin/docker" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$DOCKER_LOG"
if [[ "$1 $2" == "manifest push" ]]; then
	if [[ "$3" == fake-ocir* && "${DIFFERENT_OCIR:-}" == yes ]]; then
		printf 'sha256:%064d\n' 2
	else
		printf 'sha256:%064d\n' 1
	fi
elif [[ "$1 $2 $3" == "buildx imagetools inspect" ]]; then
	printf '"sha256:%064d"\n' "${CHANNEL_DIGEST:-1}"
fi
FAKE
chmod +x "$TMP/bin/docker"

cat >"$TMP/branch-tip-guard.sh" <<'GUARD'
publish_mutable() { "$@"; }
GUARD

fail() {
	printf 'FAIL: %s\n' "$*" >&2
	exit 1
}

# publish LABEL REF VERSION: derives BRANCH from REF as build_base does, then
# runs both publish steps and leaves the pushed references in $TMP/pushed.
publish() {
	local label="$1" ref="$2" version="$3" branch
	: >"$TMP/branch.out"
	GITHUB_REF="$ref" GITHUB_OUTPUT="$TMP/branch.out" bash "$TMP/branch.sh"
	branch="$(sed -n 's/^BRANCH=//p' "$TMP/branch.out")"
	: >"$TMP/docker.log"
	for step in dockerhub ocir; do
		PATH="$TMP/bin:$PATH" DOCKER_LOG="$TMP/docker.log" RUNNER_TEMP="$TMP" \
			DOCKER_IMAGE_NAME=f1r3flyindustries/f1r3fly-rust GITHUB_REF="$ref" GITHUB_RUN_NUMBER=7 \
			VERSION="$version" BRANCH="$branch" GH_TOKEN=test \
			bash -eu -o pipefail "$TMP/$step.sh" >/dev/null 2>&1 || fail "$label: the $step step failed"
	done
	sed -n -e 's/^manifest push //p' -e 's/^buildx imagetools create --tag \([^ ]*\) .*/\1/p' "$TMP/docker.log" >"$TMP/pushed"
}

expect_pushed() {
	grep -Fxq "$2" "$TMP/pushed" || fail "$1: $2 was not pushed: $(tr '\n' ' ' <"$TMP/pushed")"
}

expect_not_pushed() {
	if grep -Eq "$2" "$TMP/pushed"; then
		fail "$1: a reference matching $2 was pushed: $(tr '\n' ' ' <"$TMP/pushed")"
	fi
}

HUB=f1r3flyindustries/f1r3fly-rust
OCIR=fake-ocir_registry/fake-ocir_namespace/fake-ocir_repo

publish dev-push refs/heads/dev v0.4.23-5-gabc1234
expect_pushed dev-push "$HUB:dev-v0.4.23-5-gabc1234"
expect_pushed dev-push "$HUB:dev"
expect_pushed dev-push "$OCIR:dev"
expect_not_pushed dev-push ':latest$'

publish master-push refs/heads/master v0.4.23-5-gabc1234
expect_pushed master-push "$HUB:v0.4.23-5-gabc1234"
expect_pushed master-push "$HUB:latest"

publish version-tag refs/tags/v0.4.24 v0.4.24
expect_pushed version-tag "$HUB:v0.4.24"
expect_pushed version-tag "$HUB:latest"
expect_pushed version-tag "$OCIR:latest"

publish ca-tag refs/tags/ca-v0.5.0-rc.1 ca-v0.5.0-rc.1
expect_pushed ca-tag "$HUB:ca-v0.5.0-rc.1"
expect_pushed ca-tag "$OCIR:ca-v0.5.0-rc.1"
for image in "$HUB" "$OCIR"; do
	for channel in ca-latest ca-release; do
		grep -Fxq "buildx imagetools create --tag $image:$channel $image@$(printf 'sha256:%064d' 1)" "$TMP/docker.log" ||
			fail "$channel must copy the verified index by digest"
		grep -Fq "buildx imagetools inspect $image:$channel --format" "$TMP/docker.log" || fail "Missing $channel verification"
	done
done
if grep -Eq '^manifest (create|push) .*:ca-(release|latest)' "$TMP/docker.log"; then
	fail 'CA channels must never use mutable architecture tags to assemble the index'
fi
expect_not_pushed ca-tag ':(latest|dev)$'
if (export CHANNEL_DIGEST=2; publish mismatch refs/tags/ca-v0.5.0-rc.1 ca-v0.5.0-rc.1) 2>/dev/null; then
	fail 'A channel read-back mismatch must fail publication'
fi
if (export DIFFERENT_OCIR=yes; publish conflict refs/tags/ca-v0.5.0-rc.1 ca-v0.5.0-rc.1) 2>/dev/null; then
	fail 'A different OCIR digest must block CA channel publication'
fi
if grep -Eq '(push|create --tag) .*:ca-(release|latest)' "$TMP/docker.log"; then
	fail 'A CA channel moved before both version digests matched'
fi

cat >"$TMP/bin/gh" <<'FAKE'
#!/usr/bin/env bash
[[ "$2" == repos/example/repo/git/ref/heads/ca-release ]] || exit 1
echo "$HEAD_SHA"
FAKE
chmod +x "$TMP/bin/gh"
cat >"$TMP/bin/git" <<'FAKE'
#!/usr/bin/env bash
[[ "$*" == "describe --tags --always --exclude */* --exclude ca-v* --exclude v*-rc.*" ]] || exit 1
echo v0.4.45
FAKE
chmod +x "$TMP/bin/git"
export GITHUB_REF=refs/tags/ca-v0.4.46-rc.506 GITHUB_OUTPUT="$TMP/output" GITHUB_REPOSITORY=example/repo
export GITHUB_SHA=1111111111111111111111111111111111111111 RUNNER_TEMP="$TMP" PATH="$TMP/bin:$PATH"
bash -eu "$TMP/version.sh"
grep -Fxq 'VERSION=ca-v0.4.46-rc.506' "$TMP/output" || fail 'The pushed tag must override git describe'
GITHUB_REF=refs/heads/master bash -eu "$TMP/version.sh"
grep -Fxq 'VERSION=v0.4.45' "$TMP/output" || fail 'Master must exclude CA and RC tags on shared commits'
HEAD_SHA="$GITHUB_SHA" bash -eu "$TMP/tip.sh"
grep -Fxq 'publish=true' "$TMP/output" || fail 'The soaked head must qualify'
(
	cd "$TMP"
	mkdir -p .github/scripts
	printf 'exit 1\n' >.github/scripts/tag-ca-release.sh
	export HEAD_SHA="$GITHUB_SHA"
	if bash -eu -c 'source ./branch-tip-guard.sh && publish_mutable touch stale-write' || [[ -e stale-write ]]; then
		fail 'A superseded soak must block mutable writes'
	fi
	printf 'exit 0\n' >.github/scripts/tag-ca-release.sh
	bash -eu -c 'source ./branch-tip-guard.sh && publish_mutable touch current-write'
	[[ -e current-write ]] || fail 'The current soak must allow mutable writes'
)
HEAD_SHA=2222222222222222222222222222222222222222 bash -eu "$TMP/tip.sh"
grep -Fxq 'publish=false' "$TMP/output" || fail 'A stale tag must not move the CA channels'

printf 'PASS: CA tag publication uses the pushed version and the current soaked head. Both registries receive the CA channels. Other channels keep their existing tags.\n'
