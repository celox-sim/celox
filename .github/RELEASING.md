# Release policy

Celox is released as one lockstep distribution. `VERSION`,
`.release-please-manifest.json`, the npm packages, and all Celox Rust workspace crates
must always carry the same version. The public Rust entry points are `celox`,
`celox-frontend-sdk`, `celox-test-suite`, and the Rust adapter API in `celox-napi`; the remaining
published `celox-*` crates satisfy their Cargo dependency graph and remain
implementation details.

Aplite has its own version and release train (`release-aplite.yml` and
`publish-aplite.yml`). Publish the Aplite version required by the workspace
before releasing Celox: `celox-heap` depends on it, and Cargo resolves the
published Aplite crate when packaging Celox crates. A bootstrap `0.0.0` release
does not satisfy this dependency. Aplite is deliberately absent from Celox's
lockstep publication list.

## Versioning before 1.0

Pull request titles are the input to release automation after GitHub copies the
title to the first line of the merge commit message:

| Pull request title | Release effect |
| --- | --- |
| `fix:`, `feat:`, `perf:`, `revert:` | Patch release |
| Any allowed type with `!`, such as `feat(api)!:` | Minor release |
| `build:`, `chore:`, `ci:`, `docs:`, `refactor:`, `test:` | No release |

After 1.0, normal Semantic Versioning applies: fixes are patch releases,
features are minor releases, and breaking changes are major releases.

Release Please calculates the version from Conventional Commits in git history,
including both the merge commit's first line and the commits on the pull request
branch. The required title check rejects a branch commit whose release impact is
higher than its pull request title, so the title remains the upper bound. A
breaking title can contain feature, fix, and non-release commits; a non-release
title cannot hide any releasable commit. `Release-As` footers are rejected in
ordinary pull request commits because they bypass this ordering.

Changelog entries instead come from GitHub's merged pull requests. A pull request
therefore appears once under **What's Changed**, even when its branch contains
multiple Conventional Commits. The pull request title is the release-note text
and links back to the pull request. Because versioning and release notes are
separate inputs, a classic `Merge pull request #123` merge subject can incorrectly
produce a patch version while the changelog still displays a title containing
`!`.

`commit-search-depth` in each release configuration counts repository commits,
including changes outside the package. Release Please stops at the previous
release when it finds it. A short search can miss breaking changes and propose
a patch release. Before releasing after a long gap, compare
`git rev-list --count <previous-tag>..origin/master` with the configured depth.
Leave room for the tag itself and for merges while preparing the release.
Use the previous `aplite-vX.Y.Z` tag for Aplite and `vX.Y.Z` for Celox.

## Automated release train

On each `master` push, Release Please calculates the next version and release
notes and updates a single **Celox release tracker** issue. This planning step
creates no branch or pull request, so ordinary changes do not trigger release
PR CI. The planner uses the pinned dependency in `scripts/release-please/`;
update its package and lockfile together when upgrading Release Please.

A manual dispatch of `release.yml` on `master` creates
or updates the release pull request against `master` and requests Mergify queueing.
It closes the tracker with a link to the PR once preparation succeeds.
`release:hold` on the tracker postpones PR creation and queueing. After a PR
exists, put `release:hold` on that PR to prevent queueing and merging. While the
open release PR carries `merge-ready` or `queued`, Release Please freezes its
head for the queue. The push workflow only updates the issue, including while a
release PR is open; it never rewrites that PR.

The release PR uses the lightweight merge queue. After it merges,
`stage-release-candidate.yml` advances `release` to that exact merge commit.
`release-candidate.yml` runs full Celox validation on that immutable candidate:
Rust, language conformance, platform builds, NAPI, JS and browser tests.
In parallel it builds and smoke-tests the five CLI archives at that same SHA.
Once all product checks and CLI builds pass, promotion prepares a draft, verifies
its assets, publishes the stable GitHub Release and dispatches npm and Rust publication.

External simulator comparisons run separately in
`external-comparisons.yml`, daily and on demand. They retain reports and open
their own failure issue; external tool availability and compatibility do not
gate Celox release qualification. Dispatch that workflow separately when
investigating external compatibility.

