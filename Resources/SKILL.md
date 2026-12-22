---
name: doorman
description: Sets up and explains Doorman, the firewall on this Mac. Use it when the user wants to allow, block or slow down an app or a site, block ads and trackers, save mobile data, find out which programs connect where, or fix an app that can't connect.
---

Doorman has a command for everything. Read `doorman help` first: it explains every command, how rules are decided, and how to write them.

1. Look before you change anything: `doorman status`, `doorman rules` and `doorman profiles`. For questions about connections, use `doorman log 7 --by-domain`.
2. Say in a sentence what you will change and why. Prefer the narrowest rule that does the job.
3. Put all changes into one `doorman do "<command>" "<command>"`. macOS shows them and asks the user for the password, so leave out `sudo`. If they cancel, ask what they want instead.
4. Before you import a block list, show the user what `doorman check-blocklist <file>` says. `doorman blocklist-format` explains how to write one.
5. If something stops working afterwards, `doorman log --search <name>` says what was blocked, and by which list.
