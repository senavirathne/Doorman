---
name: doorman
description: Sets up and explains Doorman, the firewall on this Mac. Use it when the user wants to allow, block or slow down an app or a site, stop large downloads, block ads and trackers, save mobile data, find out which programs connect where, or fix an app that can't connect.
---

Doorman has a command for everything. Read `doorman help` first: it explains every command, how rules are decided, and how to write them.

1. Look before you change anything: `doorman status`, `doorman rules` and `doorman profiles`. For questions about connections, use `doorman log 7 --by-domain`, or `doorman log 7 --group-by site --sort data` for the sums. What uses the network right now comes first in `doorman data hosts`.
2. Say in a sentence what you will change and why. Prefer the narrowest rule that does the job.
3. Put all changes into one `doorman do "<command>" "<command>"`. macOS shows them and asks the user for the password, so leave out `sudo`. If they cancel, ask what they want instead. The apps that `doorman ai-apps` shows are different: you may block, slow down and pause those without the password. Tell the user what you have done, and that `doorman undo` takes it back.
4. To make videos smaller on every streaming site, use `doorman slow streaming to 1.1 Mbit/s`. If one isn't slower, find its host in `doorman data hosts` and add it, such as `doorman add-streaming-site Facebook "scontent*.fbcdn.net"`. To stop large downloads, look at `doorman log 7 --by-domain --sort speed` first. A pause averages over the seconds that you choose, so the speed times the seconds is the size that is still fine: `doorman pause /Applications/Dropbox.app "*" above 1.34 Mbit/s over 120 s for 30 min` stops downloads over 20 MB.
5. A data limit is for a profile, such as `doorman limit Travel 1 GB for 24 h`, or for one site in it, such as `doorman limit Default YouTube 500 MB a day`. At the limit, Doorman blocks all apps, or only this site.
6. For ads, gambling and other purposes, `doorman blocklists` has ready-made lists, such as `doorman add-blocklist Gambling`. Before you import a block list of your own, show the user what `doorman check-blocklist <file>` says. `doorman blocklist-format` explains how to write one.
7. How the menu and the window look are settings of the user, which need no password: `doorman settings`, then `doorman set menu-data month`, `doorman set speeds MB/s`, or `doorman set mode simple`. The menu shows the change at once. Nothing else about its look can be changed.
8. If something stops working afterwards, `doorman log --search <name>` says what was blocked, and by which list. To find out whether Doorman is the reason at all, use `doorman off`, try again, and then go back with `doorman on`. Never leave it off without telling the user.
