# Releases are built and signed on the owner's Mac; GitHub Actions only runs the checks.
# The steps are in docs/development.md. The logic is in scripts/.

# The scripts read these from the environment.
export VERSION DRY_RUN

help:
	@echo "make check                   run the checks CI runs"
	@echo "make e2e                     build the e2e debug app and drive it like a person (macOS)"
	@echo "make e2e-release-check       prove a release build has no WebDriver server or fake paths"
	@echo "make release VERSION=x.y.z   build, sign and check a release, push its tag, upload a GitHub draft"
	@echo "make publish VERSION=x.y.z   publish that draft as the latest release, which the app updates to"
	@echo "Add DRY_RUN=1 to release or publish to run every check (and the build) and change nothing."

check:
	@sh scripts/check.sh

release:
	@sh scripts/release.sh

publish:
	@sh scripts/publish.sh

e2e:
	@sh e2e/run.sh

e2e-release-check:
	@sh e2e/release-check.sh

.PHONY: help check release publish e2e e2e-release-check
