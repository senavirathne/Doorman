# Doorman's guide

[Install](#install) · [Simple and advanced](#simple-and-advanced) · [Your approval](#your-approval) · [Menu bar](#menu-bar) · [Settings](#settings) · [About](#about) · [Profiles](#profiles) · [Data use](#data-use) · [Speed limits](#speed-limits) · [Large downloads](#large-downloads) · [Calls](#calls) · [Connections](#connections) · [Blocklists](#blocklists) · [Rules](#rules) · [Terminal and AI](#terminal-and-ai) · [How it works](#how-it-works) · [Limits](#limits) · [Turn off](#turn-off) · [Remove](#remove) · [Credits](#credits) · [Development](#development)

> [!NOTE]
> This guide is about version 0.7.8. In earlier versions, some things look different.
>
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

## Your approval

Whoever can change Doorman decides what your Mac lets out. So nothing about your network changes without you: no switch, rule, limit, list or profile, and not **Off** or **Quit** either.

macOS shows you what will change, such as "Doorman is trying to block Dropbox everywhere". You approve it with your fingerprint, if your Mac has Touch ID, or with your password. macOS checks that, and Doorman never sees either.

- **Cancel** changes nothing. After that, other programs have to wait for 20 seconds before they can ask you again.
- **When another program asks,** such as an AI, the question names it: "Asked by claude, Terminal". If you didn't expect that, cancel.
- **Many changes at once** need only one approval. If there are too many for the question, Doorman shows you the whole list first.
- **Not asked:** how things look, taking back what an AI has changed, and the restrictions for the [apps that you have chosen for an AI](#what-an-ai-may-change-without-your-approval).
- **In an account that isn't an administrator's,** macOS asks for an administrator's name and password.

In Terminal, `sudo` in front of a command works too, such as over SSH. The question on the screen is safer, because it comes from macOS and names the change.

## Menu bar

Click the door to see your apps, with the ones that use the most data first. The numbers count on while you watch. At the top, you can choose between today, this month and the current session.

- **The switch** turns an app's connections on or off. If you have allowed one of its sites on its own, that site stays on. In the simple mode, the app then says "Off, except Facebook", for example.
- **Click an app** to see the sites that it uses, such as Facebook or WhatsApp in a browser, with the most data first. Doorman knows which hosts belong to well-known sites. Others go by their domain. In the simple mode, each site has a switch.
- **Orange** marks what downloads at 1 Mbit/s or more. The app names the site that makes up most of it.
- **A blinking red dot** at an app's icon means that the app keeps trying to connect, and Doorman keeps blocking it. Open the app, and the dot shows you which site it tries. It ends ten seconds after the last try. If your Mac has **Reduce motion** switched on, the dot doesn't blink.
- **Click a site** in the advanced mode to see its hosts, each with its data and its speed right now. A green dot means allowed, a red one blocked. The red one blinks while the app keeps trying.
- **Click a host** to block or allow it: always, for an hour, until the app quits, until the Mac restarts, or for every app. You can also limit its speed. **All connections** does the same for the whole app, and **All of …** for a whole site.
- **The profile** in use is at the top. Click it to choose another one, or [**Off**](#turn-off). The door in the menu bar is dim while Doorman is off.
- **The pin** at the lower right keeps the menu open in a small window of its own, so that you can watch the connections while you work. It stays above other windows, on every desktop. You can move it and change its size. Click the pin again, or the door, to close it. `doorman set pin on` pins it from Terminal.
- **Quit…** at the bottom [closes Doorman completely](#turn-off).
- Only administrators can see the apps, because they say which sites you visit.

This hides the door until you next log in. Doorman keeps working without it.

```bash
launchctl bootout gui/$(id -u)/com.local.doorman.menu
```

A site's icon comes from the site itself, once a month. Doorman only asks sites that an app was just allowed to connect to, so it contacts nothing that you have blocked. It keeps an icon no longer than the log of connections.

## Settings

**Settings** in the window changes how things look. In the simple mode, the link is at the bottom.

- **Theme:** like the Mac, light or dark.
- **Speeds** in Mbit/s or in MB/s. 8 Mbit/s are 1 MB/s.
- **Data in the menu** of the current session, of today or of this month.
- **Old data:** when Doorman deletes old connections. See [below](#old-data).

```bash
doorman set theme dark
```

```bash
doorman set speeds MB/s
```

```bash
doorman set menu-data month
```

### Old data

Doorman keeps a log of your connections. You choose when the oldest go:

| Choice | What happens |
| --- | --- |
| By time | They go after 7 days, 30 days, 90 days or 1 year. A new Doorman starts with 30 days. The log never gets larger than 10 GB. |
| By size | The oldest go once the log is larger than 100 MB, 500 MB, 2 GB or 10 GB. Nothing stays longer than 1 year. |
| Never | Nothing goes, and neither does the data use of your apps, which stays for 12 months otherwise. The log then grows without end and can take a lot of disk space. |

**Settings** says how large the log is, and what goes next and when. A day before connections go for the first time, or when the log is 90% full, a notification says so. Click it to choose another limit, or to save the oldest connections as a file. It comes again only after you have chosen another limit. If you keep everything, one comes when the disk is almost full.

This is for the whole Mac, so a change needs your approval. That says which connections go at once.

Terminal takes any other time or size. More than 1 year or 10 GB counts alone, without the other limit.

```bash
doorman keep-log
```

```bash
doorman keep-log 60 days
```

```bash
doorman keep-log 5 GB
```

```bash
doorman keep-log forever
```

An update from version 0.7.2 or older leaves the limits as they are, 30 days and 100 MB, until you choose again. If you go back to one of these versions, it deletes what is older or larger at once, so save it as a file first.

### Save and load

Under **Settings**, **Save to a file…** saves your rules, profiles with their schedules, networks and limits, blocklists, streaming sites, the apps for an AI, and settings. The log of connections and the data use aren't in the file. It shows which apps and sites you use, so keep it private.

**Load from a file…** brings all of it back, also on another Mac. It takes the place of what is there now. Doorman first shows what changes, and then macOS asks for your approval. A wrong or damaged file changes nothing, and Doorman says what is wrong with it.

Before Doorman loads a file or resets something, it saves what was there. The latest five are below the buttons, and **Go back…** loads one of them.

```bash
doorman export ~/Documents/Doorman.txt
```

```bash
doorman import ~/Documents/Doorman.txt
```

- In Terminal, the answer says how to go back. What was there before is in `/etc/doorman.saved`.
- A rule for an app works on another Mac if the app is in the same place there. If there is no app, Doorman says so.
- If the file has a shorter limit for the log, that deletes older connections. They don't come back with the state from before.
- A newer Doorman loads files from older ones. If a file is from a newer one, update Doorman first.

This needs version 0.7.6 or later.

### Reset

At the end of **Settings**, you can go back to how Doorman was on the first day. macOS asks you before anything is deleted. Doorman saves what was there before, so you can [go back](#save-and-load). Only the history is gone for good.

| What | What happens |
| --- | --- |
| Settings | The theme, the speeds, the data in the menu, and how much of the log stays are as at first. |
| Rules | All rules, profiles, limits and lists are gone. Every app can connect then. |
| History | The log of connections and the data use are empty. Data limits start again. |
| Everything | All of this, as if Doorman were new |

```bash
doorman reset history
```

## About

**About** in the window says which version you have, and when Doorman was installed and updated. It leads to this guide, to what is new, and to [a report](#report-a-problem). In the simple mode, the link is at the bottom.

```bash
doorman about
```

### Report a problem

Choose **About → Report a problem**, and say what went wrong. Doorman shows you the whole report first. You send it yourself, in one of two ways:

- **On GitHub,** with an account there. Everyone can read it, and you can follow the answer.
- **By mail,** without an account. Only the people behind Doorman read it. It opens as a draft in your mail app.

Doorman never sends anything by itself. The report has your words, the versions of Doorman and macOS, your kind of Mac, when you installed and updated Doorman, whether it is on, and the latest errors of its firewall. If you choose an app, it also has that app's 20 latest connections, with the sites. It leaves out your user name in paths, your Mac's own addresses, the names of your networks, and names and passwords for proxies.

The mail address isn't in Doorman. It reads it [from GitHub](https://github.com/senavirathne/Doorman/blob/main/report-address.txt), and only when you choose the mail.

```bash
doorman report "My chat app can't connect after my Mac wakes up."
```

```bash
doorman report "My chat app can't connect after my Mac wakes up." for /Applications/WhatsApp.app to github
```

An AI can prepare the report for you, too. It shows you all of it before you send it.

This needs version 0.7.5 or later.

## Profiles

Open Doorman from its menu or the Applications folder to add a profile or to change one. There are three kinds:

| Kind | What may connect | Good for |
| --- | --- | --- |
| Block list | Every app, except the ones you switch off | Every day |
| Allow list | No app, except the ones you switch on | Mobile data and hotspots |
| Ask | Doorman asks you about each new app | Finding out what your apps do |

- Apps appear in the list when they connect, and you can add others. Open an app's sites to switch single ones.
- Another profile, or a changed one, applies at once. It also ends open connections that it blocks.
- A new allow list already has the parts of macOS that check certificates and sign in to networks such as a hotel's.
- A new profile is for **any internet connection**, or for one of them: the one that your Mac has now, or one that another profile has. Doorman then switches to the profile there. You can add more networks on the profile's page, under **Automatic use**.
- A profile can be used **by itself**: at the times in the [schedule](#schedule), and on chosen networks, such as a hotel's. Then Doorman goes back to what was in use before. It recognizes a network by its router. A network belongs to one profile, so if another one gets it, Doorman says which one had it before.
- **All rules** shows how often each rule was used in the last 30 days, so that you can remove those you no longer need.
- An allow list is for calls and games too. If you use a VPN, put its app on the list. Parts of macOS make some calls for other apps, such as FaceTime's. If one of them is blocked, the menu shows it under **Parts of macOS**.
- When an allow list keeps an app from connecting, a notification says so, once a day for each app. Click it to put the app on the list. The first time, macOS asks whether Doorman may show notifications.
- When Doorman asks, you can allow or block an app always for this host, always for every address, for an hour, until it quits, until the Mac restarts, or only this time. An answer that lasts needs your approval. Without an answer, the connection is blocked after a minute.

The same works [in Terminal](#terminal-and-ai):

```bash
doorman add-profile Travel allow-list
```

```bash
doorman profile Travel
```

```bash
doorman add-network Travel "Hotel Zur Post"
```

### Schedule

**Schedule** in the window lists when Doorman uses a profile by itself. **Off** can have times too, so one profile is enough. Each can have as many as you like:

- **Every week,** such as Work from Monday to Friday, 9:00 to 17:00. A time can go past midnight. For a whole day, choose 00:00 for both in the window, or write `00:00-24:00` in Terminal.
- **On a date,** such as Travel from 24 December 18:00 to 27 December 8:00. It goes from the list when it is over.

A notification says when a time begins and ends, because other apps may connect then. The menu shows until when it lasts.

- When a time is over, what was in use before is back. If you choose something else in between, a profile or Off, that stays until the next time begins or ends.
- To use Doorman only at set times, choose **Off**, and give your profile its times. Then it is on at these times, and off otherwise.
- If two times overlap, a date comes before the days of the week. Otherwise, the one that began later counts, as with a break at work.
- A time comes before a network.
- In the simple mode, **Schedule…** is next to the profile.

```bash
doorman schedule Work mon-fri 09:00-17:00
```

```bash
doorman schedule Travel 2026-12-24 18:00 to 2026-12-27 08:00
```

```bash
doorman schedule off sat-sun 00:00-24:00
```

```bash
doorman schedule
```

```bash
doorman unschedule Work mon-fri 09:00-17:00
```

Times for Off need version 0.7.5 or later. Before you go back to a version older than 0.7.3, remove the times on a date. Older versions can't read them.

## Data use

The menu shows how much data your apps have used today. **Data use** in the advanced window has each app's share and its speed right now. Click an app to see which sites and hosts it has used the data for. The busiest are orange. **This month** and **12 months** show a chart: point at a column for its amount, and click it for the apps of that day or month.

**Current session** counts from the moment your Mac connects to a network, such as when you plug in a dongle, until it disconnects. Sleep can disconnect it, too. The numbers stay until the next session begins, or until you click **Reset** to count from now on. It also starts again when Doorman does, such as after an update.

The numbers in Terminal, for each app and for each host:

```bash
doorman data
```

```bash
doorman data hosts
```

**These use a lot** names the sites that have used the most, apart from streaming sites. **Limit…** leads to a [limit for large downloads](#large-downloads) from there.

This counts downloads and uploads together. [Connections](#connections) has the same numbers, with ↓ and ↑ apart. A connection that is open at midnight counts for both days. It leaves out:

- your own network, such as a printer or a NAS
- DNS look-ups, which are small
- the few percent that each network adds for sending data in packets

Calls and games count too. An app has one line for them, **Calls, games etc.**, because they have no site. The list of connections only has those that Doorman had to stop.

The sums are in `/var/db/doorman`, in a file for each day of the last year. Those for each host stay only as long as the [log](#connections).

### Data limits

A limit counts from the moment you set it, so it comes on top of what you have already used:

- **1 GB for 24 h** is like a package of mobile data. When the time is over, the limit ends by itself, and Doorman tells you what you used. The end can also be a time, such as `until 18:00` or `until midnight`.
- **500 MB a day** or **5 GB a month** begins again each day or month. It can end as well: `500 MB a day for 7 days`.
- **For one site,** such as YouTube, a limit stops only this site, with all its pages. You can paste any of its web addresses. Everything below `example.com` counts, and for 46 sites that Doorman knows, their other domains do too, such as those that YouTube's videos come from.
- **For one app**, such as Dropbox, it stops only this app. Under **Data use**, open the app and click **Limit its data…**. An app and a site together also work, such as YouTube in one browser.

Without an app or a site, a limit is for everything.

Doorman warns you at four fifths. At the limit, apps can't connect to the internet any more, only to your own network. Calls and games stop too. A limit belongs to a profile, and what you use under another profile doesn't count.

```bash
doorman limit Travel 1 GB for 24 h
```

```bash
doorman limit Travel YouTube 500 MB a day
```

```bash
doorman limit Travel /Applications/Dropbox.app 1 GB a day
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
- **These use a lot of data too** has other sites that send videos and aren't on the list yet. One click adds them.
- **Another site:** play a video there, and look under **Connections** for the host with the most data. You can paste a whole web address.
- **Reset to Doorman's own list** undoes all your changes. Otherwise they stay when a new version of Doorman knows more addresses. They are in `/etc/doorman.streaming-sites`.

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

### If you add the same site or app twice

| You add | What happens |
| --- | --- |
| the same setting again, such as another speed | The new one takes the place of the old one. A data limit counts from now on again. |
| a speed and a data limit | Both apply: it's slower, and stops at the limit. |
| a block on top | Only the block counts. Once you allow it again, its speed and its data limit still apply. |
| settings for a site in one app, and for the same site in every app | In that app, only its own settings count. |
| settings for an app, and for a site | The site's rule decides whether the app may connect to it. Of two speeds, the lower one counts. |
| data limits for an app, for a site and for everything | All of them count. Each one stops what it is for. |

`example.com`, `www.example.com` and `https://www.example.com/page` are the same site in the window. If you want different settings for the same site, such as at home and with mobile data, use a [profile](#profiles) for each.

## Large downloads

Doorman can stop a large file, such as a long video in a chat, while messages and pictures still arrive. On a profile's page, under **Large downloads**, choose the size, the app and the time: "over 20 MB, in WhatsApp, then blocked for 30 min".

- **Doorman only notices the size while the file arrives,** because HTTPS hides it before. So up to 20 MB are used by then.
- **Only this site is blocked,** and only for this app. You get a notification.
- **You want the file after all?** Allow the site in the menu for an hour, and start the download again.
- Your own network can be as fast as it likes.

In Terminal, you can choose any size. It is a speed for some seconds: 1.34 Mbit/s over 120 seconds are 20 MB. A download that is slower than that goes on:

```bash
doorman pause /Applications/WhatsApp.app "*" above 1.34 Mbit/s over 120 s for 30 min
```

If you name sites instead of `"*"`, such as `"media*.example.net"`, they are measured and blocked together. This ends it:

```bash
doorman pause /Applications/WhatsApp.app "*" never
```

## Calls

You can stop the calls of an app while its messages go on. Open the app in the menu, and switch off **Calls, games etc.** This line is there once the app has made a call. The command works before that, too:

```bash
doorman block /Applications/WhatsApp.app calls
```

```bash
doorman block /Applications/WhatsApp.app calls until 17:00
```

- **A call that is going on** loses its sound and picture within about two seconds. The app can go on showing it for a while.
- **The app still rings,** because the invitation comes with the messages. If you answer, you can hear each other for a second at most, and after a while the app ends the call.
- **Everything else goes on:** messages, photos and voice messages.
- **How Doorman tells them apart:** calls use UDP, and messages use TCP. If nothing gets through with UDP, WhatsApp [tries the same servers with TCP](https://github.com/KaiserV2/RTC_relay_server_infra). So Doorman remembers the servers of an app's calls, and stops that too. It also knows how most calls begin.
- **What it can't tell apart goes through,** so that no message gets lost. Some apps, such as web browsers, can move a call to a connection that looks like any other. If a call goes on, block the whole app or site, and [tell us](https://github.com/senavirathne/Doorman/issues).
- **Games, VPNs and the like** use UDP too. So you can only do this for one app at a time, and a game stops completely.

This needs version 0.7.3 or later.

## Connections

**Connections** in the advanced window shows where your apps connect to: today, in the last 7 or 30 days, or on any other days that [Doorman keeps](#old-data). Only these days are loaded, so a large log doesn't slow the page down. It works like Finder:

- **View** it as icons, as a list, in columns or on a map. ⌘1 to ⌘4 switch between them. As icons and in columns, an app or a site opens like a folder.
- **Show** only what was allowed, or only what was blocked.
- **Group by** app, site, country, date, or allowed and blocked. A click opens a group.
- **Sort** the list with a click on the title of a column, and with another click the other way round.
- **Search** for an app or a site with ⌘F.
- **Reset** shows everything again, in the usual order.
- **Filters** can hide web browsers, hide what you exported before, show one line for each app and site, or show only what was faster than a speed.

| Column | What it says |
| --- | --- |
| Where to | The name of the site, and below it its IP address. A site can have many, and the columns view has them all. |
| Times | How often the app connected |
| Duration | For how long the connections were open |
| Data | ↓ downloaded and ↑ uploaded |
| Max speed | The highest speed in the time that you have chosen, over all connections of the app to that site. Doorman measures it each second. Below it is the speed right now. Older versions only recorded the average. Lines with nothing else say "on average". |
| Last | When it was used last |

Click **Limit…** in a line to stop [large downloads](#large-downloads) from there.

Then export what is left:

- **Copy for an AI** puts the list on the clipboard, with a question about unusual connections. If it shows only what was blocked, the question is whether that was right. The AI can answer with a [block list](#your-own-lists).
- **Save as a file…** makes a table for a spreadsheet, or to attach to a chat.

The countries come from public records about an address. For large services such as Google's, it can be the company's country rather than the server's.

In Terminal, here for the last 7 days:

```bash
doorman log 7 --by-domain --no-blocked --new
```

A single day, or from one day to another:

```bash
doorman log 2026-12-24
```

```bash
doorman log 2026-12-01 to 2026-12-10 --group-by app
```

Which site used the most data, and what was blocked:

```bash
doorman log --group-by site --sort data
```

```bash
doorman log --only-blocked
```

- HTTPS encrypts everything but the host, so there are full web addresses only for plain HTTP. What follows a question mark is left out, because it can hold passwords.
- The log says which sites you visit, so look through it before you share it.
- It stays in `/var/db/doorman/connections` for 30 days, or [as long as you choose](#old-data). Only an administrator can read it.

### Signatures

macOS can tell who has made a program from its signature. The columns view and the export show the result for each connection:

| What it says | What that means |
| --- | --- |
| A name, such as Apple or a developer | Apple confirms who has made the program. |
| Ad hoc signature · publisher unverified | The program is complete, but it doesn't say who has made it. That is usual for tools that people build themselves. |
| Certificate not from Apple · publisher unverified | Somebody has signed it, and Apple doesn't confirm who. |
| No signature · publisher unknown | The program has none. |
| Invalid signature · macOS error | The program isn't what somebody has signed, or Apple has taken the certificate back. Install the app again from its maker. |
| Signature not checked | macOS couldn't finish the check, such as because the program had quit. That says nothing about the program. The next connection checks it again. |
| Legacy result · reason unavailable | Version 0.7.2 and older had one word for all of these. |

A check that failed never takes the place of an earlier answer. The columns view has the time of both. The numbers of the errors are [Apple's](https://developer.apple.com/documentation/security/code-signing-services-result-codes).

### Search with patterns

With the filter **Search with patterns**, the search takes a [regular expression](https://docs.rs/regex-lite/latest/regex_lite/#syntax), whatever the case. A `!` in front means everything else:

| What you want | Pattern |
| --- | --- |
| Hosts that begin with ads or track | `^(ads\|track)` |
| One app and one site | `Edge.*facebook` |
| Everything but two companies | `!google\|apple` |

Each column of the list then has a field of its own. With several, all have to match:

| Column | Pattern | What you see |
| --- | --- | --- |
| Program | `^Microsoft` | Apps whose name begins with Microsoft |
| Country | `^Germany$` | Only connections to Germany |
| Data | `GB$` | A gigabyte or more |
| Last | `^(22\|23\|0[0-5]):` | From 22:00 until 6:00 |

## Blocklists

**Blocklists** in the window has a ready-made list for each purpose: ads, trackers and malware, phishing and scams, gambling, adult sites, social networks, piracy, and fake news. Doorman blocks what is on a list for every app and in every profile.

Each ready-made list comes from several public lists. Click **5 of 7 lists** to see them, and switch on those that you want. **Reset to Doorman's own choice** goes back to the usual ones. Doorman counts a host once, however many of them have it. For each address, it says whether somebody still looks after it:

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

The rule with the most specific destination wins, then the one with the most specific app. Between equals, `block` wins. A site counts as less specific than a host or a domain. A `*` stands for any characters, such as in `/Applications/Adobe*`, `ads*.example.com` or `203.0.113.*`. You can edit the file, or use the command. Both apply at once. The file needs an app's real path. Safari and Homebrew's programs have links in the usual places, and only the command follows those. If there is no app at the path yet, the command says so, and the rule waits for it.

```bash
doorman block "/Applications/Google Chrome.app" site:facebook.com
```

You can also paste a web address. Doorman can't tell pages apart, so the rule is for the whole host, and the command says which one that is. A name with other letters than a to z, such as `münchen.de`, needs its other form: `xn--mnchen-3ya.de`.

A rule for an app stays with its developer. If the program at that place has another [signature](#signatures), Doorman asks before the rule applies, because another program may have taken the app's place. It can't tell for programs that never had a verified publisher, such as most of Homebrew's.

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

Whatever the window can do or show, the command `doorman` can too. This shows what you need most, and `doorman help all` shows everything:

```bash
doorman help
```

**An AI can do all of this for you.** You say what you want, such as "block ads in my apps" or "why does this app connect all the time?", and [approve](#your-approval) what it prepares:

- **In a chat:** open **Terminal and AI** in the window, and click **Copy the instructions**. Paste them into the chat, and say what you want. Then paste the answer into Terminal.
- **An AI that uses Terminal by itself:** tell it to read `doorman help all`.
- **Claude Code:** with a skill, Claude knows Doorman by itself. Download [SKILL.md](../Resources/SKILL.md), and paste this into Terminal:

```bash
mkdir -p ~/.claude/skills/doorman && mv ~/Downloads/SKILL.md ~/.claude/skills/doorman/
```

Several changes in one command need only one approval:

```bash
doorman do "add-profile Travel ask" "limit Travel 500 MB a day" "profile Travel"
```

### Questions for an AI

An AI can also explain what Doorman has seen. Under **Terminal and AI** are ready questions, such as what was blocked and whether that was right, what uses your data, and which companies your apps talk to. The AI gives advice, and changes nothing.

- **Copy** is for an AI that can use Terminal. It reads your data itself.
- **Copy with my data** is for all others. It says which sites you visited, so read it first.

```bash
doorman prompts
```

```bash
doorman prompt blocked --with-data | pbcopy
```

### What an AI may change without your approval

Some requests should just work, such as "stop WhatsApp when it downloads something large". So under **Terminal and AI** you can switch on the apps that an AI may restrict without asking you. At first there are none.

- For these apps, an AI may block connections, slow them down, or stop large downloads.
- It can never allow anything, make anything faster, or replace what you have set. All of that still needs your approval, and so does every change to other apps.
- Doorman tells you about each change. **What an AI has changed** lists them all, with the program that did it. You can take back a single one, or all at once.

The firewall checks this, not the AI. But Doorman can't tell an AI from any other program that runs under your name. So leave out what protects you, such as a virus scanner.

```bash
doorman add-ai-app /Applications/WhatsApp.app
```

An AI, or you, can then use this at once:

```bash
doorman pause /Applications/WhatsApp.app "*" above 1.34 Mbit/s over 120 s for 30 min
```

This takes back what the latest command has changed:

```bash
doorman undo
```

Everything that you can click has a command:

| In the window or the menu | In Terminal |
| --- | --- |
| What happens now, what waits for an answer, and what keeps trying | `doorman status` |
| Allow or block, always or for a while | `doorman allow`, `doorman block`, `doorman remove` |
| Data use | `doorman data`, `doorman data hosts`, `doorman data 30`, `doorman new-session` |
| Connections, with their groups and filters | `doorman log 7 --group-by app --no-browsers` |
| Copy for an AI | `doorman log --for-ai` |
| Map | `doorman log --by-country` |
| Blocklists, and your own lists | `doorman blocklists`, `doorman add-blocklist Gambling`, `doorman update-blocklists`, `doorman check-blocklist`, `doorman import-blocklist` |
| Profiles, their kind, limits, times and networks | `doorman profiles`, `doorman kind`, `doorman limit`, `doorman schedule`, `doorman unschedule`, `doorman add-network` |
| Off, and Quit | `doorman off`, `doorman on`, `doorman quit`, `doorman start` |
| Streaming sites | `doorman slow streaming to 1.1 Mbit/s`, `doorman streaming-sites`, `doorman add-streaming-site` |
| Speed limits | `doorman slow "*" example.com to 1.1 Mbit/s`, or `doorman slow /Applications/Dropbox.app to 2 Mbit/s` |
| Apps for an AI, and what it has changed | `doorman ai-apps`, `doorman add-ai-app`, `doorman ai-changes`, `doorman undo` |
| Settings, and the pin | `doorman set speeds MB/s`, `doorman set pin on` |
| Questions for an AI | `doorman prompts`, `doorman prompt blocked` |
| Save and load | `doorman export <file>`, `doorman import <file>` |
| Reset | `doorman reset settings`, `doorman reset rules`, `doorman reset history`, `doorman reset everything` |
| Large downloads | `doorman pause "*" "*" above 1.34 Mbit/s over 120 s for 1 h` |
| All rules, and how often they were used | `doorman rules --uses` |

An alert closes by itself when a command answers it. Two questions need someone at the screen: your approval, and whether an app may keep its rules although it has another signature now.

## How it works

1. macOS has a packet filter, `pf`. Doorman has it send each new outgoing TCP connection to Doorman first.
2. The kernel's socket table says which app made the connection, and where to.
3. The app's first bytes name the host it wants, in TLS and in HTTP. Doorman can't read encrypted content. If an app says nothing for a second, Doorman already connects it, because in some protocols the server speaks first, such as with mail. As soon as the app names a host, the rules decide again, before any of its data leaves your Mac.
4. The rules decide, or you do. Doorman then connects to the server and passes the data along, or it resets the connection. When the rules change, it resets the open connections that are now blocked.
5. If the server doesn't answer within 0.4 seconds, Doorman also tries the host's other addresses, such as an IPv6 address when only IPv6 works on your network. The rules apply to each of them, and it stays on the network that the app uses, such as your VPN. If nothing answers within 20 seconds, it resets the connection.

## Limits

- **Calls and games.** Most of them use UDP, which doesn't pass through Doorman. It counts their data, and stops them when it blocks their app, [its calls](#calls) or the address, also between two devices in your own network. That takes up to two seconds. It can't slow them down, and doesn't ask about them. DNS look-ups always pass, because every app needs them, and so do messages to all devices in your network, such as a search for printers. QUIC (UDP on port 443) is refused, so that apps use TCP instead.
- **Very fast downloads.** On a line with more than a gigabit, the Intel Macs that test Doorman get about 80 % of the speed that they have without it, and those with Apple silicon more than 90 %. A line with less than half a gigabit shouldn't notice it. The ping stays the same, also for games and calls.
- **Every address seems to answer.** macOS tells an app that it is connected as soon as its connection has come to Doorman, before Doorman has reached the server. So a tool that only tests whether a port is open finds every port open, and `curl -4` can succeed over IPv6. The [log](#connections) has the address that answered. An app that doesn't name its host, such as SSH, stays at its address.
- **An app can lie about the host.** If you don't trust an app, block it for every address.
- **Programs without a verified publisher can be replaced.** Doorman knows an app by its path, and only notices another program there if Apple has confirmed who made the app.
- **Connections from before Doorman started,** such as those that an app opens during an update of Doorman, go past it until they end. If you block the app or the address, Doorman ends them too, within two seconds. But their data doesn't count, and Doorman can't tell which site they are for, so a rule for a site or a blocklist doesn't apply. If you quit and open the app again, all of its connections pass Doorman.
- **Not filtered:** devices nearby over link-local IPv6, and virtual machines and other devices that share this Mac's internet connection.
- **Other programs can switch the packet filter off,** such as some VPN apps. Doorman checks every five seconds and takes over again. What connects in between isn't filtered.
- **What gets past your approval:** a program that already runs as root can change everything on your Mac, and so Doorman too. "Only this time" in an alert isn't asked, so a program that you let control your Mac, in System Settings under Accessibility, could click it. And a network can pretend to have the router of another one, so don't rely on a profile for a network to protect you.
- **Every program of an administrator can read the log,** and so which sites you visit.
- **iCloud Private Relay** doesn't work while Doorman runs. [macOS turns it off](https://support.apple.com/en-us/102022) when an app adds rules to the packet filter.

## Turn off

There are two ways, depending on whether you want the door to stay.

**Off** is in every list of profiles: at the top of the menu, at the top of the simple window, and below the profiles in the advanced window. Without a profile, Doorman does nothing. No app is blocked, slowed down or asked about, data limits and blocklists don't apply, and connections don't even pass Doorman. So it counts no data either.

- It stays off, also after your Mac restarts, until you choose a profile. If a profile has times in the [schedule](#schedule) or a network of its own, that turns Doorman on as well.
- To have it off at set times, such as every weekend, use the [schedule](#schedule).
- The door in the menu bar is dim meanwhile.
- What connects while Doorman is off goes past it until that connection ends, also once Doorman is on again. It then only ends [what you block](#limits).

```bash
doorman off
```

This goes back to the profile from before:

```bash
doorman on
```

**Quit…** at the bottom of the menu closes Doorman completely, with its firewall and the door. This needs your approval too, because afterwards nothing shows that your Mac is without it. Doorman is back when your Mac restarts. To have it back earlier, open it from the Applications folder, and choose **Start Doorman…**.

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
