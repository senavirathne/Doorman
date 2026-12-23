#!/bin/bash
# What do the sites without a favicon.ico offer in the header of their page? This file goes away again.
curl=(/usr/bin/curl --disable --silent --show-error --location --max-redirs 3 --proto =https --max-time 5 --max-filesize 300000 --compressed)
for page in www.messenger.com chatgpt.com openai.com gemini.google.com ads.google.com outlook.live.com onedrive.live.com discord.com www.dropbox.com www.yahoo.com www.notion.so example.com dialog.lk www.dialog.lk adaderana.lk www.daraz.lk; do
    echo "== $page | $("${curl[@]}" --output page --write-out '%{http_code} %{size_download} %{url_effective}' "https://$page/" 2>&1 | tr '\n' ' ')"
    head -c 200000 page | tr '\n' ' ' | grep -oiE '<link[^>]*rel="?[^">]*icon[^>]*>' | cut -c1-230 | head -6
    rm -f page
done
for icon in chat.openai.com/favicon.ico openai.com/favicon.ico www.openai.com/favicon.ico platform.openai.com/favicon.ico auth.openai.com/favicon.ico help.openai.com/favicon.ico cdn.oaistatic.com/favicon.ico chatgpt.com/favicon.png chatgpt.com/favicon-32x32.png chatgpt.com/apple-touch-icon.png chatgpt.com/cdn/assets/favicon-l4nq08hd.svg cdn.oaistatic.com/assets/favicon-l4nq08hd.svg cdn.oaistatic.com/assets/favicon-32x32-c4nq08hd.png openai.com/favicon.svg openai.com/apple-icon.png chatgpt.com/apple-touch-icon-precomposed.png ios.chat.openai.com/favicon.ico; do
    echo "-- $icon | $("${curl[@]}" --output icon --write-out '%{http_code} %{size_download}' "https://$icon" 2>&1 | tr '\n' ' ') | $(file -b icon | cut -c1-70)"; rm -f icon
done
