<div align="center">

<img src="App/icon.svg" width="120" alt="">

# Doorman

### See who your Mac talks to. Decide who gets through.

Free, for Macs with Apple silicon and Intel. Built for macOS 13 and later, tested on macOS 15 and 26.

<a href="https://github.com/senavirathne/Doorman/releases/latest/download/Doorman.pkg"><img src="docs/images/download.svg" height="56" alt="Download Doorman for every Mac, with Apple silicon or Intel"></a>

<sub>For macOS 13 and later. Then [two more steps](#get-it-in-a-minute).</sub>

[Your first day](#your-first-day) · [Fair questions](#fair-questions) · [Guide](docs/guide.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/map-dark.png">
  <img src="docs/images/map-light.png" width="760" alt="A map of the world in Doorman's window. The stronger a country's color, the more connections the Mac's apps made to it.">
</picture>

</div>

Right now, apps on your Mac are probably talking to servers you've never heard of. macOS doesn't tell you. Its own firewall only checks what comes in.

**Doorman stands at the way out.** It shows you who wants to go where, and you decide who may.

## What changes for you

### Every app gets a switch

Click the door in your menu bar, and there are your apps, with the data they used. Switch one off, and its connections end at once. Or open it and see its sites, each with its data and a switch of its own.

**Something is eating your data?** Doorman names the site and its speed, right below the app.

**Messages yes, calls no?** Open the app in the menu, and switch off only its calls and games.

**Want to watch?** Pin the menu, and it stays on top while you work. A red dot blinks wherever an app keeps trying, although it's blocked.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/menu-dark.png">
    <img src="docs/images/menu-light.png" width="600" alt="The menu below a door in the Mac's menu bar. It says that 424 MB of 1 GB are used, and that the limit ends tomorrow. Each app has an icon, its data and a switch. A web browser is open and shows four sites with their data. One of them sends videos at 7 Mbit/s, which is marked in orange. Another one is off, because it is on a blocklist.">
  </picture>
</p>

### One page is enough

Doorman starts with what you need every day: your apps, and three ways to save data. Ads off, smaller videos, and a data limit that ends by itself.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/simple-dark.png">
    <img src="docs/images/simple-light.png" width="700" alt="Doorman's window in the simple mode. On the left are the apps with their data and switches. On the right are three rows: block ads and trackers, which is on, video quality, which is about 480p, and a data limit of 1 GB for 24 hours. A switch at the top leads to the advanced mode.">
  </picture>
</p>

**Want to know more?** One switch, and the same window has everything: each connection, a map, rules, times and networks. It takes you back, too.

### You see who talks to whom

Which app, to which site, in which country, for how long, how much and how fast. Look through them as you do through files: as icons, as a list or in columns, by app, site, country or day. For the odd ones, you also see who signed the app and what started it.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/connections-dark.png">
    <img src="docs/images/connections-light.png" width="700" alt="A list of connections. A weather app that nobody has signed tried to reach a tracker 23 times, and was blocked.">
  </picture>
</p>

### Ads and trackers stop in every app

An ad blocker in your browser ends at its window. Doorman works for the whole Mac, so it also covers your mail, your games and that free weather app. It takes one switch.

Behind it are five public lists. Doorman turns them into one, with about 745,000 hosts and no duplicates. For each list you see whether somebody still looks after it. Scams, gambling, adult sites and social networks have lists of their own.

### Mobile data lasts longer

| An hour of video | Up to |
| --- | --- |
| At 5 Mbit/s, for about 1080p | 2.3 GB |
| **With Doorman's limit of 1.1 Mbit/s, for about 480p** | **0.5 GB** |

You set the limit once, and streaming sites pick the smaller video by themselves. Doorman knows 18 of them, and you can add others.

**A limit works like a data package.** Say 1 GB for 24 hours, or 500 MB a day for a single app or site. It counts from now on, warns you before the end, and is gone by itself when the time is over.

**Large files stop, small ones arrive.** Say how large is too large, such as 20 MB. When an app downloads more, Doorman blocks that site for half an hour, or as long as you like.

**One app takes all the speed?** Give it a limit, and the rest is free for everything else.

**Plug in your dongle, and the count begins at zero.** For a journey, make a profile: only the apps you need, and 500 MB a day. A schedule can start and end it for you.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/data-dark.png">
    <img src="docs/images/data-light.png" width="700" alt="A chart with the data used on each day of a month, and how much each app used.">
  </picture>
</p>

### An AI does the tedious part

Nobody wants to look up 300 host names. Copy the log into any AI chat. It explains what stands out, and answers with a block list. Before you add that, Doorman shows what it would have blocked in the last 30 days.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/import-dark.png">
    <img src="docs/images/import-light.png" width="700" alt="A block list before it is added. Each line shows how many connections it would have blocked, and in which apps.">
  </picture>
</p>

Or say it to an AI that [works in your Terminal](docs/guide.md#terminal-and-ai):

> Block ads in my apps, but leave my music player alone.

**Or give it a little freedom.** Choose the apps that an AI may block or slow down on its own. It can never allow anything. Doorman tells you about each change, and one click takes it back.

### Nothing changes behind your back

Every switch, rule and limit needs your fingerprint or password, whoever asks for it: you, a program or an AI. macOS shows you in plain words what will change, and which program wants it. An AI can prepare a change. Only you can approve it.

## Trying it is safe

- **No app is blocked on the first day.** Every app may connect until you switch it off.
- **What Doorman sees stays on your Mac,** for as long as you choose. There is no account, and it reports nothing to anyone.
- **No kernel extension.** Doorman uses the packet filter that macOS already has.
- **If something stops working,** you see what was blocked, and by which list. One switch brings it back.
- **Off is one click away.** Choose **Off** in the list of profiles, and your Mac is as if Doorman weren't there. It can also be off at set times, such as at weekends, and turn itself on again.
- **You can always go back.** Save your whole setup to a file, and [load it again](docs/guide.md#save-and-load), also on another Mac. Before Doorman resets anything, it saves your setup by itself.
- **You can [remove it like any app](docs/guide.md#remove).** Drag it to the Trash, and it offers to remove the rest too.

## Get it in a minute

1. [Download Doorman.pkg](https://github.com/senavirathne/Doorman/releases/latest/download/Doorman.pkg), and open it. macOS stops it, because Doorman isn't registered with Apple, which costs money each year. Click **Done**.
2. Open **System Settings → Privacy & Security**, scroll down to Doorman.pkg, and click **Open Anyway**. macOS asks once more, and wants your password.
3. Click through the installer.

A door appears in your menu bar. That's all.

**Or paste one line into Terminal.** It does the same, and macOS has nothing to stop:

```bash
curl -Lo /tmp/Doorman.pkg https://github.com/senavirathne/Doorman/releases/latest/download/Doorman.pkg && sudo installer -pkg /tmp/Doorman.pkg -target /
```

## Your first day

1. **Now, turn off the ads.** Open Doorman from the Applications folder, and switch on **Block ads and trackers**. Then use your Mac as always.
2. **Tonight, look at the map.** Choose **Advanced**, then **Connections → Map**. Is there a country that surprises you?
3. **Tomorrow, see what was blocked.** It's under **Connections**. Until today, all of that got through.
4. **Then ask about the rest.** Choose **Copy for an AI**, and paste it into a chat.

## Fair questions

**What can't it do?**<br>
It counts calls and games, and stops them with their app, but it can't slow them down. iCloud Private Relay doesn't work while it runs. All of its limits are [in the guide](docs/guide.md#limits).

**Does it work with a VPN or a proxy?**<br>
With a VPN, your apps connect as usual, and Doorman still decides which of them may. The beta version can also send single apps, sites or countries [through a proxy](docs/guide.md#proxies).

**What if Doorman itself has a problem?**<br>
Choose **About → Report a problem**, and say what went wrong. You see the whole report first, and send it yourself, on GitHub or by mail.

**What comes next?**<br>
The [beta version](docs/guide.md#the-beta) already says why something was blocked, and warns you about sites that imitate well-known ones. It is for everyone who likes to try new things early.

**Can I trust it?**<br>
You don't have to: the code is all here. Each version is installed on real Macs with Apple silicon and Intel, on macOS 15 and 26. It has to pass more than 480 checks on each, from blocking a site to removing itself. On macOS 13, 14 and 27, Doorman is still untested.

<div align="center">

### Somebody should be at the door.

<a href="https://github.com/senavirathne/Doorman/releases/latest/download/Doorman.pkg"><img src="docs/images/download.svg" height="56" alt="Download Doorman for every Mac, with Apple silicon or Intel"></a>

<sub>For macOS 13 and later. Then [two more steps](#get-it-in-a-minute).</sub>

[Guide](docs/guide.md) · [How it works](docs/guide.md#how-it-works) · [Build it yourself](docs/guide.md#development)

<sub>The pictures show example data. Doorman has the [MIT license](LICENSE). The licenses of the libraries in it come with the download.</sub>

</div>
