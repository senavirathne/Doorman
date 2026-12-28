#!/bin/bash
# again.sh <folder> <part>: repeats a part with each new commit, in the same Windows. That takes minutes instead of half an hour.
# Each result becomes a check of its commit, because GitHub shows the log of a job only at its end.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); work=$1; part=$2; last=; count=0
cd "$here/../.."
while [ $SECONDS -lt 18000 ]; do
    git fetch -q origin windows && commit=$(git rev-parse FETCH_HEAD)
    if [ "$commit" != "$last" ]; then
        last=$commit; count=$((count + 1)); result=failure
        git checkout -q --detach "$commit"
        {
            date -u
            (cd trial && cargo build --release --target x86_64-pc-windows-gnu 2>&1 | tail -3 &&
                cp target/x86_64-pc-windows-gnu/release/doorman-trial.exe facts.ps1 "$work/files/") &&
                python3 -u "$here/test.py" "$work" "$part" 2>&1 && result=success
        } >"$work/again.txt"
        grep -avE '^[A-Za-z0-9+/=]{60,}$|^--- |^ *$' "$work/again.txt" | cut -c1-230 | tail -c 60000 >"$work/result.txt"
        gh api "repos/$GITHUB_REPOSITORY/check-runs" -f name="Windows 11, $part, try $count" -f head_sha="$commit" -f status=completed \
            -f conclusion=$result -f 'output[title]'="$part" -f 'output[summary]'="$(tail -3 "$work/result.txt")" \
            -F 'output[text]'=@"$work/result.txt" --jq .html_url
    fi
    sleep 8
done
