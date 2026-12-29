# Doorman for Windows: the trial

This is the state of the Windows version at the end of December 2026. Step 1 was a trial: can Doorman work on Windows 11, on Intel/AMD and ARM, and which way is best? Step 1.5 was for the doubts that were left. Two more files have the details: [what was tried, and what it means for the design](windows-details.md), and [how fast Doorman is](windows-speed.md). The code is in [`trial`](../trial), next to the app.

## Result

**Doorman is feasible on Windows. I recommend to use two ways together: Windows' own filter for apps, and Wintun for sites.**

- **Windows' own filter** (Windows Filtering Platform, WFP) blocks apps in the kernel. It can't tell sites apart, and can't limit downloads.
- **Wintun**, a virtual network adapter, brings every connection to Doorman. Sites, speed limits, questions and the log need that. It costs about 0.1 ms of latency, and 1 to 2 ms for a new connection.

**What step 1.5 has changed:**

- **Doorman no longer weakens Windows' own firewall.** Before, some of its rules didn't count while a VPN had its kill switch on. The tests also showed a second case: rules that are only for private networks. Now each app gets to exactly the same places with Doorman as without it. [More about this](#windows-own-firewall-and-other-filters)
- **A crash can no longer block Windows' filter.** At the wrong moment, a crash in strict mode could stop all programs from changing a filter, for up to an hour. That included Windows' own firewall.
- **The tests measure more:** uploads, both directions at once, calls, a busy processor, many rules, and which apps and sites are right, wrong or unknown. A test that misses a condition fails now.

**What is still missing** before others get it: a signature, tests on real laptops, and a visible message when Doorman can't filter sites.

## Conditions for a release

Nobody else gets Doorman for Windows before all of this is true. A test that misses one of them fails.

| | Condition | Now |
|---|---|---|
| Rules of Windows' own firewall that Doorman weakens | none | met |
| When Doorman can't filter sites | it says so, and still blocks apps | it does, but only in its log. The interface has to show it |
| Download and upload | less than 5 % slower | met: 3.0 % at most, see [Speed](#speed) |
| Latency, slowest 5 % | below +2 ms | met |
| Latency on a full line or with a busy processor, slowest 5 % | below +10 ms | met: +2.1 ms at most |
| Lost packets | no difference that chance can't explain | met in each measurement. All of them together show [a small one](#what-stays-as-a-limit) |
| Processor, idle | below 0.5 % | met: 0.00 to 0.01 % |
| Battery while browsing, on a real laptop | below 3 % more | not measured |
| Network back after a crash | within 2 s | met: 0.2 s at most, or 1.1 s with thousands of rules in Windows' own firewall |
| Apps and sites that Doorman takes for others | none in the tests | met: [none in 5,952 comparisons](windows-details.md#apps-and-sites) |
| Installer and programs | signed, so that nobody has to switch off a protection of Windows | not yet |
| Real laptops | Intel, AMD and Snapdragon, with Secure Boot, Memory Integrity, Wi-Fi, standby, VPNs and an update of Windows | not yet |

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

[The whole report](windows-speed.md) comes out of the saved results, and nobody has written it by hand. This is the range over nine measurements, on Windows 11 and Windows Server, with lines from 100 to 1,000 Mbit/s:

| | Target | Difference with Doorman |
|---|---|---|
| Download, or upload | above −5 % | −2.3 to +0.8 % |
| Download and upload at once | above −5 % | −3.0 to +4.8 % |
| Latency of a game | below +2 ms | +0.02 to +0.2 ms, and +1.3 ms in the virtual machine |
| The same while other programs use the whole processor | below +10 ms | +0.03 to +0.3 ms |
| The same while a download, an upload or both fill the line | below +10 ms | −8.1 to +2.1 ms |
| A video call while both fill the line | below +10 ms | −3.9 to −0.4 ms |
| Lost packets on a full line | no difference that chance can't explain | 45 of 140,150 without Doorman, 66 with it |
| Processor, idle | below 0.5 % | 0.00 to 0.01 % |
| First answer of a new connection | | +1.0 to +2.1 ms, and +5.3 ms in the virtual machine |
| A page with 50 connections | | +9 to +26 ms, and +50 ms in the virtual machine |
| Memory | | 39 MB at most |

Latency means that 95 % of the answers come faster. The line is simulated on the same computer. So neither Wi-Fi nor a battery is in these numbers.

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
- **An app that says its site late** gets an unknown one after 5 seconds, so a rule for that site doesn't stop it. The shared firewall of step 2 has to check the name whenever it comes.
- **After installing Doorman next to a VPN whose service keeps the first place,** sites can't be blocked while that VPN is on, until Windows starts again.
- **With several ways out at once,** such as a company's VPN next to the usual network, the stricter answer counts. An app that is only blocked in public networks is then blocked everywhere, if one of the two is public.
- **Code of another firewall in the filter** can't be copied. Doorman then steps aside if it blocks the way.
- **Windows Server** isn't what Doorman is for. It leaves data that an app doesn't read in the adapter. With 300 such apps, the adapter is full, and packets get lost. Windows 11 doesn't do that, also not with 300 apps.
- **The first connection of WireGuard to a new server** takes about 3 seconds longer. After that, Doorman knows the server.
- **Mullvad needs longer at another place,** 7 seconds instead of 5, and once 16. IPv6 is ready there before IPv4. Then its app often starts too early, and waits for 4 seconds until it tries again.
- **Uploads that fill a line over a long distance** (120 ms there and back) cost other apps a few more small packets: 0.26 % with Doorman, 0.06 % without it. A single measurement can't tell that from chance, but 40 rounds can. Six other settings didn't change it.
- **If a site doesn't answer over IPv6** although the network has it, the trial doesn't try IPv4 for the app. The Mac version does, and this code is shared.
- **Doorman has to know the programs of VPNs.** The final version needs a list, and a question for others. It also has to tell the server of a VPN from other servers that the same program asks, such as for updates. The trial can't do that yet.

## Not tried

- **Memory Integrity:** with it, Windows doesn't start in the virtual machine, even without Doorman. Wintun has Microsoft's signature for tested drivers, and [the test for Memory Integrity](https://learn.microsoft.com/windows-hardware/test/hlk/testref/driver-compatibility-with-device-guard) is part of that. A real PC has to confirm it.
- **Real laptops:** what Doorman costs a battery, Wi-Fi cards and standby. That includes the speed over real Wi-Fi.
- **Other commercial VPNs, and those of a real company:** they need accounts. Most use one of the kinds that I tried.
- **Windows' own encrypted DNS:** Doorman's adapter has to take over this setting. A browser's own works.
- **A large update of Windows** while Doorman is installed.
- **Other security programs** next to Doorman.
- **Programs in a virtual machine or in WSL:** Windows doesn't say which program has such a connection.
- **Fingerprint and face:** they come with the interface.
