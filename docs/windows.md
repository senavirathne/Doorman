# Doorman for Windows: the feasibility trial

This is step 1 of the Windows version, from December 2026. It compares two ways to build Doorman for Windows 11 on Intel/AMD and ARM, and measures them. The code is in [`trial`](../trial), next to the app, which hasn't changed.

## Result

**Doorman is feasible on Windows. I recommend to use both ways together: Windows' own filter for apps, and Wintun for sites.**

- **Windows' own filter** (Windows Filtering Platform, WFP) blocks apps in the kernel. It can't tell sites apart, and can't limit downloads.
- **Wintun**, a virtual network adapter, brings every connection to Doorman. Sites, speed limits, questions and the log need that. It costs about 0.1 ms.

All targets are met, on Intel/AMD and ARM. Two things are open: Doorman needs a signature, and some tests need real PCs. Both are described below.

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
| VPNs | no conflict | work, but need care, see below |
| Driver | none | Wintun, by the makers of WireGuard |
| Speed | no measurable difference | see the measurements |

## Measurements

A test network with a line of a fixed speed and delay, in turns with and without Doorman. The numbers show what Doorman changes: the median of seven complete rounds, and the worst one in brackets.

| | Target | Intel/AMD, 100 Mbit/s | Intel/AMD, 1 Gbit/s | ARM, 100 Mbit/s | ARM, 1 Gbit/s |
|---|---|---|---|---|---|
| Download | less than 5 % slower | +0.1 % (−1.1) | 0.0 % (−0.1) | +0.3 % (−0.2) | 0.0 % (−0.1) |
| Upload | less than 5 % slower | +0.8 % (−0.9) | not slower¹ (−0.3) | −0.2 % (−1.8) | −0.2 % (−0.2) |
| Latency, slowest 5 % | below +3 ms | +0.1 ms (0.2) | +0.1 ms (0.2) | +0.1 ms (0.1) | +0.1 ms (0.1) |
| Latency on a full line, slowest 5 % | below +10 ms | +0.4 ms (0.9) | +1.1 ms (4.3) | +0.9 ms (2.9) | +1.5 ms (9.0)² |
| Lost on a full line, without and with Doorman | no measurable difference | 0 and 0 of 11,200 | 1 and 1 of 16,800 | 0 and 1 of 11,200 | 0 and 1 of 16,800 |
| Processor, idle | below 1 % | 0.00 % (0.01) | 0.00 % (0.03) | 0.00 % (0.01) | 0.01 % (0.01) |
| Network back after a crash | within 5 s | 0.1 s at most | | 0.1 s at most | |
| *Also measured:* | | | | | |
| First answer on a new connection | | +1.0 ms (1.4) | +0.8 ms (1.1) | +1.2 ms (1.4) | +0.7 ms (1.1) |
| The same, slowest 5 % | | +2.9 ms (8.2) | +6.4 ms (12.2) | +3.9 ms (5.7) | +2.2 ms (3.0) |
| Processor during the measurements | | 1.3 % (2.1) | 7.9 % (11.0) | 1.9 % (2.2) | 11.2 % (11.4) |
| Time of one core for a gigabyte | | 8 s (12) | 4 s (6) | 12 s (13) | 5 s (6) |
| Wake-ups each second, idle | | 0.8 (2.0) | 1.1 (1.8) | 2.4 (3.2) | 2.4 (3.8) |
| Memory at most | | 31 MB | 31 MB | 33 MB | 33 MB |

¹ In most rounds, the test network itself was slower without Doorman.\
² The full line of the test network already varies between 26 and 58 ms without Doorman.

**What a battery feels:** an hour of HD video, about 3 GB, needs 12 to 36 seconds of one core. Without traffic, Doorman does next to nothing.

**A long line** (100 Mbit/s, 120 ms there and back) shows the same for speed and latency. When it was completely full, single packets got lost: 29 of 32,000 without Doorman, and 42 with it. This difference can be chance.

These are GitHub's virtual machines with four processor cores. The processor numbers are shares of all four.

## What was tried

Everything here passed on Windows Server 2025 (Intel/AMD) and Windows 11 25H2 (ARM), or on Windows 11 26H2 (Intel/AMD) where it says so.

