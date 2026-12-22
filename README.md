<div align="center">

<img src="App/icon.svg" width="120" alt="">

# Doorman

### See who your Mac talks to. Decide who gets through.

Free, for Intel Macs. Built for macOS 13 and later, tested on macOS 15.

<a href="https://github.com/senavirathne/Doorman/releases/latest/download/Doorman.tar.gz"><img src="docs/images/download.svg" height="48" alt="Download Doorman"></a>

<sub>One file, 4 MB. Then [two more steps](#get-it-in-a-minute).</sub>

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

Click the door in your menu bar, and there are your apps, with the data they used today and their speed right now. Switch one off, and its connections end at once. Or open it and block a single site: for an hour, until the app quits, or for good.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/menu-dark.png">
    <img src="docs/images/menu-light.png" width="600" alt="The menu below a door in the Mac's menu bar. Each app has an icon, the data it used today and a switch. A web browser is open and shows three sites, one of them blocked. A weather app is switched off.">
  </picture>
</p>

### You see who talks to whom

Which app, to which site, in which country, how often, and how much it sent. For the odd ones, you also see who signed the app and what started it.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/connections-dark.png">
    <img src="docs/images/connections-light.png" width="700" alt="A list of connections. A weather app that nobody has signed tried to reach a tracker 23 times, and was blocked.">
  </picture>
</p>

### Ads and trackers stop in every app

An ad blocker in your browser ends at its window. Doorman works for the whole Mac, so it also covers your mail, your games and that free weather app. It takes one switch, and the list updates itself.

### Mobile data lasts longer

| An hour of video | Up to |
| --- | --- |
| At 5 Mbit/s, for about 1080p | 2.3 GB |
| **With Doorman's limit of 1.1 Mbit/s, for about 480p** | **0.5 GB** |

You set the limit once, and streaming sites pick the smaller video by themselves. For a journey, make a profile: only the apps you need, and 500 MB a day.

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

macOS shows you every change and asks for your password. An AI can prepare a change. Only you can approve it.

## Trying it is safe

- **No app is blocked on the first day.** Every app may connect until you switch it off.
- **What Doorman sees stays on your Mac.** There is no account, and it reports nothing to anyone.
- **Nothing to approve in System Settings,** and no kernel extension.
- **If something stops working,** you see what was blocked, and by which list. One switch brings it back.
- **[One command](docs/guide.md#remove) removes it.**

## Get it in a minute

1. [Download **Doorman.tar.gz**](https://github.com/senavirathne/Doorman/releases/latest/download/Doorman.tar.gz).
2. Double-click the file to unpack it.
3. Paste this into Terminal, and enter your password:

```bash
bash ~/Downloads/Doorman/install.sh
```

A door appears in your menu bar. That's all.

## Your first day

1. **Now, switch on one list.** Open Doorman from the Applications folder, and choose **Blocklists → Ads, trackers and malware**. Then use your Mac as always.
2. **Tonight, look at the map.** Choose **Connections → Map**. Is there a country that surprises you?
3. **Tomorrow, see what was blocked.** It's under **Connections**. Until today, all of that got through.
4. **Then ask about the rest.** Choose **Copy for an AI**, and paste it into a chat.

## Fair questions

**What can't it do?**<br>
It filters TCP, which carries websites, mail and downloads. Most calls, games and DNS pass by it. iCloud Private Relay doesn't work while it runs. All of its limits are [in the guide](docs/guide.md#limits).

**Can I trust it?**<br>
You don't have to: the code is all here. Before you can download a version, it is installed on a real Intel Mac and has to pass more than 150 checks, from blocking a site to removing itself. That Mac has macOS 15. On macOS 13 and 14, Doorman is still untested.

<div align="center">

### Somebody should be at the door.

<a href="https://github.com/senavirathne/Doorman/releases/latest/download/Doorman.tar.gz"><img src="docs/images/download.svg" height="48" alt="Download Doorman"></a>

<sub>One file, 4 MB. Then [two more steps](#get-it-in-a-minute).</sub>

[Guide](docs/guide.md) · [How it works](docs/guide.md#how-it-works) · [Build it yourself](docs/guide.md#development)

<sub>The pictures show example data. Doorman has the [MIT license](LICENSE). The licenses of the libraries in it come with the download.</sub>

</div>
