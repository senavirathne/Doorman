#!/bin/bash
# Gets a Linux machine of GitHub ready for Windows 11 in a virtual machine: programs, network, and Windows' own installer.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); work=${1:?a folder with 60 GB of room}
mkdir -p "$work/files"

sudo apt-get update -qq
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq qemu-system-x86 qemu-utils ovmf swtpm xorriso dnsmasq-base \
    nginx-light wireguard-tools openvpn tcpdump gcc-mingw-w64-x86-64 imagemagick >/dev/null
sudo chmod 666 /dev/kvm
# Ubuntu only lets the program for the security chip (TPM) use a few folders.
sudo apparmor_parser --remove /etc/apparmor.d/usr.bin.swtpm 2>/dev/null || true
echo "$(nproc) processors, nested virtualization: $(cat /sys/module/kvm_*/parameters/nested), $(free -g | awk '/Mem/ {print $2}') GB, room: $(df -h --output=avail "$work" | tail -1)"

# Three cables to the virtual machine: one for the tasks, and two networks as at home. Behind them, a small internet.
for number in 0 1 2; do
    sudo ip tuntap add "tap$number" mode tap user "$USER"
    sudo ip link set "tap$number" up
done
sudo ip address add 192.168.100.1/24 dev tap0
sudo ip address add 10.1.0.1/24 dev tap1; sudo ip address add fd01::1/64 dev tap1 nodad
sudo ip address add 10.2.0.1/24 dev tap2; sudo ip address add fd02::1/64 dev tap2 nodad
sudo ip link add internet type dummy
sudo ip link set internet up
for address in 203.0.113.10/32 203.0.113.11/32 2001:db8::10/128 2001:db8::11/128; do
    sudo ip address add "$address" dev internet
done
sudo sysctl -q net.ipv4.ip_forward=1 net.ipv6.conf.all.forwarding=1
# Another program of GitHub's machines has rules of its own, which would drop this.
sudo iptables -I INPUT -i tap+ -j ACCEPT; sudo ip6tables -I INPUT -i tap+ -j ACCEPT
sudo iptables -I FORWARD -i tap+ -j ACCEPT; sudo iptables -I FORWARD -o tap+ -j ACCEPT

# Addresses for the virtual machine, and names for the sites. Everything that ends with .test is the same server.
sudo dnsmasq --no-resolv --no-hosts --bind-interfaces --interface=tap1 --interface=tap2 --except-interface=lo \
    --dhcp-range=interface:tap1,10.1.0.50,10.1.0.99,12h --dhcp-range=interface:tap2,10.2.0.50,10.2.0.99,12h \
    --enable-ra --dhcp-range=::,constructor:tap1,ra-only --dhcp-range=::,constructor:tap2,ra-only \
    --dhcp-option=interface:tap1,option:dns-server,10.1.0.1 --dhcp-option=interface:tap2,option:dns-server,10.2.0.1 \
    --address=/test/203.0.113.10 --address=/test/2001:db8::10 \
    --address=/www.msftconnecttest.com/203.0.113.10 --address=/dns.msftncsi.com/131.107.255.255

# A web server for these names, with a certificate of its own. curl refuses one for *.test, a whole top-level domain.
names=DNS:open.test,DNS:blocked.test,DNS:www.blocked.test,DNS:only-vpn.test,DNS:office.test,DNS:secret.office.test
openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=open.test" -addext "subjectAltName=$names" \
    -keyout "$work/site.key" -out "$work/files/site.crt" 2>/dev/null
sudo tee /etc/nginx/sites-enabled/default >/dev/null <<N
server {
    listen 203.0.113.10:80; listen [2001:db8::10]:80; listen 10.1.0.1:80;
    listen 203.0.113.10:443 ssl; listen [2001:db8::10]:443 ssl;
    ssl_certificate $work/files/site.crt; ssl_certificate_key $work/site.key;
    default_type text/plain;
    location = /connecttest.txt { return 200 "Microsoft Connect Test"; }
    location /big { root $work/www; }
    location / { return 200 "This is \$host."; }
}
N
mkdir -p "$work/www"; head -c 200M /dev/zero >"$work/www/big"; chmod -R o+rX "$work"
sudo nginx -t -q && (sudo systemctl restart nginx || sudo nginx)

# The evaluation version, which is made for tests, from Microsoft.
if [ ! -s "$work/windows.iso" ]; then
    page=$(curl -sSL -A "Mozilla/5.0 (X11; Linux x86_64)" https://www.microsoft.com/en-us/evalcenter/download-windows-11-enterprise)
    link=$(sed 's/&amp;/\&/g' <<<"$page" | grep -Eio 'https://go\.microsoft\.com/fwlink(/p)?/\?[^"<> ]+' | awk '!seen[$0]++' |
        grep -i 'culture=en-us' | head -1 || true)
    link=$(curl -sSLI -o /dev/null -w '%{url_effective}' "${link:-https://go.microsoft.com/fwlink/?linkid=2289031}")
    echo "Windows: $link"
    curl -sSL --retry 3 -o "$work/windows.iso" "$link"
fi
ls -la "$work/windows.iso"

# What the virtual machine gets from here.
xorriso -as mkisofs -quiet -J -r -o "$work/answers.iso" "$here/autounattend.xml" "$here/set-up.ps1" "$here/agent.ps1"
get() { echo "$2"; curl -sSL --fail --retry 3 -o "$work/files/$1" "$2"; }
version=7.7.0
get powershell.zip "https://github.com/PowerShell/PowerShell/releases/download/v$version/PowerShell-$version-win-x64.zip"
wireguard=https://download.wireguard.com/windows-client
get wireguard.msi "$wireguard/$(curl -sS $wireguard/latest.sig | grep -Eo 'wireguard-amd64-[0-9.]+\.msi' | sort -V | tail -1)"
get openvpn.msi "$(curl -sSL -A "Mozilla/5.0 (X11; Linux x86_64)" https://openvpn.net/community-downloads/ |
    grep -Eo 'https://[^"]+/OpenVPN-[0-9.]+-I[0-9]+-amd64\.msi' | sort -V | tail -1)"
curl -sSL --retry 3 -o "$work/wintun.zip" https://www.wintun.net/builds/wintun-0.14.1.zip
unzip -qoj "$work/wintun.zip" wintun/bin/amd64/wintun.dll -d "$work/files"
echo "e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce  $work/files/wintun.dll" | sha256sum -c
ls -la "$work/files"