**Apps and sites.** curl, PowerShell, Git, Node, Python and Edge loaded real sites through Doorman, together with all other traffic of the PC. Over all runs, these were about 3,800 connections. Doorman knew the app of each one. It knew the site of all but 82: Edge had encrypted 79 of the names, and closed 3 connections without sending anything. A file of 8 MB arrived unchanged. In the test network, blocking and limiting worked over IPv4 and IPv6, also for one of several sites at the same address.

**Encrypted connections.** Doorman reads the name of a site from the first bytes, as on the Mac. That also works if the browser asks for addresses in secret (DoH). QUIC gets refused by the same code as on the Mac, and Edge uses TCP instead. Without the refusal, QUIC passes Doorman too. Only an encrypted name (ECH) stays unknown.

**Crashes.** In 102 crashes, the network was back after 0.03 to 0.1 seconds, and Doorman after another 1.1 to 1.3 seconds, because Windows starts the service again. In strict mode, nothing got out until Doorman was back, also after twelve crashes at random moments. Installations that were cut off midway left nothing behind.

**Rules for drivers.** Windows 11 has a policy of Microsoft on its disk that no longer lets old drivers in. Windows switches it on by itself after a while. I switched it on by hand, in Windows 11 26H2 with Secure Boot: Wintun loaded, also after a new installation, and Windows noted nothing against it. Where I forbade Wintun, Windows refused it, so the test itself works.

**Networks, sleep and power.** GitHub's own Windows machines can't restart, sleep or change their network. So I installed Windows 11 26H2 in a virtual machine. Its Wi-Fi is a second network card.

| What happens | Sites answer after | Without Doorman |
|---|---|---|
| The cable is pulled, Wi-Fi goes on | 0.1 s | 0.1 s |
| The cable is back | 0.1 s | 0.1 s |
| Both are gone, then the cable is back | 0.3 s | 0.3 s |
| Another place with another network | 4 s | 6 s |
| Doorman crashes | 0.1 s, with Doorman again after 2 s | |
| Hibernation | 2 s after waking up | |
| Power failure | Doorman runs before the desktop is there | |

Over all of this, ping and tracert worked, devices at home stayed reachable, others reached a server on the PC, and blocked sites stayed blocked. Strict mode kept the network closed after a crash, after a restart without Doorman, and after a power failure. One command opens it again.

**VPNs.** I tried each of these in Windows 11 26H2, in three orders: Doorman gets installed while the VPN is on, the VPN connects while Doorman runs, and Doorman starts again while the VPN is on. Sites answered through the VPN, and nothing went past it. Mullvad is the app of a commercial VPN. It also takes a server of one's own, so I needed no account.

| | From "Connect" until sites answer | Without Doorman |
|---|---|---|
| WireGuard with its kill switch | @A | @a |
| WireGuard without a kill switch | @B | @b |
| Mullvad, with its kill switch | @C | @c |
| OpenVPN | @D | @d |
| OpenVPN that blocks other DNS servers | @E | @e |
| Windows' own VPN (IKEv2, with certificates) | @F | @f |
| WireGuard, only for the network of a company | @G | @g |

**A kill switch that was there first** also blocks what apps send to Doorman. This happens if Doorman gets installed after such a VPN. Then Doorman steps aside within a second: apps use the VPN without it, blocked apps stay blocked, and Doorman says why. Sites can't be blocked in that time. In strict mode, nothing gets out instead. From the next start of Windows on, Doorman comes first, and all of it works together with the VPN. The kill switch still applies to everything that leaves the PC, also to Doorman.

## What this means for the design

**Packets**

- **The adapter carries packets of 1,500 bytes.** With the largest possible packets, uploads on Intel/AMD became 72 % slower.
- **Doorman holds the first packet of a connection until it knows the app.** The app waits for the answer in the meantime, so it can't be gone. A question to the person fits into the same place.
- **Doorman waits when the adapter is full**, up to 10 ms. On an overloaded PC, it lost a few hundred packets before.
- **Connections to servers are opened on a thread that waits.** tokio's own way sometimes lost a tick of Windows' clock, up to 25 ms.
- **Nothing that can wait may run where connections wait.** At first, Doorman wrote its log there. Windows sometimes needed up to 0.8 s for a single line, and a web page with 50 new connections took 0.1 to 0.6 s longer. Now a thread of its own writes the log.
- **One look at Windows' list of connections has to do for all new ones.** Windows doesn't tell about a single connection. With thousands of them, each look takes 1 to 3 ms.
- **An encrypted name (ECH) is an unknown site.** Doorman only sees a stand-in, such as `cloudflare-ech.com`. A rule can be for unknown sites.

