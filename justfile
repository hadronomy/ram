
_default:
  @just -l -u

# Create a tarball of the project
tar:
  ouch c . ram.tar.gz -g

alias b := build
# Build with all features
build:
  cargo build --all-features

alias t := test
# Run tests
test:
  cargo nextest r --all-features

# Format with the nightly that CI checks against
fmt:
  cargo +nightly-2026-09-22 fmt --all

# Bump every crate and npm package to `version`, then make a signed commit and
# a signed tag. Pushing stays a separate step: `git push --follow-tags`.
release version:
  git diff --quiet && git diff --cached --quiet
  test "$(git branch --show-current)" = main
  cargo set-version --workspace {{quote(version)}}
  node --import @oxc-node/core/register scripts/misc/bump-version.js {{quote(version)}}
  pnpm install --lockfile-only
  git commit -am "chore(release): v{{version}}"
  git tag -s "v{{version}}" -m "v{{version}}"
