# Doorman

Doorman decides which apps on your Mac may connect to the internet. It is a small, open alternative to Little Snitch for Intel Macs with macOS 13 Ventura or later.

- **Everything may connect at first.** Switch off what shouldn't. Or turn it around, so that nothing may connect except what you switch on.
- **Profiles** hold such lists for different occasions, such as home, or a journey with little mobile data. They can switch by themselves, at set times and on chosen networks.
- **Data use** shows how much each app has sent and received, and how fast it is right now. A profile can have a limit, such as 500 MB a day.
- **Speed limits** make streaming sites choose a lower video quality, which saves data.
- **A log of all connections** says which program contacted whom, who signed it, and what started it. You can copy it with a question for an AI, or save it as a file.
- **Blocklists** stop ads, trackers and malware for every app. Use public ones, which update themselves, or import your own, such as one that an AI wrote after it read your log.
- **Everything also works in Terminal**, so an AI can set up Doorman for you.
- **The door in the menu bar** switches between profiles and lists the latest connections: which app, where to, and whether it was allowed or blocked.
- **Doorman can also ask** when an app first connects, and remember your answer.
- Nothing to approve in System Settings, no kernel extension and no account.
- The rules are text files that you can read and edit.

> [!NOTE]
> Doorman is built for macOS 13 and later, but so far it has only been tested on macOS 15, because GitHub no longer has Macs with Ventura.

## Install

1. Open the latest run under **Actions** that has a green check mark, and download `Doorman.tar.gz` at the bottom of its page. GitHub deletes it after 90 days. To get a new one, open **Build** under **Actions** and choose **Run workflow**.
2. Double-click the file to unpack it.
3. Paste this into Terminal. It asks for your password, because only an administrator may change the Mac's packet filter.

```bash
bash ~/Downloads/Doorman/install.sh
```

Doorman now runs in the background and starts with your Mac. To install a newer version, first move the old `Doorman` folder and `Doorman.tar.gz` from Downloads to the Trash, then do the same again. Your profiles and rules stay.

## Menu bar

Click the door to see the latest connections, with the newest at the top. A check mark means allowed, a stop sign blocked. Point at one to change what happens from now on, such as *Always block, for example.com*. macOS then asks for an administrator's password, so that an app can't allow itself.

- The list is as it was when you opened the menu. Open it again to see what's new.
- Only administrators can see it, because it says which sites you visit.
- **Profile → Edit Profiles…** and the data use lead to Doorman's window. So does opening Doorman in the Applications folder.
- This hides the door until you next log in. Doorman keeps working without it.

```bash
launchctl bootout gui/$(id -u)/com.local.doorman.menu
```

## Profiles

In the menu, choose **Profile → Edit Profiles…** to add a profile or to change one. There are three kinds:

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

The menu shows how much data your apps have used today. Click it for each app's share and its speed right now. **This month** and **12 months** show a chart: point at a column for its amount, and click it for the apps of that day or month. Click an app to get to its switches. Today's numbers in Terminal:

```bash
doorman data
```

This counts what apps send and receive over the internet. It leaves out:

- your own network, such as a printer or a NAS
- what doesn't use TCP, such as DNS and most calls and games
- the few percent that each network adds for sending data in packets

The sums are in `/var/db/doorman`, in a file for each day of the last year.

A profile can have a **data limit**, such as 500 MB a day or 5 GB a month. Doorman warns you at four fifths of it. At the limit, apps can't connect to the internet any more, only to your own network. What you use under another profile doesn't count.

```bash
doorman limit Travel 500 MB a day
```

## Speed limits

Streaming sites choose the video quality by the speed they get. If you slow their videos down on a profile's page, they use less data:

| Speed | Quality | Data in an hour, at most |
| --- | --- | --- |
| 0.7 Mbit/s | about 360p | 315 MB |
| 1.1 Mbit/s | about 480p | 495 MB |
| 2.5 Mbit/s | about 720p | 1.1 GB |
| 5 Mbit/s | about 1080p | 2.3 GB |

