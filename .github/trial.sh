#!/bin/bash
# Two tests of the firewall, and then one of them again without the correction. That time it has to fail, or it would
# prove nothing.
tests() {
    cargo test --config 'target."cfg(unix)".runner = "sudo --preserve-env=RUNNER_TOOL_CACHE"' --test macos -- \
        --ignored --test-threads 1 --nocapture "$@"
}
sw_vers -productVersion
tests only_the_calls_of_an_app_stop an_app_connects_while_macos_checks_its_signature a_call_of_a_blocked_app_stops || exit 1
echo "== now without the correction"
sed -i '' 's/^const ALL: &str = "ALL";/const ALL: \&str = "all";/' src/flows.rs
grep -n '^const ALL' src/flows.rs
if tests only_the_calls_of_an_app_stop; then echo "the test didn't notice it"; exit 1; fi
echo "the test has noticed it"
