# Doorman for Windows: what was tried, and what it means

[The report](windows.md) has the result and the conditions for a release. This file is for those who want to check it, or who build on it.

Everything here has passed on Windows Server 2025 (Intel/AMD) and Windows 11 25H2 (ARM), or on Windows 11 26H2 (Intel/AMD) where it says so.

## Apps and sites

Knowing something isn't enough, it has to be right. So the tests compare what Doorman says with somebody who knows it:

| On both machines together | Right | Wrong | Unknown | Who knows it |
|---|--:|--:|--:|---|
| Apps of 2,400 connections, 12 apps at once | 2,400 | 0 | 0 | the names of the sites, which say who asks |
| Sites of the same connections, over HTTP and HTTPS, many at the same address | 2,400 | 0 | 0 | the same |
| Apps of 600 programs that send something and quit at once | 600 | 0 | 0 | the test |
| Apps of 240 calls (UDP) | 240 | 0 | 0 | the apps, which say their ports |
| Apps of 208 connections to real sites | 208 | 0 | 0 | Windows' own events |
| Sites of 104 connections of Edge | 101 | 0 | 3 | Edge's own log |

The three unknown sites have encrypted names (ECH), so that is the right answer. curl, PowerShell, Git, Node, Python and Edge loaded real sites through Doorman, together with all other traffic of the PC. A file of 8 MB arrived unchanged. Blocking and limiting worked over IPv4 and IPv6, also for one of several sites at the same address.

## Many rules

The rules and block lists are the same code as on the Mac. On Windows, a decision with a million blocked hosts takes at most 2 µs in 99 % of the cases, and with 5,000 rules 73 µs. Reading the million hosts takes 0.6 to 0.9 seconds.

## Encrypted connections

Doorman reads the name of a site from the first bytes, as on the Mac. That also works if the browser asks for addresses in secret (DoH). QUIC gets refused by the same code as on the Mac, and Edge uses TCP instead. Without the refusal, QUIC passes Doorman too. Only an encrypted name (ECH) stays unknown.

## Crashes

In 198 crashes, the network was back after 0.03 to 0.1 seconds, and Doorman after another 1.1 to 1.5 seconds, because Windows starts the service again. In strict mode, nothing got out until Doorman was back, also after thirty crashes at random moments. Installations that were cut off midway left nothing behind.

## Rules for drivers

Windows 11 has a policy of Microsoft on its disk that no longer lets old drivers in. Windows switches it on by itself after a while. I switched it on by hand, in Windows 11 26H2 with Secure Boot: Wintun loaded, also after a new installation, and Windows noted nothing against it. Where I forbade Wintun, Windows refused it, so the test itself works.

## Networks, sleep and power

GitHub's own Windows machines can't restart, sleep or change their network. So I installed Windows 11 26H2 in a virtual machine. Its Wi-Fi is a second network card.

| What happens | With Doorman, sites answer after | Without Doorman |
|---|---|---|
| The cable is pulled, Wi-Fi goes on | 0.2 s | 2.3 s |
| The cable is back | 0.2 s | 0.2 s |
| Both are gone, then the cable is back | 0.3 s | 0.3 s |
| Another place with another network | 4.7 s | 5.8 s |
| Doorman crashes | 0.2 s, with Doorman again after 1.6 s | |
| Hibernation, after waking up | 0.4 to 0.9 s | 0.2 to 1.1 s |
| Power failure | Doorman runs before the desktop is there | |
| Start of Windows, until the desktop | 7.6 s | 7.3 s |

These are the middle values of the last runs. For hibernation, they are all of twenty. Over all of this, ping and tracert worked, devices at home stayed reachable, others reached a server on the PC, and blocked sites stayed blocked. Strict mode kept the network closed after a crash, after a restart without Doorman, and after a power failure. One command opens it again.

## VPNs

I tried each of these in Windows 11 26H2, with a server 40 ms away, in three orders: Doorman gets installed while the VPN is on, the VPN connects while Doorman runs, and Doorman starts again while the VPN is on. Sites answered through the VPN, and nothing went past it. That also worked for apps that can choose between IPv4 and IPv6 while the VPN only has one of them. Mullvad is the app of a commercial VPN. It also takes a server of one's own, so I needed no account.