The qualities are those that [YouTube recommends](https://support.google.com/youtube/answer/78358) these speeds for. Other sites differ a little.

- The page knows the hosts that the videos on YouTube, Facebook, Instagram, TikTok, X, Netflix and Twitch come from. For another site, play a video and look under **Connections** for the host with the most data.
- A limit is for a domain, not for a single web address, because HTTPS hides everything but the host.
- All connections to a site share its limit. It counts data in both directions.
- What is already loaded still plays in the old quality.
- A video that has only one quality stops and loads instead, if the limit is too low for it.

In Terminal, a limit can also be for one app:

```bash
doorman slow "*" "*.googlevideo.com" to 1.1 Mbit/s
```

```bash
doorman slow /Applications/Dropbox.app "*" to 2 Mbit/s
```

This ends a limit:

```bash
doorman slow "*" "*.googlevideo.com" never
```

## Connections

**Connections** in the window lists every program and destination of the last 30 days: how often, when and how much data, whether it was blocked, the country, who signed the program, and which script or program started it. Search it, or narrow it down with switches:

| Switch | What it does |
| --- | --- |
| Leave out web browsers | Leaves out the sites that you visit |
| Leave out what is blocked | Leaves out what Doorman blocked, or would block now |
| Leave out what you exported before | Leaves out the lines that you have copied or saved already |
| One line for each app and domain | Puts `a.example.com` and `b.example.com` on one line, `*.example.com`, and an app's helpers too |

Then export what is left:

- **Copy for an AI** puts the list on the clipboard, with a question about unusual connections, and asks for a [block list](#your-own-lists). Paste it into a chat.
- **Save as a file…** makes a table for a spreadsheet, or to attach to a chat.

**Map** shows the same connections by country. Click a country for its list. The country comes from public records about an address. For large services such as Google's, it can be the company's country rather than the server's.

The same in Terminal, here for the last 7 days:

```bash
doorman log 7 --by-domain --no-blocked --new
```

- HTTPS encrypts everything but the host, so there are full web addresses only for plain HTTP. What follows a question mark is left out, because it can hold passwords.
- The log says which sites you visit, so look through it before you share it.
- It stays in `/var/db/doorman/connections` for 30 days. Only an administrator can read it.

## Blocklists

**Blocklists** in the window has switches for public lists of hosts that serve ads, track people or spread malware. You can add any other list by its address. Doorman blocks the hosts on them for every app and in every profile, and looks for a new version once a day. That takes less than 1 MB for each of the suggested lists, and nothing if a list hasn't changed.

If a page stops working, look under **Connections** for what was blocked, and by which list. To make an exception, switch the host on in the app's list, or in Terminal:

```bash
doorman allow "*" "*.example.com"
```

- Doorman reads hosts files, lists of domains, and the rules of ad blockers that are about whole domains.
- An ad that comes from the same host as the page stays.

### Your own lists

1. Under **Connections**, choose **Copy for an AI**, and paste it into a chat. The AI explains your connections and answers with a block list.
2. Copy its whole answer.
3. Under **Blocklists**, choose **Import from the clipboard**.

Doorman first shows each line with the connections of the last 30 days that it would have blocked, and by which programs. Leave out what you want to keep, then add the list. Each list has a switch, so if something stops working, you can turn off the last one.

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

The rule with the most specific destination wins, then the one with the most specific app. Between equals, `block` wins. A `*` stands for any characters, such as in `/Applications/Adobe*`, `ads*.example.com` or `203.0.113.*`. You can edit the file, or use the command. Both apply at once. The file needs an app's real path. Safari and Homebrew's programs have links in the usual places, and only the command follows those.

```bash
doorman block "/Applications/Google Chrome.app" "*.doubleclick.net"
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

- **Claude Code:** the download has a skill, so that Claude knows Doorman by itself. This installs it. Then say what you want, such as "block ads in my apps" or "why does this app connect all the time?"

```bash
mkdir -p ~/.claude/skills/doorman && cp ~/Downloads/Doorman/SKILL.md ~/.claude/skills/doorman/
```

- **Another AI that runs commands:** tell it to read `doorman help`, and then what you want.
- **An AI in a chat:** open **Terminal and AI** in the window and copy the guide into the chat. The AI answers with commands, which you paste into Terminal.

When a command changes something, macOS shows the change and asks for an administrator's password. So an AI can prepare a change, but only you can approve it. For several changes with one question:

```bash
doorman do "add-profile Travel ask" "limit Travel 500 MB a day" "profile Travel"
```

With `sudo` in front, Terminal asks for the password instead. That also works over SSH.

Everything that you can click has a command:

| In the window or the menu | In Terminal |
| --- | --- |
| The latest connections, and an alert that waits for an answer | `doorman status` |
| Allow or block, always or for a while | `doorman allow`, `doorman block`, `doorman remove` |
| Data use | `doorman data`, `doorman data 30` |
| Connections, with their filters | `doorman log 7 --search curl --no-browsers` |
| Copy for an AI | `doorman log --for-ai` |
| Map | `doorman log --by-country` |
| Blocklists, and your own lists | `doorman blocklists`, `doorman check-blocklist`, `doorman import-blocklist` |
| Profiles, their kind, limits, times and networks | `doorman profiles`, `doorman kind`, `doorman limit`, `doorman schedule`, `doorman add-network` |
| Speed limits | `doorman slow "*" YouTube to 1.1 Mbit/s` |
| All rules, and how often they were used | `doorman rules --uses` |

An alert closes by itself when a command answers it. Only one question needs someone at the screen: whether an app may keep its rules although somebody else has signed it now.

## How it works

1. macOS has a packet filter, `pf`. Doorman has it send each new outgoing TCP connection to Doorman first.
2. The kernel's socket table says which app made the connection, and where to.
3. The app's first bytes name the host it wants, in TLS and in HTTP. Doorman can't read encrypted content.
4. The rules decide, or you do. Doorman then passes the data along, or resets the connection. When the rules change, it resets the open connections that are now blocked.

## Limits

- **TCP only.** Doorman refuses QUIC (UDP on port 443), so that apps use TCP instead. Other UDP traffic, such as DNS, calls and games, isn't filtered.
- **An app can lie about the host.** If you don't trust an app, block it for every address.
- **Programs that nobody signed can be replaced.** Doorman knows an app by its path, and only notices when its signature is another developer's.
- **Not filtered:** connections that were open before Doorman started, devices nearby over link-local IPv6, and virtual machines and other devices that share this Mac's internet connection.
- **Other programs can switch the packet filter off,** such as some VPN apps. Doorman checks every five seconds and takes over again. What connects in between isn't filtered.
- **iCloud Private Relay** doesn't work while Doorman runs. [macOS turns it off](https://support.apple.com/en-us/102022) when an app adds rules to the packet filter.

## Turn off

This lets everything through until your Mac restarts:

```bash
sudo launchctl bootout system/com.local.doorman
```

This turns Doorman on again without a restart:

```bash
sudo launchctl bootstrap system /Library/LaunchDaemons/com.local.doorman.plist
```

## Remove

```bash
bash ~/Downloads/Doorman/uninstall.sh
```

Your rules stay in `/etc/doorman.rules` and `/etc/doorman.profiles`, and your blocklists in `/etc/doorman.blocklists` and `/etc/doorman.lists`.

## Credits

- The table of countries is from [ip-location-db](https://github.com/sapics/ip-location-db), and the map from [Natural Earth](https://www.naturalearthdata.com). Both are in the public domain.
- The suggested blocklists are [Steven Black's](https://github.com/StevenBlack/hosts), under the MIT license. Doorman downloads them when you switch them on.

## Development

The tests that need no Mac:

```bash
cargo test
```

The tests with real apps, real sites and the real packet filter. They take over the Mac's network while they run:

```bash
CARGO_TARGET_X86_64_APPLE_DARWIN_RUNNER=sudo cargo test --test macos -- --ignored --test-threads 1
```

GitHub runs both on each push, on an Intel Mac with macOS 15. It also installs the finished package, answers its alerts and removes it again.
