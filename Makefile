# Releases are built and signed on the owner's Mac; GitHub Actions only runs the checks.
# The steps are in docs/development.md. The logic is in scripts/.

# The scripts read these from the environment.
export VERSION DRY_RUN

help:
	@echo "make check                   run the checks CI runs"
	@echo "make release VERSION=x.y.z   build, sign and check a release, push its tag, upload a GitHub draft"
	@echo "make publish VERSION=x.y.z   publish that draft as the latest release, which the app updates to"
	@echo "Add DRY_RUN=1 to release or publish to run every check (and the build) and change nothing."

check:
	@sh scripts/check.sh

release:
	@sh scripts/release.sh

publish:
	@sh scripts/publish.sh

.PHONY: help check release publish
