# Doorman for Windows

This is the state of the Windows version at the end of December 2026. It isn't finished, and there is nothing to download yet.

| Step | | State |
|---|---|---|
| 1, 1.5 | A trial: can Doorman work on Windows 11, on Intel/AMD and ARM, and which way is best? | done: [the result](#the-trial) |
| 2 | The firewall, with the rules and commands of the Mac version | done, as far as machines without a screen can show it |
| 3 | The interface: menu, window, alerts, approvals, and a visible state of the protection | next |
| 4 | A signed installer, and tests on real laptops | |
| 5 | A private beta | |
| 6 | A release | |

Two more files have the details of the trial: [what was tried, and what it means for the design](windows-details.md), and [how fast it is](windows-speed.md).

## The firewall

`doorman run` works on Windows now, in a terminal and as a service. It has the same rules engine as on a Mac: the code is shared, and its 714 tests also pass on Windows. Almost forty more use real programs, sites and services on Windows Server 2025 (Intel/AMD) and Windows 11 (ARM).

| Feature of the Mac version | On Windows | Tested there with real programs |
|---|---|---|
| Rules for apps, sites, addresses, ports and patterns, also until a time, until the app quits or until a restart | works | yes, but a restart only in parts |
| Block calls and games, or only the calls of an app | works, and nothing gets out before | yes |
| Rules for devices in the own network, such as a direct call to a phone in the same Wi-Fi | works | yes, with an address that nobody has |
| Profiles, by hand, at set times and on chosen networks | works | by hand and on a network |
| Data use, and data limits for a profile, an app or a site | works | an app |
| Speed limits, and pauses for large downloads | works | speed limits |
| Blocklists, public ones and your own | works | a public one with thousands of hosts |
| Proxies: SOCKS5, HTTP, HTTPS and VLESS | works | HTTPS, and VLESS with TCP and WebSocket |
| The log, with sites, countries, scripts and the maker of each app | works, and it also names the services of Windows | yes |
| Privacy report, warnings, and why something was blocked | works | shared tests |
| Off and on, without cutting off open downloads | works | yes |
| A site that doesn't answer over IPv6, or at one address | works | yes |
| Save, load and reset the setup, prompts for an AI, reports of problems | works | shared tests |
| VPNs, sleep, changes of network, crashes | works | with the trial, which has the same engine: [the result](windows-details.md) |
| Ask about each app, approve changes, menu, window, notifications | step 3 | |
| What an AI may change without approval | step 3 | |
| Install, update, remove, start with Windows | step 4 | |

**Until step 3,** a change needs a terminal that runs as administrator. Where Doorman would have to ask, such as with an app that no rule is about in an "ask" profile, it blocks.

**What is different from a Mac:**

- **Apps that show a page of Edge** (WebView2), such as WhatsApp, share one program for it. Doorman counts that for the app that has opened the page.
- **Virtual machines, containers and WSL** have no program in Windows. Doorman calls their connections `winnat.sys`, the part of Windows that passes them on. So a rule is for all of them together. The tests load a page from a container and from WSL.
- **A connection that Windows knows as metered stays metered,** so Windows Update and other apps still hold back. I checked that on Windows 11.
- **Connections to devices in the own network** go past Doorman. Windows' own filter enforces the rules there, and Doorman logs only what it blocks.
- **A call that has to stop** gets no more packets, and neither does a new one, but Windows doesn't tell the app. It notices that nobody answers.
- **"Until restart" means "Restart".** After "Shut down", Windows usually wakes up from a saved state (fast startup), so for a rule, the PC hasn't restarted.
- **A server for others on the internet over UDP,** such as for a game, gets its answers sent from another port. TCP isn't affected.

## Conditions for a release

Nobody else gets Doorman for Windows before all of this is true. A test that misses one of them fails.

| | Condition | Now |
|---|---|---|
| Rules of Windows' own firewall that Doorman weakens | none | met |
| When Doorman can't filter sites | it says so, and still blocks apps | it does, also by address and port, but it only says so in its log. The interface has to show it |
| Download and upload | less than 5 % slower | met: 4.6 % at most, and 0.3 % on average, see [Speed](#speed) |
| Latency, slowest 5 % | below +2 ms | met |
| Latency on a full line or with a busy processor, slowest 5 % | below +10 ms | met: +6.4 ms at most, without two machines where uploads were much faster. Until 30 December, some measurements with 1,000 Mbit/s missed it |
| Lost packets | no difference that chance can't explain | met in each measurement, but hardly in all 20 together: 16 of 100,000 instead of 9 |
| Processor, idle | below 0.5 % | met: 0.3 % at most |
| Battery while browsing, on a real laptop | below 3 % more | not measured |
| Network back after a crash | within 2 s | met: 0.2 s at most, or 1.1 s with thousands of rules in Windows' own firewall |
| Apps and sites that Doorman takes for others | none in the tests | met: [none in 5,952 comparisons](windows-details.md#apps-and-sites) |
| Installer and programs | signed, so that nobody has to switch off a protection of Windows | not yet |
| Real laptops | Intel, AMD and Snapdragon, with Secure Boot, Memory Integrity, Wi-Fi, standby, VPNs and an update of Windows | not yet |

## The trial

**Doorman is feasible on Windows. It uses two ways together: Windows' own filter for apps, and Wintun for sites.**

- **Windows' own filter** (Windows Filtering Platform, WFP) blocks apps in the kernel. It can't tell sites apart, and can't limit downloads.
- **Wintun**, a virtual network adapter, brings every connection to Doorman. Sites, speed limits, questions and the log need that. It costs 0.1 to 0.4 ms of latency, and 1 to 2 ms for a new connection.

**What step 1.5 has changed:**

- **Doorman no longer weakens Windows' own firewall.** Before, some of its rules didn't count while a VPN had its kill switch on. The tests also showed a second case: rules that are only for private networks. Now each app gets to exactly the same places with Doorman as without it. [More about this](#windows-own-firewall-and-other-filters)
- **A crash can no longer block Windows' filter.** At the wrong moment, a crash in strict mode could stop all programs from changing a filter, for up to an hour. That included Windows' own firewall.
- **The tests measure more:** uploads, both directions at once, calls, a busy processor, many rules, and which apps and sites are right, wrong or unknown. A test that misses a condition fails now.

## The two ways

| | WFP alone | WFP with Wintun |
|---|---|---|
| Block an app, over IPv4 and IPv6 | yes, open connections end within 70 ms | the same |
| Know the app of a connection | yes, but the report comes up to 1.2 s late | at once, also for each of 300 programs that quit right after sending |
| Know the site | only for apps that ask Windows for addresses. Edge doesn't | yes, from the first bytes |
| Block a site | only its address. That also blocks other sites there | yes. Other sites at the address stay reachable |
| Limit downloads | no | yes: 4.0 Mbit/s with a limit of 4 |
| Limit uploads | yes, with Windows' own network policies | yes |
| Ask before an app connects | no, only after it has failed | possible: the app waits for the answer to its first packet |
| Changes of network | nothing to do | Doorman has to follow each one |
| VPNs | no conflict | work, but [need care](windows-details.md#vpns) |
| Driver | none | Wintun, by the makers of WireGuard |
| Speed | no measurable difference | [a small difference](#speed) |

## Windows' own firewall, and other filters

An app that Windows' own firewall blocks has to stay blocked, whatever Doorman does. The same goes for the kill switch of a VPN and for other firewalls that use WFP.

**How it works.** For Windows, everything that goes to Doorman leaves through Doorman's adapter. That is a network of its own, and a public one. So rules for private networks, for Wi-Fi or for the adapter of a VPN would get the wrong answer. Doorman reads the filters of all others, and answers for the adapter that would be used without it. Then it makes one list of them for its own adapter, and Windows enforces that. Doorman follows each change.

**If Doorman can't be exact,** such as with another program that has code of its own in the filter, then the others keep the last word. If they block the way to Doorman, it only blocks apps, and says why. In strict mode, nothing gets out instead.

**What the tests compare,** on Windows Server (Intel/AMD) and Windows 11 (ARM), for 18 apps with different rules and three addresses each, without Doorman and with it. Six of them make calls (UDP):

| Situation | Same result as without Doorman |
|---|---|
| Private network, public network | yes |
| Windows blocks everything that no rule allows | yes |
| The kill switch of a VPN that is on, or off | yes |
| A kill switch, and Windows blocks everything that no rule allows | yes |
| Another firewall that only lets chosen apps through | yes |
| Apps from the Microsoft Store, with and without permission for the internet | yes |

A new rule counts after 0.02 to 0.3 seconds. On Windows 11 (Intel/AMD), I checked it in 20 situations with VPNs. An app that Windows' own firewall blocks got nowhere in any of them.

**With three thousand rules and a list of 20,000 blocked addresses,** a change still counts after 0.5 seconds. Rules that only differ in the app become one in Doorman's list. When Doorman ends, apps get out again after 0.1 seconds, and after a crash, 1.1 seconds at most.

**Two things that Microsoft doesn't document:**

- **A permit for good only works if no other group of filters has permitted the connection before.** The documentation says otherwise. That is why Doorman needs one list, and can't copy the groups one by one.
- **A program that ends while it holds the filter's lock can block it for up to an hour.** Windows cleans up the program's sessions one after another. If one of them waits for the lock and the next one holds it, Windows waits for itself. In strict mode, 8 to 24 crashes were enough for that. Now Doorman never holds the lock. In 2,492 crashes on six machines, it didn't happen again.

## Speed

**A download from the internet is as fast as without Doorman.** This is the first gigabyte of a large file on GitHub's machines, and the middle value of twelve downloads (six for the last column):

| | Without Doorman | With it | Before 30 December |
|---|--:|--:|--:|
| Intel/AMD, Windows Server | 2.9 Gbit/s | 3.0 Gbit/s | 0.7 Gbit/s |
| ARM, Windows 11 | 4.0 Gbit/s | 4.2 Gbit/s | 1.6 Gbit/s |
| Work for the processor, in seconds of one core | 1.3 to 1.6 | 4.7 to 5.7 | 13 to 23 |

Until then, data went from Doorman to the apps in packets of 1,500 bytes, as on the internet. Now it is up to 9,000. Even larger ones make nothing faster, and save only about a tenth more work.

**All conditions are measured over a simulated line,** where everything is always the same: the internet, the servers, the apps and Doorman are on one computer. The numbers are the differences that Doorman makes, in 20 measurements of eight rounds with 300 and 1,000 Mbit/s. Latency means that 95 % of the answers come faster.

| | Target | On average | In single measurements |
|---|---|---|---|
| Download | above −5 % | −0.3 % | −0.5 to −0.1 % |
| Upload | above −5 % | +2.8 % | −0.6 to +22.6 % |
| Download while an upload fills the line | above −5 % | +1.1 % | −4.6 to +8.5 % |
| Upload while a download fills the line | above −5 % | −0.2 % | −1.0 to +1.5 % |
| Latency of a game | below +2 ms | +0.1 ms | +0.1 to +0.2 ms |
| The same while other programs use the whole processor | below +10 ms | +0.1 ms | +0.1 to +0.2 ms |
| The same while a download fills the line | below +10 ms | +1.4 ms | −0.6 to +6.4 ms |
| The same while an upload fills the line | below +10 ms | +0.5 ms | −2.3 to +3.5 ms, without two that are explained below |
| The same while both fill the line | below +10 ms | −1.4 ms | −3.1 to +0.9 ms |
| Latency of a video call while both fill the line | below +10 ms | −0.5 ms | −2.1 to +0.7 ms |
| Lost packets on a full line | no difference that chance can't explain | 16 of 100,000, and 9 without Doorman | each one can be chance |
| Processor, idle | below 0.5 % | 0.1 % | 0.0 to 0.3 % |
| First answer of a new connection | | +1.6 ms | +1.0 to +2.5 ms |
| A page with 50 connections | | +31 ms | +15 to +41 ms |
| Memory | | | 60 MB at most |

**On two machines, uploads were 17 and 23 % faster with Doorman.** So they filled the line more, and a game had to wait 15 and 28 ms longer. Such answers can't be compared, and don't count.

**Doorman may lose a few packets more** when the line is full. In each of these measurements, that can be chance. In all 20 together, it hardly is. And in one measurement of the trial, it was 22 of 32,000 instead of 4, which is just above the limit.

**How two directions share a full line is different each time,** also without Doorman. So a single measurement can miss a condition by chance. The test only fails if chance does the same in less than 1 % of all cases.

**What these numbers don't tell:** what Doorman costs a battery, and how fast it is over Wi-Fi. That needs real laptops. The simulated line also hides some things. It hadn't shown how slow downloads from the internet were before, so there is a test for these now.

The trial was measured as well, over lines from 100 to 1,000 Mbit/s: [its report](windows-speed.md).

## Signing and licenses

**Wintun may be part of Doorman's installer.** The [license of its ready-made files](https://github.com/WireGuard/wintun/blob/master/prebuilt-binaries-license.txt) allows that for software that only uses its official functions. Doorman has to leave the file as it is. Nobody can build the driver themselves, because Windows only loads it with Microsoft's signature.

Doorman itself also needs a signature. Without one, Windows warns before it opens, and Smart App Control blocks apps that it doesn't know. People can switch that off, but not for a single app.

| | Cost | For Doorman |
|---|---|---|
| [SignPath](https://signpath.org/terms.html) | free | It only takes projects that have already released what it should sign, and Windows shows "SignPath Foundation". Its rules exclude proprietary parts, but allow unsigned files of other open-source projects. Wintun is both: open source as code, with a license of its own as a ready-made file. Only SignPath can decide. If it says no, the installer can fetch Wintun from its maker. |
| [Certum, for open source](https://certum.store/open-source-code-signing-on-simplysign.html) | about €49 a year | Only for persons, and for projects that earn no money. Windows shows "Open Source Developer" and the person's name. |
| [Azure Artifact Signing](https://learn.microsoft.com/windows/apps/package-and-deploy/code-signing-options) | $9.99 a month | For persons only in the USA and Canada. |
| Usual certificate (OV) | $150 to $300 a year | Everywhere. |

Don't expect any of them to stop SmartScreen's warning on the first day. That needs enough people who have installed the signed app.

**The way to a signature.** People outside the project only get signed versions. So the signature has to be there before the private beta:

1. **Ask SignPath now.** Only the owner of the project can do that, at [signpath.org/apply](https://signpath.org/apply). There are two questions for them: may Wintun be in the installer, and is a preview on GitHub enough as the release that they ask for? Such a preview would be for the application, not for testers.
2. **Prepare what they ask for:** sign-in with two factors at GitHub, and a page about signing in this repository. It has to say who may approve a version, what gets signed, and which data the program sends. The program also needs a way to remove it.
3. **If they say no, or if there is no answer when the installer is ready, take Certum.** It is a certificate for a person, who has to prove who they are.

In both cases, GitHub builds what gets signed, and a person approves each version.

## What stays as a limit

- **An encrypted name (ECH)** hides the site. Doorman then shows an unknown site.
- **While the PC shares its connection,** such as with Windows' mobile hotspot, Doorman can't filter sites. It steps aside: the internet goes on, blocked apps stay blocked, and it says why. The devices at the hotspot go past Doorman in any case. [There is a way to solve this later.](windows-details.md#what-this-means-for-the-design)
- **An app that insists on one network card,** such as a torrent program with that setting, gets nowhere on the internet. It would go around Doorman.
- **After installing Doorman next to a VPN whose service keeps the first place,** sites can't be blocked while that VPN is on, until Windows starts again.
- **With several ways out at once,** such as a company's VPN next to the usual network, the stricter answer counts. An app that is only blocked in public networks is then blocked everywhere, if one of the two is public.
- **Code of another firewall in the filter** can't be copied. Doorman then steps aside if it blocks the way.
- **Windows Server** isn't what Doorman is for. It leaves data that an app doesn't read in the adapter for a while. If 50 connections get such data at once, the adapter is full, and all others wait for up to two seconds. Windows 11 doesn't do that, also not with 300 of them.
- **The first connection of WireGuard to a new server** takes about 3 seconds longer. After that, Doorman knows the server.
- **Mullvad needs longer at another place,** 7 seconds instead of 5, and once 16. IPv6 is ready there before IPv4. Then its app often starts too early, and waits for 4 seconds until it tries again.
- **Doorman has to know the programs of VPNs.** The final version needs a list, and a question for others. It also has to tell the server of a VPN from other servers that the same program asks, such as for updates. The trial can't do that yet.

## Not explained

**Once, a measurement never ended.** One of GitHub's machines (ARM) stopped answering while the firewall was measured, and GitHub keeps nothing of such a machine. It was 1 of more than 1,700 jobs. I tried to repeat it: Doorman started and stopped 1,058 times, and 14 machines measured it for half an hour each. Nothing got lost. On the way, I found and corrected two faults that could have held up all connections of a PC: hundreds of servers that never answer, and a part of Doorman that fails while its filters stay.

## Not tried

- **Memory Integrity:** with it, Windows doesn't start in the virtual machine, even without Doorman. Wintun has Microsoft's signature for tested drivers, and [the test for Memory Integrity](https://learn.microsoft.com/windows-hardware/test/hlk/testref/driver-compatibility-with-device-guard) is part of that. A real PC has to confirm it.
- **Real laptops:** what Doorman costs a battery, Wi-Fi cards and standby. That includes the speed over real Wi-Fi.
- **Other commercial VPNs, and those of a real company:** they need accounts. Most use one of the kinds that I tried.
- **Windows' own encrypted DNS:** Doorman's adapter has to take over this setting. A browser's own works.
- **A large update of Windows** while Doorman is installed.
- **Other security programs** next to Doorman.
- **WSL that mirrors the networks of the PC.** That is an option, and GitHub's machines don't have it. WSL as it comes works.
- **Fingerprint and face:** they come with the interface.
