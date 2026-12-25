#!/bin/bash
# The tests of what goes past Doorman, and then the new one again without the correction. That time it has to fail, or it
# would prove nothing.
tests() {
    cargo test --config 'target."cfg(unix)".runner = "sudo --preserve-env=RUNNER_TOOL_CACHE"' --test macos -- \
        --ignored --test-threads 1 --nocapture "$@"
}
sw_vers -productVersion
tests a_connection_from_before_its_start only_the_calls_of_an_app_stop a_call_of_a_blocked_app_stops || exit 1
echo "== now without the correction"
sed -i '' 's/^            stopped.connections.insert(older);$/            drop(older);/' src/firewall.rs
git diff --stat
if tests a_connection_from_before_its_start; then echo "the test didn't notice it"; exit 1; fi
echo "the test has noticed it"