| From "Connect" until sites answer | With Doorman | Without Doorman |
|---|---|---|
| WireGuard with its kill switch | 3.2 s, the first time 5.9 s | 2.6 s |
| WireGuard without a kill switch | 1.0 s | 0.9 s |
| Mullvad, with its kill switch | 2.6 s | 2.5 s |
| OpenVPN | 4.2 s | 4.1 s |
| OpenVPN that blocks other DNS servers | 6.1 s | 5.6 s |
| Windows' own VPN (IKEv2, with certificates) | 1.2 s | 1.4 s |
| WireGuard, only for the network of a company | 1.3 s | 1.0 s |
| *At another place, while the VPN is on:* | | |
| WireGuard with its kill switch | 4.1 s | 4.6 s |
| Mullvad | 7.2 s (6.9 to 15.7) | 4.6 s (4.5 to 6.8) |

These are the middle values of the last five runs. If Doorman gets installed or starts again while a VPN is on, sites answer after less than a second. The same is true when the VPN ends.

**A kill switch that was there first** also blocks what apps send to Doorman. This happens if Doorman gets installed after such a VPN. Then Doorman steps aside within a second: apps use the VPN without it, blocked apps stay blocked, and Doorman says why. Sites can't be blocked in that time. In strict mode, nothing gets out instead. From the next start of Windows on, Doorman comes first, and all of it works together with the VPN. The kill switch still applies to everything that leaves the PC, also to Doorman.

## What this means for the design

**Packets**

- **No connection gets a number that means something else.** Doorman gives each connection a port of its own, and began with 1. In the test network, which does the same, Windows 11 reset the 21st large download. Port 21 belongs to FTP, so something in Windows looks into such connections. On Windows Server, where the network inspection of Microsoft Defender is off, it didn't happen. Now the ports begin at 10,000.
- **Windows chooses the size of its buffers.** A fixed one of 1 MB made a single upload over a fast line less than half as fast.
- **A packet between an app and Doorman can have 9,000 bytes,** and not only 1,500 as on the internet. It never leaves the PC, and fewer packets are less work. During an upload at 1,000 Mbit/s, Doorman added 26 % (ARM) and 37 % (Intel/AMD) of the processor before, and now 8 %. For a download, it was 62 and 50 %, and is 56 and 41 % now. That is less of a gain because the test network hands over each small packet by itself, which real network cards don't. With the largest packets that are possible, the first version of the trial lost 72 % of the speed of uploads.
- **A large packet over UDP comes to Doorman in one piece,** such as the first one of some internet phones. With 1,500 bytes, Windows split it before, and Doorman can't read the parts. Above 8,972 bytes, that is still so.
- **Doorman holds the first packet of a connection until it knows the app.** The app waits for the answer in the meantime, so it can't be gone. A question to the person fits into the same place.
- **Doorman waits when the adapter is full**, up to 10 ms. On an overloaded PC, it lost a few hundred packets before.
- **Connections to servers are opened on a thread that waits, but only 256 at once.** tokio's own way sometimes lost a tick of Windows' clock, up to 25 ms. But there are only 512 threads, and some servers never answer. A torrent program tries hundreds of those at its start. In a test with 700 of them, all other apps had to wait for 19 seconds. Now all that are too many take tokio's way.
- **Nothing that can wait may run where connections wait.** At first, Doorman wrote its log there. Windows sometimes needed up to 0.8 s for a single line, and a web page with 50 new connections took 0.1 to 0.6 s longer. Now a thread of its own writes the log.
- **One look at Windows' list of connections has to do for all new ones.** Windows doesn't tell about a single connection. With thousands of them, each look takes 1 to 5 ms.
- **A call asks the rules before its first packet leaves.** Doorman gets each packet over UDP in its hands, so nothing has to get out first, as it does on a Mac.
- **An app that sends one packet over UDP and quits at once** is gone before Doorman can look who it was. Windows' filter knows it in any case. So the rules for programs, addresses and ports are there too, for all calls and the like.
- **No message about a refused packet reaches an app.** Windows drops all ten kinds that I tried, also without its own firewall. A call that has to stop just gets no more packets, and neither does a new one. Over TCP, an app hears it at once.
- **An encrypted name (ECH) is an unknown site.** Doorman only sees a stand-in, such as `cloudflare-ech.com`. A rule can be for unknown sites.

**Networks**