A failed candidate is not published. A replacement release PR must include any
fixes and pass the queue and full candidate validation again. A published stable
tag is immutable. See CONTRIBUTING.md for numbered crate recovery procedures.

## crates.io publication

The same tagged stable release is published to crates.io. Nightly channels stay
npm-only because crates.io has no mutable distribution tags. The qualified candidate's promotion job dispatches **Publish Rust Crates** at that tag after it
verifies that the tag points at the current release commit and that the GitHub
Release is public.
The Rust workflow repeats those checks, verifies every package archive, runs the
external-frontend tests (including loading a separately built N-API addon), and
then publishes in dependency order. A retry skips crate versions already present
on crates.io.

PR CI and the release package job run `node scripts/check-package-includes.mjs`.
In publishable crates, `include!`, `include_str!`, and `include_bytes!` must use
literal paths to files inside the crate and listed by `cargo package --list`.
This includes tests, examples, and benches, even behind disabled features.
Cross-crate paths, escaping symlinks, and computed paths are rejected before
publication; this check does not require same-version dependencies on crates.io.

Release Please updates the workspace version, exact internal dependency
requirements, and all matching entries in `Cargo.lock`. `scripts/check-release-version.mjs`
rejects a release if any of those values differs from `VERSION`.

Publication uses crates.io Trusted Publishing. The publish job has
`id-token: write`, runs in the `crates-io` GitHub environment, and exchanges its
GitHub OIDC identity for a temporary crates.io token. There is no persistent
`CARGO_REGISTRY_TOKEN` Actions secret. A manual retry must select the existing
stable tag as the workflow ref. It also requires a published GitHub Release, so
it is safe to use for a failed or partially completed publication retry.

If the publishing implementation itself must be fixed after a partial release,
create a numbered `vX.Y.Z-recovery.N` tag from the reviewed fix commit and run
**Publish Rust Crates** from that tag with `release_tag` set to `vX.Y.Z`. The
workflow requires the source tag to use that exact recovery form, requires
the recovery tag to descend from the stable release tag, requires `VERSION` to
match the stable release, and skips crate versions already visible on crates.io.

Create a GitHub environment named `crates-io` before the first release. Limit
deployments to protected tags matching `v*` and add required reviewers if
publication should require a human approval.

The validation job checks that every public crate name already exists before
building packages or requesting an OIDC token. A missing name requires the local
bootstrap below; retrying Trusted Publishing cannot create it. Registry failures
other than HTTP 404 are reported as lookup errors, not missing crates.

### First crates.io release

crates.io cannot configure a trusted publisher for a crate name that has never
been published. Bootstrap the names locally before the first stable release;
the bootstrap is deliberately not a GitHub Actions job:

1. After this release setup is merged, validate the generated empty `0.0.0`
   placeholder packages locally:

   ```bash
   ./scripts/bootstrap-crates-io.sh package
   ```

2. Create a short-expiry crates.io API token with both the `publish-new` and
   **Manage trusted publishing configurations** endpoint scopes, and a crate
   scope covering `celox` and `celox-*`. Do not save it in GitHub Actions.
3. Pass the token without putting it in shell history, then publish the
   placeholders and register their Trusted Publisher configurations. The
   confirmation is required because crates.io releases are permanent:

   ```bash
   read -rsp 'crates.io bootstrap token: ' CARGO_REGISTRY_TOKEN
   echo
   export CARGO_REGISTRY_TOKEN
   ./scripts/bootstrap-crates-io.sh publish BOOTSTRAP-CELOX-CRATES
   unset CARGO_REGISTRY_TOKEN
   ```

   The script uses the crates.io API to register this exact identity after each
   placeholder becomes visible:

   | Field | Value |
   | --- | --- |
   | GitHub owner | `celox-sim` |
   | GitHub repository | `celox` |
   | Workflow filename | `publish-crates.yml` |
   | Environment | `crates-io` |

   Re-running the command skips published placeholders and correctly configured
   publishers. It stops instead of deleting or replacing any unexpected
   Trusted Publisher configuration. If crates.io rate-limits new crate creation,
   unset the token, wait until the reported retry time, and run the same command
   again to resume.
4. Revoke the bootstrap API token immediately. Add the intended crates.io team
   or backup owners, because the account that performed the bootstrap is the
   initial owner of every new crate.
