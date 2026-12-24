#!/bin/bash
# Runs the test of a VPN with Doorman, and then without the rule that keeps other networks away from the address in the
# tunnel. The second time, the test has to fail, or it would prove nothing.
vpn_test() {
    cargo test --config 'target."cfg(unix)".runner = "sudo"' --test macos -- --ignored --test-threads 1 --nocapture \
        apps_connect_through_a_vpn puts_the_network_back
}
sw_vers -productVersion
vpn_test || exit 1
echo "== now without the rule"
python3 - <<'END_OF_CHANGE'
path = "src/macos/packet_filter.rs"
text = open(path).read()
rule = 'format!("block drop in quick on ! {interface} inet6 from any to {address}\\n")'
assert text.count(rule) == 1
open(path, "w").write(text.replace(rule, 'format!("# {interface} {address}\\n")'))
END_OF_CHANGE
if vpn_test; then echo "the test didn't notice it"; exit 1; fi
echo "the test has noticed it"
