# Doorman

Doorman asks before an app on your Mac connects to the internet, and remembers your answer. It is a small, open alternative to Little Snitch for Intel Macs with macOS 13 Ventura or later.

- **Block** or **Allow** an app: always for this host, always for every address, or only this time. For a browser, *every address* saves you an alert for each site. Without an answer, the connection is blocked after a minute.
- **The door in the menu bar** lists the latest connections: which app, where to, and whether it was allowed or blocked.
- Nothing to approve in System Settings, no kernel extension and no account.
- The rules are one text file that you can read and edit.

> [!NOTE]
> Doorman is built for macOS 13 and later, but so far it has only been tested on macOS 15, because GitHub no longer has Macs with Ventura.

## Install

1. Open the latest run under **Actions** that has a green check mark, and download `Doorman.tar.gz` at the bottom of its page. GitHub deletes it after 90 days. To get a new one, open **Build** under **Actions** and choose **Run workflow**.
2. Double-click the file to unpack it.
3. Paste this into Terminal. It asks for your password, because only an administrator may change the Mac's packet filter.

```bash
bash ~/Downloads/Doorman/install.sh
```

Doorman now runs in the background and starts with your Mac. Programs that are part of macOS, including Safari, may connect from the start. Everything else asks the first time. To install a newer version, first move the old `Doorman` folder and `Doorman.tar.gz` from Downloads to the Trash, then do the same again. Your rules stay.

## Menu bar

Click the door to see the latest connections, with the newest at the top. A check mark means allowed, a stop sign blocked. Point at one to change what happens from now on, such as *Always block, for example.com*. macOS then asks for an administrator's password, so that an app can't allow itself.

- The list is as it was when you opened the menu. Open it again to see what's new.
- Only administrators can see it, because it says which sites you visit.
- This hides the door until you next log in. Doorman keeps working without it.

```bash
launchctl bootout gui/$(id -u)/com.local.doorman.menu
```

## Rules

Each answer becomes a line in `/etc/doorman.rules`:

```
block /Applications/Google Chrome.app *.doubleclick.net
allow /usr/bin/curl example.com:443
block * 203.0.113.7
```

The rule with the most specific destination wins, then the one with the most specific app. Between equals, `block` wins. You can edit the file, or use the command. Both apply to the next connection. The file needs an app's real path. Safari and Homebrew's programs have links in the usual places, and only the command follows those.

```bash
sudo doorman block "/Applications/Google Chrome.app" "*.doubleclick.net"
```

`doorman` alone lists the commands. To watch the connections as they happen:

```bash
log stream --predicate 'process == "doorman"'
```

## How it works

1. macOS has a packet filter, `pf`. Doorman has it send each new outgoing TCP connection to Doorman first.
2. The kernel's socket table says which app made the connection, and where to.
3. The app's first bytes name the host it wants, in TLS and in HTTP. Doorman can't read encrypted content.
4. The rules decide, or you do. Doorman then passes the data along, or resets the connection.

## Limits

- **TCP only.** Doorman refuses QUIC (UDP on port 443), so that apps use TCP instead. Other UDP traffic, such as DNS, calls and games, isn't filtered.
- **An app can lie about the host.** If you don't trust an app, block it for every address.
- **Apps are known by their path,** not by their signature. A program that can overwrite an app can use its rules.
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

Your rules stay in `/etc/doorman.rules`.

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