- **The network at home stays as it is.** Printers and other devices don't pass the adapter. WFP still blocks apps there. The filters follow to another place.
- **First the way to Doorman, then the end of all others.** The other way round, new connections failed for a tenth of a second when Doorman started or went on. Now a test that connects all the time doesn't notice either. When Doorman steps back, it is the reverse.
- **Connections from before Doorman's start go on past it,** until they end or a rule stops them. So an update doesn't cut off a download.
- **An adapter counts from the moment when its address is ready.** Windows shows its routes before that.
- **While a network card passes on what other devices send, only the routes count.** Windows turns that on for a mobile hotspot, and some instructions for VPN servers do it too. A program can choose the card for its connection, but Windows ignores that then. So Doorman's own connections came back to it, and no page loaded any more. I tried seven ways around it, and none works. So Doorman steps aside until that ends. Windows doesn't always tell when it begins, so Doorman also notices when one of its own connections comes back: then it steps aside at once, whatever the reason is. Connections that are open go on, also when it comes back. The other way round does work: Windows 11 can give each program routes of its own ([connection policies](https://learn.microsoft.com/windows/win32/api/fwpmu/nf-fwpmu-fwpmconnectionpolicyadd0)). They could lead all other programs to Doorman, while the usual routes stay as they are. That would be a larger change.
- **A metered connection stays one.** Windows still tells apps about the real network card, not about Doorman's adapter.
- **Doorman's adapter gets the DNS servers that Windows prefers.** Those of a company's VPN know the company's names, for example. After a change of network, Windows still asks the old servers for a moment. Doorman then asks a new one instead.
- **A VPN's own packets go around Doorman.** Otherwise, they would go into the VPN again. Programs give a VPN's server a route of its own over the router, and Doorman leaves such routes alone. WireGuard makes none, so Doorman makes it. For that, it has to know the programs of VPNs.
- **Doorman's own connections only have a permission that others can overrule.** So a VPN's kill switch also applies to Doorman.
- **Windows' own VPN makes Windows ignore the other ways to the internet,** but they stay in the list. Doorman has to ignore them too. Else it accepts connections over IPv6 that can't go anywhere, and apps don't try IPv4.

**Filters and crashes**

- **Doorman's group of filters has to come first, and stays.** Windows gives the highest weight only once. WireGuard gives it back when it disconnects, but the service of Mullvad keeps it all the time. So Doorman's service starts early, together with Windows' own firewall, and takes that place before anything else.
- **Windows blocks UDP without telling the program.** A VPN then waits for 5 seconds until it tries again. So Doorman lets the programs of VPNs through from the start.
- **Others decide as if Doorman weren't there.** See [the report](windows.md#windows-own-firewall-and-other-filters). That also covers a VPN without IPv6: its kill switch blocks IPv6, so apps notice at once that they need IPv4.
- **Doorman's rules have a group of filters of their own.** Within one group, an "allow" ends the search. In the same group as the copies, it would keep Windows from asking what others say about the connection.
- **Windows' filter also sees what a container does.** It has a network of its own, but shares the kernel. While Doorman runs, it may use its network, and so its connections come to Doorman a step later. Those of WSL and virtual machines come by themselves.
- **Doorman never holds the lock of the filter.** New filters come after the ones before, and only decide once those are gone, all in one step.
- **One rule for all apps that have the same one.** A firewall that only lets chosen apps out has a rule for each of them. With a thousand, Windows needed up to 2.7 s to change Doorman's copies, and up to 18 s to remove them.
- **When Doorman ends, it steps aside first,** and cleans up after that.
- **If a part fails that everything depends on, Doorman ends at once.** The same goes for its adapter: somebody can switch that off in Windows' settings. Otherwise the filters would stay, and nobody would get anywhere. Without the program, Windows takes them away. Windows also remembers that the adapter is off, so the next start takes 16 seconds longer.
- **On a PC that blocks everything that no rule allows, Doorman needs a rule for itself.** The installer has to make it.
- **Normal mode:** all filters, routes and the adapter belong to the process. Windows removes them when it ends, whatever the reason.
- **Strict mode** adds filters that stay, also after a restart. The old ones only go once the new ones are there, so a crash in the middle leaves nothing open.

## How to repeat this

Each push to the branch `windows` that changes the trial starts these tests on GitHub:

- [`windows-trial.yml`](../.github/workflows/windows-trial.yml) runs on Windows Server 2025 (Intel/AMD) and Windows 11 (ARM): `test.ps1` (apps, sites, limits), `filter.ps1` (WFP alone), `firewall.ps1` (the rules of others), `identify.ps1` (right, wrong or unknown), `pause.ps1` (apps and servers that stop reading), `crash.ps1`, `policy.ps1` (rules for drivers), `internet.ps1` (real apps and sites) and `measure.ps1`. One report comes out of all measurements, and fails if a target is missed.
- [`windows.yml`](../.github/workflows/windows.yml) runs the tests of the code that Windows shares with the Mac, those of the firewall with real programs and sites ([`tests/windows.rs`](../tests/windows.rs)), and the measurements of the trial with the firewall itself.
- [`windows-11.yml`](../.github/workflows/windows-11.yml) installs the evaluation version of Windows 11 in a virtual machine: networks, power, speed, VPNs, the app of a commercial VPN, and Microsoft's policy for drivers.
