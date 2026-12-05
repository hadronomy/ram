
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
