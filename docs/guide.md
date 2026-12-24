# Doorman's guide

[Install](#install) · [Simple and advanced](#simple-and-advanced) · [Menu bar](#menu-bar) · [Settings](#settings) · [Profiles](#profiles) · [Data use](#data-use) · [Speed limits](#speed-limits) · [Large downloads](#large-downloads) · [Connections](#connections) · [Blocklists](#blocklists) · [Rules](#rules) · [Terminal and AI](#terminal-and-ai) · [How it works](#how-it-works) · [Limits](#limits) · [Turn off](#turn-off) · [Remove](#remove) · [Credits](#credits) · [Development](#development)

> [!NOTE]
> Doorman is built for macOS 13 and later. It is tested on macOS 15 and 26, on Macs with Apple silicon and Intel. GitHub, which runs the tests, has no Macs with other versions.

## Install

1. Download the file for your Mac: [Apple silicon](https://github.com/senavirathne/Doorman/releases/latest/download/Doorman-Apple-silicon.tar.gz) or [Intel](https://github.com/senavirathne/Doorman/releases/latest/download/Doorman-Intel.tar.gz). **Apple menu → About This Mac** names the chip or processor.
2. Double-click the file to unpack it.
3. Paste this into Terminal. It asks for your password, because only an administrator may change the Mac's packet filter.

```bash
bash ~/Downloads/Doorman/install.sh
```

If you open `Doorman.app` in the folder instead, macOS says that it could not verify it. Click **Done**. Doorman isn't registered with Apple, which costs money each year. The command puts the app into the Applications folder, and there it opens.

Doorman now runs in the background and starts with your Mac. To install a newer version, first move the old `Doorman` folder and its `.tar.gz` file from Downloads to the Trash, then do the same again. Your profiles and rules stay.

## Simple and advanced

Doorman has two designs. The switch between them is at the top right of the window, and at the bottom of the menu. It changes both.

**Simple** is what you see first. It has what you need every day, on one page:

- **Apps,** with the data that each has used, and a switch. If one downloads a lot right now, Doorman names the site behind it, such as "7.7 Mbit/s · YouTube". Click an app to see its sites with their data, and to switch single ones.
- **Block ads and trackers** in every app.
- **Video quality** for YouTube, Facebook, Netflix and others. Doorman slows them down, so they send smaller videos.
- **Data limit,** such as 1 GB for 24 hours. It counts from the moment you choose it. At the limit, every app stops. **1 GB more** starts the same limit again.
- **Profile,** at the top. One of the choices is **Off,** which [turns Doorman off](#turn-off).

**Advanced** has everything else in this guide: single connections, your own blocklists and rules, times, networks, large downloads and the log. What you set there also applies in the simple mode.

```bash
doorman set mode advanced
```

## Menu bar

Click the door to see your apps, with the ones that use the most data first. The numbers count on while you watch. At the top, you can choose between today, this month and the current session.

- **The switch** turns an app's connections on or off, at once and without a password. If you have allowed one of its sites on its own, that site stays on. In the simple mode, the app then says "Off, except Facebook", for example.
- **Click an app** to see the sites that it uses, such as Facebook or WhatsApp in a browser, with the most data first. Doorman knows which hosts belong to well-known sites. Others go by their domain. In the simple mode, each site has a switch.
- **Orange** marks what downloads at 1 Mbit/s or more. The app names the site that makes up most of it.
- **A blinking red dot** at an app's icon means that the app keeps trying to connect, and Doorman keeps blocking it. Open the app, and the dot shows you which site it tries. It ends ten seconds after the last try. If your Mac has **Reduce motion** switched on, the dot doesn't blink.
- **Click a site** in the advanced mode to see its hosts, each with its data and its speed right now. A green dot means allowed, a red one blocked. The red one blinks while the app keeps trying.
- **Click a host** to block or allow it: always, for an hour, until the app quits, until the Mac restarts, or for every app. You can also limit its speed.
- **The profile** in use is at the top. Click it to choose another one, or [**Off**](#turn-off). The door in the menu bar is dim while Doorman is off.
- **The pin** at the lower right keeps the menu open in a small window of its own, so that you can watch the connections while you work. It stays above other windows, on every desktop. You can move it and change its size. Click the pin again, or the door, to close it.
- **Quit…** at the bottom [closes Doorman completely](#turn-off).
- Only administrators can see the apps, because they say which sites you visit.

The menu and the simple mode need no password, except to quit. The firewall takes such changes only from Doorman's own app. The advanced window and the command `doorman` still ask for a password. A program that you let control your Mac, in System Settings under Accessibility, could click the switches too.

- This hides the door until you next log in. Doorman keeps working without it.

```bash
launchctl bootout gui/$(id -u)/com.local.doorman.menu
```

A site's icon comes from the site itself, once a month. Doorman only asks sites that an app was just allowed to connect to, so it contacts nothing that you have blocked.

## Settings

**Settings** in the advanced window changes how things look, without a password:

- **Speeds** in Mbit/s or in MB/s. 8 Mbit/s are 1 MB/s.
- **Data in the menu** of the current session, of today or of this month.
- **Log of connections:** how long they stay, and how large the log may get. At first that is 30 days and 100 MB. Doorman deletes what is older, and then the oldest until the rest fits. This is for the whole Mac, so it asks for the password.

```bash
doorman set speeds MB/s
```

```bash
doorman set menu-data month
```

```bash
doorman keep-log 14 days
```

```bash
doorman keep-log 50 MB
```

## Profiles

Open Doorman from its menu or the Applications folder to add a profile or to change one. There are three kinds:

| Kind | What may connect |
| --- | --- |
| Block list | Every app, except the ones you switch off |
| Allow list | No app, except the ones you switch on |
| Ask | Doorman asks about each app that you haven't switched on or off |

- Apps appear in the list when they connect, and you can add others. Open an app's destinations to switch single hosts.
- Another profile, or a changed one, applies at once. It also ends open connections that it blocks.
- A new allow list already has the parts of macOS that check certificates and sign in to networks such as a hotel's.
- A profile can be used **by itself**: at set times, such as Work on weekdays from 9:00 to 17:00, and on chosen networks, such as a hotel's. Then Doorman goes back to the profile before. One that you choose in between stays until the next change. Doorman recognizes a network by its router.
- **All rules** shows how often each rule was used in the last 30 days, so that you can remove those you no longer need.
- When an allow list keeps an app from connecting, a notification says so, once a day for each app. Click it to put the app on the list. The first time, macOS asks whether Doorman may show notifications.
- When Doorman asks, you can allow or block an app always for this host, always for every address, for an hour, until it quits, until the Mac restarts, or only this time. Without an answer, the connection is blocked after a minute.

The same works [in Terminal](#terminal-and-ai):

```bash
doorman add-profile Travel allow-list
```

```bash
doorman profile Travel
```

```bash
doorman schedule Travel sat-sun 08:00-20:00
```

```bash
doorman add-network Travel "Hotel Zur Post"
```

## Data use

The menu shows how much data your apps have used today. **Data use** in the advanced window has each app's share and its speed right now. Click an app to see which sites and hosts it has used the data for. The busiest are orange. **This month** and **12 months** show a chart: point at a column for its amount, and click it for the apps of that day or month.

**Current session** counts from the moment your Mac connects to a network, such as when you plug in a dongle, until it disconnects. Sleep can disconnect it, too. The numbers stay until the next session begins. It also starts again when Doorman does, such as after an update.

The numbers in Terminal, for each app and for each host:

```bash
doorman data
```

```bash
doorman data hosts
```

This counts what apps send and receive over the internet. It leaves out:

- your own network, such as a printer or a NAS
- what doesn't use TCP, such as DNS and most calls and games
- the few percent that each network adds for sending data in packets

The sums are in `/var/db/doorman`, in a file for each day of the last year. Those for each host stay only as long as the [log](#connections).

### Data limits

A profile can have a data limit. It counts from the moment you set it, so it comes on top of what you have already used:

- **1 GB for 24 h** is like a package of mobile data: when the time is over, the limit ends by itself, and Doorman tells you what you used. The end can also be a time, such as `until 18:00` or `until midnight`.
- **500 MB a day** or **5 GB a month** begins again each day or month. It can end as well: `500 MB a day for 7 days`.

Doorman warns you at four fifths of the limit. At the limit, apps can't connect to the internet any more, only to your own network. What you use under another profile doesn't count.

```bash
doorman limit Travel 1 GB for 24 h
```

Set the same limit again to begin at zero, such as after you have bought more. `none` removes it.

## Speed limits

Streaming sites choose the video quality by the speed they get. If you slow their videos down, they use less data. **Streaming sites** in the window has one speed for all of them, which is also the video quality in the simple mode:

| Speed | Quality | Data in an hour, at most |
| --- | --- | --- |
| 0.7 Mbit/s | about 360p | 315 MB |
| 1.1 Mbit/s | about 480p | 495 MB |
| 2.5 Mbit/s | about 720p | 1.1 GB |
| 5 Mbit/s | about 1080p | 2.3 GB |

The qualities are those that [YouTube recommends](https://support.google.com/youtube/answer/78358) these speeds for. Other sites differ a little.

Choose a speed, or type any other:

```bash
doorman slow streaming to 1.1 Mbit/s
```

The page knows where the videos of 18 sites come from, such as YouTube, Facebook, TikTok, Netflix and Prime Video. Sites change these addresses, so you can change the list:

- Click **2 addresses** below a site to see them, and to switch off one that slows down too much. The switch in front of a site is for all of them.
- **Add an address** shows what has used the most data this month and isn't on the list. One click adds it. For any other, play a video and look under **Connections** for the host with the most data. You can paste a whole web address.
- **Back to Doorman's own list** undoes all your changes. Otherwise they stay when a new version of Doorman knows more addresses. They are in `/etc/doorman.streaming-sites`.

```bash
doorman add-streaming-site Facebook "scontent*.fbcdn.net"
```

```bash
doorman remove-streaming-site Netflix
```

Good to know:

- A limit is for a host, not for a single web address, because HTTPS hides everything but the host.
- Each address on the list has the speed for itself. All connections to it share that. It counts data in both directions.
- What is already loaded still plays in the old quality.
- A video that has only one quality stops and loads instead, if the limit is too low for it.

### Limits for one site or app

Any site or app can have a speed of its own, which all its connections share. There are three ways:

- On a profile's page, under **Speed of a site or an app**.
- In the menu, open an app and then **All connections**, or one of its sites and then **All of …**.
- In Terminal. The first of these is for an app, the second for a site in every app, and the third for its videos only:

```bash
doorman slow /Applications/Dropbox.app to 2 Mbit/s
```

```bash
doorman slow "*" site:facebook.com to 2 Mbit/s
```

```bash
doorman slow "*" YouTube to 2.5 Mbit/s
```

This ends a limit:

```bash
doorman slow /Applications/Dropbox.app never
```

Good to know:

- An app's limit counts everything that the app loads, also from a site with a limit of its own.
- A limit for a single site comes before the one for all streaming sites.
- Calls and games mostly use UDP, which doesn't pass Doorman. So no limit slows them down.

## Large downloads

A **pause** stops what downloads too fast. Once an app downloads from a site faster than you allow, on average over so many seconds, Doorman ends the connection and blocks the site for that app for a while. Slower downloads go on. This stops large files, while messages and pictures still arrive:

```bash
doorman pause /Applications/WhatsApp.app "*" above 5 Mbit/s over 10 s for 30 min
```

- **Find the limit** under [Connections](#connections). It shows the same average for each app and site. A picture is fast for a moment, but only a large file is fast for 30 or 60 seconds, so a longer time tells them apart better.
- **It costs what arrives until then.** 5 Mbit/s over 10 seconds are 6 MB. Doorman can't know the size of a file before, because HTTPS hides it.
- With `"*"`, only the site that was too fast is blocked. If you name sites, such as `"media*.example.net"`, all of them are measured together and blocked together.
- You get a notification. To let the file through, allow the site in the menu for an hour, and start the download again. Such a permission for a while comes before the pause, but a rule without an end doesn't.
- Your own network can be as fast as it likes.

This ends it:

```bash
doorman pause /Applications/WhatsApp.app "*" never
```

## Connections

**Connections** in the window lists every program and destination of the last 30 days: how often, when and how much data, whether it was blocked, the country, who signed the program, and which script or program started it. Search it, or narrow it down with switches:

| Switch | What it does |
| --- | --- |
| Leave out web browsers | Leaves out the sites that you visit |
| Leave out what is blocked | Leaves out what Doorman blocked, or would block now |
| Leave out what you exported before | Leaves out the lines that you have copied or saved already |
| One line for each app and domain | Puts `a.example.com` and `b.example.com` on one line, `*.example.com`, and an app's helpers too |

**Click the title of a column** to sort by it, and once more for the other way round. **Group by** puts the lines of each app, site or country together, with their sums. Click a group to see its lines. 
The search can also take a [regular expression](https://docs.rs/regex-lite/latest/regex_lite/#syntax), whatever the case:

| What you want | Regular expression |
| --- | --- |
| Hosts that begin with ads or track | `^(ads\|track)` |
| One app and one site | `Edge.*facebook` |
| A range of addresses | `^157[.]240[.]` |
| Other ports than 443 | `!:443$` |
| Everything but two companies | `!google\|apple` |

Below the titles, each column has a field of its own. With several, all have to match:

| Column | Regular expression | What you see |
| --- | --- | --- |
| Program | `^Microsoft` | Apps whose name begins with Microsoft |
| Where to | `!google\|apple` | Everything but these two. The country counts, too, such as `^Germany$`. |
| Data | `GB$` | A gigabyte or more |
| Last | `^(22\|23\|0[0-5]):` | From 22:00 until 6:00 |

It doesn't have look-around, such as `(?!…)`, or references back, such as `\1`. The `!` in front is Doorman's own.

**Speed** is how fast the program downloaded from there in its fastest 5 seconds, over all its connections to it. Below it is the speed right now, while something loads. Choose above the table how many seconds the average covers: a picture is fast for a moment, but only a large file or a video is fast for 30 seconds. The numbers for today count on while you watch.

Then export what is left:

- **Copy for an AI** puts the list on the clipboard, with a question about unusual connections, and asks for a [block list](#your-own-lists). Paste it into a chat.
- **Save as a file…** makes a table for a spreadsheet, or to attach to a chat.

**Map** shows the same connections by country. Click a country for its list. The country comes from public records about an address. For large services such as Google's, it can be the company's country rather than the server's.

The same in Terminal, here for the last 7 days:

```bash
doorman log 7 --by-domain --no-blocked --new
```

This shows which site used the most data:

```bash
doorman log --group-by site --sort data
```

This finds what is fast for longer than a moment:

```bash
doorman log --speed-over 30
```

- HTTPS encrypts everything but the host, so there are full web addresses only for plain HTTP. What follows a question mark is left out, because it can hold passwords.
- The log says which sites you visit, so look through it before you share it.
- It stays in `/var/db/doorman/connections` for 30 days, or [as long as you choose](#settings), and never gets larger than you allow. Only an administrator can read it.

## Blocklists

**Blocklists** in the window has a ready-made list for each purpose: ads, trackers and malware, phishing and scams, gambling, adult sites, social networks, piracy, and fake news. Doorman blocks what is on a list for every app and in every profile.

Each ready-made list comes from several public lists. Click **5 of 7 addresses** to see them, and switch on those that you want. Doorman counts a host once, however many of them have it. For each address, it says whether somebody still looks after it:

- **Changed today: 1,120 added, 15 removed** is what the latest version has changed.
- **No change since 20 July,** in orange, means that nothing has changed for more than 30 days.
- **Checked 14:03** is when Doorman last asked for a new version.

Doorman asks once a week, or when you click **Look for new versions now**. The usual lists for ads take about 10 MB at first, and about 7 MB each week, because three of them change every few days. A list that hasn't changed takes nothing.

```bash
doorman update-blocklists
```

You can add any other public list by its address.

If a page stops working, look under **Connections** for what was blocked, and by which list. If a list is often wrong, switch off its address. To make a single exception, switch the host on in the app's list, or in Terminal:

```bash
doorman allow "*" "*.example.com"
```

- Doorman reads hosts files, lists of domains, and the rules of ad blockers that are about whole domains.
- An ad that comes from the same host as the page stays.

### Your own lists

1. Under **Connections**, choose **Copy for an AI**, and paste it into a chat. The AI explains your connections and answers with a block list.
2. Copy its whole answer.
3. Under **Blocklists**, choose **Import from the clipboard**.

Doorman first shows each line with the connections of the last 30 days that it would have blocked, and by which programs. Leave out what you want to keep, then add the list. Each list has a switch, so if something stops working, you can turn off the last one. **Delete** removes a list that you have added for good. The ready-made lists stay there, but they do nothing while they are off.

For a chat that doesn't know the format, choose **Copy the format for an AI**. You can also write a list yourself:

```text
# Name: Ads and trackers

# Ads
doubleclick.net                        # a domain, and every name below it
ads*.example.com                       # * stands for any characters

# Addresses
203.0.113.7
203.0.113.*                            # a range, also as 203.0.113.0/24
example.com:8080                       # only this port

# Web addresses, only for http
http://example.com/ads/*

# Programs
/usr/local/bin/updater *               # everything it does
/Applications/Example.app example.com  # only this destination
```

- HTTPS hides everything after the host. So for an `https://` address, a list can only name the whole site. Doorman says so when a line can't work.
- A rule that names a host or its domain comes before a list. For a line about everything a program does, a rule that names the program does too.
- The lists are in `/etc/doorman.lists`. You can edit them there, and Doorman notices.

## Rules

A profile is a file with one rule on each line, in `/etc/doorman.profiles`. `/etc/doorman.rules` is always the one in use:

```
allow * *
block /Applications/Google Chrome.app *.doubleclick.net
block /Applications/Dropbox.app *
block * 203.0.113.7
```

`site:facebook.com` stands for all of Facebook, whose hosts have other domains too, such as `fbcdn.net`. For a site that Doorman doesn't know, it stands for the domain.

The rule with the most specific destination wins, then the one with the most specific app. Between equals, `block` wins. A site counts as less specific than a host or a domain. A `*` stands for any characters, such as in `/Applications/Adobe*`, `ads*.example.com` or `203.0.113.*`. You can edit the file, or use the command. Both apply at once. The file needs an app's real path. Safari and Homebrew's programs have links in the usual places, and only the command follows those.

```bash
doorman block "/Applications/Google Chrome.app" site:facebook.com
```

A rule for an app stays with its developer. If somebody else has signed the program at that place, Doorman asks before the rule applies, because another program may have taken the app's place. It can't tell for programs without a signature, such as most of Homebrew's.

A rule can end. Then the one without an end for the same app and destination applies again, if there is one:

```bash
doorman allow /Applications/Dropbox.app until 18:00
```

It can also last `until quit`, which is when the app quits, or `until restart` of the Mac.

To watch the connections as they happen:

```bash
log stream --predicate 'process == "doorman"'
```

## Terminal and AI

Whatever the window can do or show, the command `doorman` can too. This explains all of it:

```bash
doorman help
```

It is written for AIs as well as for people:

- **Claude Code:** with a skill, Claude knows Doorman by itself. Download [SKILL.md](../Resources/SKILL.md), and paste this into Terminal. Then say what you want, such as "block ads in my apps" or "why does this app connect all the time?"

```bash
mkdir -p ~/.claude/skills/doorman && mv ~/Downloads/SKILL.md ~/.claude/skills/doorman/
```

- **Another AI that runs commands:** tell it to read `doorman help`, and then what you want.
- **An AI in a chat:** open **Terminal and AI** in the window and copy the guide into the chat. The AI answers with commands, which you paste into Terminal.

When a command changes something, macOS shows the change and asks for an administrator's password. So an AI can prepare a change, but only you can approve it, except for the apps that you have [chosen for this](#what-an-ai-may-change-without-your-password). For several changes with one question:

```bash
doorman do "add-profile Travel ask" "limit Travel 500 MB a day" "profile Travel"
```

With `sudo` in front, Terminal asks for the password instead. That also works over SSH.

### What an AI may change without your password

Some requests should just work, such as "stop WhatsApp when it downloads something large". So under **Terminal and AI** you can switch on the apps that an AI may restrict without your password. At first there are none.

- For these apps, an AI may block connections, slow them down, or pause a site that gets too fast.
- It can never allow anything, make anything faster, or replace a rule or a limit that you have set. All of that still asks for your password, and so does every change to other apps.
- Doorman tells you about each change. **What an AI has changed** lists them all, with the program that did it. You can take back a single one, or all at once. The simple mode shows this list too.

The firewall checks this, not the AI. But Doorman can't tell an AI from any other program that runs under your name. So choose apps that may lose their connection without harm, and leave out what protects you, such as a virus scanner.

```bash
doorman add-ai-app /Applications/WhatsApp.app
```

An AI, or you, can then use this without a password:

```bash
doorman pause /Applications/WhatsApp.app "*" above 5 Mbit/s over 10 s for 30 min
```

This takes back what the latest command has changed:

```bash
doorman undo
```

Everything that you can click has a command:

| In the window or the menu | In Terminal |
| --- | --- |
| The latest connections, and an alert that waits for an answer | `doorman status` |
| Allow or block, always or for a while | `doorman allow`, `doorman block`, `doorman remove` |
| Data use | `doorman data`, `doorman data hosts`, `doorman data 30` |
| Connections, with their filters | `doorman log 7 --search curl --no-browsers` |
| Copy for an AI | `doorman log --for-ai` |
| Map | `doorman log --by-country` |
| Blocklists, and your own lists | `doorman blocklists`, `doorman add-blocklist Gambling`, `doorman update-blocklists`, `doorman check-blocklist`, `doorman import-blocklist` |
| Profiles, their kind, limits, times and networks | `doorman profiles`, `doorman kind`, `doorman limit`, `doorman schedule`, `doorman add-network` |
| Off, and Quit | `doorman off`, `doorman on`, `doorman quit`, `doorman start` |
| Streaming sites | `doorman slow streaming to 1.1 Mbit/s`, `doorman streaming-sites`, `doorman add-streaming-site` |
| Speed limits | `doorman slow "*" example.com to 1.1 Mbit/s`, or `doorman slow /Applications/Dropbox.app to 2 Mbit/s` |
| Apps for an AI, and what it has changed | `doorman ai-apps`, `doorman add-ai-app`, `doorman ai-changes`, `doorman undo` |
| Settings | `doorman set speeds MB/s` |
| Pauses for large downloads | `doorman pause "*" "*" above 5 Mbit/s over 30 s for 1 h` |
| All rules, and how often they were used | `doorman rules --uses` |

An alert closes by itself when a command answers it. Only one question needs someone at the screen: whether an app may keep its rules although somebody else has signed it now.

## How it works

1. macOS has a packet filter, `pf`. Doorman has it send each new outgoing TCP connection to Doorman first.
2. The kernel's socket table says which app made the connection, and where to.
3. The app's first bytes name the host it wants, in TLS and in HTTP. Doorman can't read encrypted content.
4. The rules decide, or you do. Doorman then connects to the server and passes the data along, or it resets the connection. When the rules change, it resets the open connections that are now blocked.
5. If the server doesn't answer within 0.4 seconds, Doorman also tries the host's other addresses, such as an IPv6 address when only IPv6 works on your network. The rules apply to each of them, and it stays on the network that the app uses, such as your VPN. If nothing answers within 20 seconds, it resets the connection.

## Limits

- **TCP only.** Doorman refuses QUIC (UDP on port 443), so that apps use TCP instead. Other UDP traffic, such as DNS, calls and games, isn't filtered.
- **Every address seems to answer.** macOS tells an app that it is connected as soon as its connection has come to Doorman, before Doorman has reached the server. So a tool that only tests whether a port is open finds every port open, and `curl -4` can succeed over IPv6. The [log](#connections) has the address that answered. An app that doesn't name its host, such as SSH, stays at its address.
- **An app can lie about the host.** If you don't trust an app, block it for every address.
- **Programs that nobody signed can be replaced.** Doorman knows an app by its path, and only notices when its signature is another developer's.
- **Not filtered:** connections that were open before Doorman started, devices nearby over link-local IPv6, and virtual machines and other devices that share this Mac's internet connection.
- **Other programs can switch the packet filter off,** such as some VPN apps. Doorman checks every five seconds and takes over again. What connects in between isn't filtered.
- **iCloud Private Relay** doesn't work while Doorman runs. [macOS turns it off](https://support.apple.com/en-us/102022) when an app adds rules to the packet filter.

## Turn off

There are two ways, depending on whether you want the door to stay.

**Off** is in every list of profiles: at the top of the menu, at the top of the simple window, and below the profiles in the advanced window. Without a profile, Doorman does nothing. No app is blocked, slowed down or asked about, data limits and blocklists don't apply, and connections don't even pass Doorman. So it counts no data either.

- It stays off, also after your Mac restarts and when a profile's time comes, until you choose a profile.
- The door in the menu bar is dim meanwhile.
- What connects while Doorman is off stays unfiltered until that connection ends, also once Doorman is on again.

```bash
doorman off
```

This goes back to the profile from before:

```bash
doorman on
```

**Quit…** at the bottom of the menu closes Doorman completely, with its firewall and the door. macOS asks for your password first, because afterwards nothing shows that your Mac is without it. Doorman is back when your Mac restarts. To have it back earlier, open it from the Applications folder, and choose **Start Doorman…**.

```bash
doorman quit
```

```bash
doorman start
```

## Remove

```bash
bash ~/Downloads/Doorman/uninstall.sh
```

Your rules stay in `/etc/doorman.rules` and `/etc/doorman.profiles`, your blocklists in `/etc/doorman.blocklists` and `/etc/doorman.lists`, and your streaming sites in `/etc/doorman.streaming-sites`.

## Credits

- Doorman has the [MIT license](../LICENSE). Its folder has the licenses of all the libraries that are built into it, under `Licenses`. The installed app has them too, in `/Applications/Doorman.app/Contents/Resources/Licenses`.
- The list of public suffixes is [Mozilla's](https://publicsuffix.org), under the Mozilla Public License 2.0.
- The table of countries is from [ip-location-db](https://github.com/sapics/ip-location-db), and the map from [Natural Earth](https://www.naturalearthdata.com). Both are in the public domain.
- The ready-made blocklists come from [hBlock](https://hblock.molinero.dev) (MIT license), [HaGeZi](https://github.com/hagezi/dns-blocklists) (GPL 3), [OISD](https://oisd.nl) (GPL 3), [1Hosts](https://github.com/badmojr/1Hosts) (Mozilla Public License 2.0), the [Block List Project](https://github.com/blocklistproject/Lists) (public domain) and [Steven Black](https://github.com/StevenBlack/hosts) (MIT license). Doorman doesn't contain them. It downloads them from their authors when you switch them on.

## Development

The tests that need no Mac:

```bash
cargo test
```

The tests with real apps, real sites and the real packet filter. They take over the Mac's network while they run:

```bash
cargo test --config 'target."cfg(unix)".runner = "sudo"' --test macos -- --ignored --test-threads 1
```

GitHub runs both on each push, with macOS 15 and 26, on Macs with Intel and with Apple silicon. There, it also installs the finished packages, answers their alerts and removes them again.