**Networks**

- **The network at home stays as it is.** Printers and other devices don't pass the adapter. WFP still blocks apps there. The filters follow to another place.
- **An adapter counts from the moment when its address is ready.** Windows shows its routes before that.
- **Doorman's adapter gets the DNS servers that Windows prefers.** Those of a company's VPN know the company's names, for example. After a change of network, Windows still asks the old servers for a moment. Doorman then asks a new one instead.
- **A VPN's own packets go around Doorman.** Otherwise, they would go into the VPN again. Programs give a VPN's server a route of its own over the router, and Doorman leaves such routes alone. WireGuard makes none, so Doorman makes it. For that, it has to know the programs of VPNs.
- **Doorman's own connections only have a permission that others can overrule.** So a VPN's kill switch also applies to Doorman.

**Filters and crashes**

- **Doorman's group of filters has to come first, and stays.** Windows gives the highest weight only once. WireGuard gives it back when it disconnects, but the service of Mullvad keeps it all the time. So Doorman's service starts early, together with Windows' own firewall, and takes that place before anything else.
- **Windows blocks UDP without telling the program.** A VPN then waits for 5 seconds until it tries again. So Doorman lets the programs of VPNs through from the start.
- **Others keep the last word.** Doorman permits the way to its adapter, but doesn't force it. So the rules of Windows' own firewall still count, such as a blocked app. Only while a kill switch is on, Doorman has to force it. In that time, such rules don't count for apps that go through Doorman.
- **Normal mode:** all filters, routes and the adapter belong to the process. Windows removes them when it ends, whatever the reason.
- **Strict mode** adds filters that stay, also after a restart. Doorman exchanges them in one step. At first, a crash in the middle left the network open.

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

**My suggestion:** a private beta without a signature, for a few people who know about the warning. Then ask SignPath. If it says no, take Certum.

## What stays as a limit

- **An encrypted name (ECH)** hides the site. Doorman then shows an unknown site.
- **After installing Doorman next to a VPN whose service keeps the first place,** sites can't be blocked while that VPN is on, until Windows starts again.
- **While a kill switch is on,** rules of Windows' own firewall for an app don't count if this app goes through Doorman. Doorman could take these rules over.
- **WireGuard's first connection to a new server** takes 5 seconds longer. After that, Doorman knows the server.
- **Doorman has to know the programs of VPNs.** The final version needs a list, and a question for others.

## Not tried

- **Memory Integrity:** with it, Windows doesn't start in the virtual machine, even without Doorman. Wintun has Microsoft's signature for tested drivers, and [the test for Memory Integrity](https://learn.microsoft.com/windows-hardware/test/hlk/testref/driver-compatibility-with-device-guard) is part of that. A real PC has to confirm it.
- **Real laptops:** what Doorman costs a battery, Wi-Fi cards and standby.
- **Other commercial VPNs, and those of a real company:** they need accounts. Most use one of the kinds above.
- **Windows' own encrypted DNS:** Doorman's adapter has to take over this setting. A browser's own works.
- **A large update of Windows** while Doorman is installed.
- **Other security programs** next to Doorman.
- **Programs in a virtual machine or in WSL:** Windows doesn't say which program has such a connection.
- **Fingerprint and face:** only for step 4.

## How to repeat this

Each push to the branch `windows` that changes the trial starts these tests on GitHub:

- [`windows-trial.yml`](../.github/workflows/windows-trial.yml) runs on Windows Server 2025 (Intel/AMD) and Windows 11 (ARM): `test.ps1` (apps, sites, limits), `filter.ps1` (WFP alone), `crash.ps1`, `policy.ps1` (rules for drivers), `internet.ps1` (real apps and sites) and `measure.ps1`.
- [`windows-11.yml`](../.github/workflows/windows-11.yml) installs the evaluation version of Windows 11 in a virtual machine: networks, power, VPNs and Microsoft's policy for drivers.
