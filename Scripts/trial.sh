#!/bin/bash
# Which sites deliver an icon to the request that Doorman makes? This file goes away again.
ask() {
    curl=(/usr/bin/curl --disable --silent --show-error --location --max-redirs 3 --proto =https --max-time 4 --max-filesize 200000)
    "${curl[@]}" --output "icon-$1" --write-out '%{http_code} %{size_download} %{time_total}' "https://$1/favicon.ico" 2>&1 | tr '\n' ' '
    echo "| $(file -b "icon-$1" 2>/dev/null | cut -c1-60)"
}
while IFS=$'\t' read -r name home _; do echo "$name | $home | $(ask "$home")"; done <src/sites.tsv
for home in example.com iana.org bbc.co.uk www.bbc.co.uk nytimes.com www.nytimes.com daraz.lk ikman.lk dialog.lk adaderana.lk mozilla.org; do echo "other | $home | $(ask "$home")"; done
