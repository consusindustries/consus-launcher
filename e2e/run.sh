#!/bin/sh
# End-to-end check of one Launcher tool against a fake gateway (README.md).
#   e2e/run.sh opencode|cline|opencode-desktop [--net-sample] [--capture] [--keep] [--timeout N]
# --capture runs sudo tcpdump and works only where CI=true (GitHub's runners).
set -eu
cd "$(dirname "$0")/.."
exec python3 -I e2e/harness.py "$@"