5. Run the first stable release normally. It publishes the real lockstep version
   through OIDC; `0.0.0` remains only as the name bootstrap. After this succeeds,
   optionally enable **Trusted Publishing Only** for each crate so ordinary API
   tokens cannot publish future versions.

Adding another public crate later requires the same bounded bootstrap only for
that new name. The local script skips existing `0.0.0` placeholders and Trusted
Publisher configurations; existing crates continue to publish through OIDC.

## CLI binaries

Keep [immutable releases](https://docs.github.com/en/repositories/releasing-projects-on-github/preventing-changes-to-your-releases)
enabled in the repository settings. Publication locks the release tag and its
assets. Earlier public releases keep their original settings.

**Build CLI Binaries** (`publish-cli.yml`) builds `celox` and `veryl-celox` in
release mode and runs a SystemVerilog smoke test on each target. Pull requests
that edit this workflow and manual dispatches only build workflow artifacts.
The Release Candidate workflow downloads the five archives from its own run.
Promotion uploads them and `celox-sha256sums.txt` to a draft at the qualified
SHA. It checks GitHub's upload states, file names, byte counts and SHA-256
digests against the local files and rechecks the candidate before publishing.
Keep the archive names in `scripts/cli-release-assets.mjs` in sync with the
matrix and the `cargo binstall celox` metadata in `crates/celox/Cargo.toml`.

If promotion fails, rerun the failed jobs of **Release Candidate** to reuse
the same build artifacts. A matching draft resumes with only the missing
files. If any file conflicts, inspect the draft and the candidate SHA. Remove
stale files from the verified draft before retrying. Never publish it by hand.
After publication, a retry checks the existing release and resumes package
dispatch without changing any assets. Ship CLI corrections in a new release.
Numbered crate recovery tags do not change the CLI.

## Veryl dependency lanes

`master` is both the normal Celox development trunk and the stable release lane.
It always uses released Veryl crates and is the only source of stable Celox
releases. Every pull request targeting `master` is checked for accidental Veryl
git dependencies.

`develop` is a non-release compatibility overlay: the latest `master` plus the
changes needed by the last Veryl HEAD revision that passed CI. **Sync Develop**
opens synchronization pull requests targeting `develop` and adds `merge-ready`. Ordinary Celox
features and fixes belong on `master`, never only on `develop`, so the overlay is
disposable and can be rebuilt after a Veryl release.

**Veryl HEAD Integration** creates `integration/veryl-head` from `develop`, pins
all Veryl crates to one exact upstream `master` commit, and opens a pull request
back to `develop`. Passing rolls merge through Mergify. A failing roll remains open and is
not replaced by the next scheduled run, making the compatibility regression an
actionable pull request that a maintainer can take over. The integration branch
is temporary and must never target `master`.

Renovate groups released Veryl crates into one `fix(veryl):` pull request against
`master`. The trusted vendoring workflow merges the tested `develop` overlay into
that release candidate, retains Renovate's released dependency declarations,
downloads the matching `veryl-metadata` crate, reapplies the `git-command`-only
default, and refreshes `Cargo.lock` in an isolated container. Required CI then
tests the complete promotion. A source conflict or a HEAD-only change that is
not compatible with the release leaves the existing Renovate pull request and
its failed check for investigation. Every `develop` update redispatches the
trusted synchronization for an open Veryl release candidate, so a compatibility
fix cannot be missed merely because Renovate opened its pull request first. Once
merged, the normal master-to-develop sync and next HEAD roll rebuild the overlay
on the new stable base.

## Nightly channels

The NAPI publication workflow publishes two daily prerelease channels from
immutable commits:

| npm dist-tag | Source | Veryl compatibility |
| --- | --- | --- |
| `nightly-stable` | `master` | Latest released Veryl crates |
| `nightly-head` | `develop` | Last Veryl HEAD roll accepted by CI |

Nightly versions use the next patch plus the channel, source commit timestamp,
and abbreviated source revision, for example
`0.1.36-nightly.head.20260805123456.g0123456789ab`. Publishing the same commit is
idempotent. **Queue Nightly Packages** dispatches the existing trusted publisher
workflow from each source branch so npm provenance names the actual source
commit. Manual dispatch can publish either nightly channel when run from its
corresponding branch, or retry a stable tag. The packages remain one lockstep
distribution in every channel.

## Repository configuration

Release automation uses the `celox-automation` GitHub App, installed for this
repository with Actions, repository contents, pull request, and Workflows write
access. Store its numeric App ID as the `RELEASE_APP_ID` Actions variable and
its complete PEM private key as the `RELEASE_APP_PRIVATE_KEY` Actions secret.
Each job mints a short-lived, repository-scoped installation token; never store
an installation token itself because it expires. Actions write access lets the
release workflow dispatch the crate publisher at the verified release tag;
Workflows write access lets automation update workflow files. The weekly queue
job uses this token to label the release pull request for Mergify. The Veryl HEAD and vendored-metadata workflows use the
same mechanism so generated branch pushes start normal CI. Using the default
`GITHUB_TOKEN` for these events would prevent their follow-up workflows from
running.

The App has Issues write permission for Release Please's status labels. The
weekly workflow still identifies the release pull request by the exact
`release-please--branches--master--components--celox` branch from this repository.
It rechecks `release:hold` while waiting and removes the Mergify queue request
when held. It also clears any legacy GitHub auto-merge or queue entry.

Configure merge commits with `merge_commit_title=PR_TITLE`; use
`merge_commit_message=BLANK` because Release Please only needs the title. This
preserves the Conventional Commit subject consumed by Release Please. Disable
squash and rebase merges so every permitted path has the same message contract.
The **Conventional Commit title** check verifies these repository settings, each
title, and the release impact of the pull request's commits. Protect `master` and
`develop` and require that check and the normal CI checks; do not allow those
checks to be bypassed by automation. Disable GitHub native auto-merge after migration. Dependency rolls, lane
synchronization, and weekly releases request the Mergify queue with `merge-ready`.
Allow the automation token to create `develop` on first use and force-update the
disposable `integration/veryl-head` branch; never grant a force-push exception on
`master` or `develop`.

Do not create a `CARGO_REGISTRY_TOKEN` repository or environment secret. The
only manually created crates.io credential in this process is the short-expiry
bootstrap token, which must be revoked after the initial crate names are
created.


## Mergify migration

The root `.mergify.yml` uses one PR per batch and one check slot, `merge` for
both updating and merging, and PR-title/empty-body commit messages. GitHub's
required checks are injected into the queue and remain enforced by GitHub.
Mergify has no ruleset bypass. Ordinary PRs require an explicit queue request.
Renovate labels only its previously auto-mergeable update categories; the
NAPI/Emnapi compatibility group still requires manual review.

Roll out the CI/configuration change through the existing GitHub queue first,
then bring it into `develop`. Only when both branches contain the new CI:

1. Create the `merge-ready`, `queued`, and `dequeued` labels.
2. Disable existing native auto-merge requests and repository native auto-merge.
3. Remove only the `merge_queue` rule from the `master` and `develop` rulesets.
   Retain strict required status checks, their GitHub Actions integration IDs,
   non-fast-forward protection, and all other existing rules.
4. Request Mergify queueing on a small PR and verify the CI, merge method and
   final commit message. Restore the saved rulesets if queueing fails.

Rollback restores the saved GitHub `merge_queue` rules and native auto-merge
setting. Do not revert the expanded PR checks while Mergify can still merge.
See the [official migration guide](https://docs.mergify.com/migrate/github-merge-queue/).

### Repairing only the crate publisher workflow

If a stable release passed qualification but the publisher workflow has a
configuration error, merge the workflow fix on master and create a numbered
`vX.Y.Z-recovery.N` tag there. Dispatch `publish-crates.yml` from that recovery
tag with `source_tag=vX.Y.Z`. This uses the repaired workflow while packaging
the original immutable source tag. All package jobs and the qualification check
use the resolved source SHA; the repair commit does not become package source.
The publisher script is checked out separately from the workflow revision,
while package commands run in the qualified source checkout. This lets publisher
script fixes apply without editing product files. The existing tag and published
versions are never replaced.

If package source must change, use the numbered source recovery procedure in
CONTRIBUTING.md instead, including full qualification of that new source SHA.
