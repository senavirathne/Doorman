#!/bin/bash
# vpn.sh <folder>: servers for WireGuard and OpenVPN next to the virtual machine, and the settings for their users.
# The site only-vpn.test answers nobody but the users of a VPN.
set -euo pipefail
work=$1; files=$work/files; server=203.0.113.11

# WireGuard
sudo modprobe wireguard
key() { umask 077; wg genkey >"$work/$1.key"; wg pubkey <"$work/$1.key" >"$work/$1.pub"; }
key server; key user
sudo ip link add wg0 type wireguard
sudo wg set wg0 listen-port 51820 private-key "$work/server.key" peer "$(cat "$work/user.pub")" allowed-ips 10.9.0.2/32,fd09::2/128
sudo ip address add 10.9.0.1/24 dev wg0; sudo ip address add fd09::1/64 dev wg0
sudo ip link set wg0 up mtu 1420
wireguard() {  # wireguard <file> <what goes through it>
    cat >"$files/$1.conf" <<W
[Interface]
PrivateKey = $(cat "$work/user.key")
Address = 10.9.0.2/32, fd09::2/128
DNS = 10.9.0.1
[Peer]
PublicKey = $(cat "$work/server.pub")
Endpoint = $server:51820
AllowedIPs = $2
W
}
wireguard full "0.0.0.0/0, ::/0"            # with its kill switch
wireguard halves "0.0.0.0/1, 128.0.0.0/1, ::/1, 8000::/1"  # everything too, but without it
wireguard company "198.51.100.0/24, 10.9.0.0/24"  # only the network of a company

# OpenVPN
cd "$work"
for name in vpn-server vpn-user; do
    openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=$name" -keyout "$name.key" -out "$name.crt" 2>/dev/null
done
print() { openssl x509 -in "$1" -noout -fingerprint -sha256 | cut -d= -f2; }
sudo openvpn --daemon --dev tun9 --local $server --port 1194 --proto udp --tls-server --dh none --topology subnet --mode server \
    --ifconfig 10.8.0.1 255.255.255.0 --ifconfig-pool 10.8.0.2 10.8.0.9 --push "topology subnet" --push "route-gateway 10.8.0.1" \
    --push "redirect-gateway def1" --push "dhcp-option DNS 10.8.0.1" --keepalive 5 20 --cert vpn-server.crt --key vpn-server.key \
    --peer-fingerprint "$(print vpn-user.crt)" --data-ciphers AES-256-GCM --log "$work/openvpn.log"
openvpn() {  # openvpn <file> [another line]
    cat >"$files/$1.ovpn" <<O
client
dev tun
proto udp
remote $server 1194
nobind
data-ciphers AES-256-GCM
peer-fingerprint $(print vpn-server.crt)
$2
<cert>
$(cat vpn-user.crt)
</cert>
<key>
$(cat vpn-user.key)
</key>
O
}
openvpn open ""
openvpn strict "block-outside-dns"

# The names for the users of both, and the sites that only they reach.
sleep 2
sudo ip address add 198.51.100.10/32 dev internet
sudo dnsmasq --pid-file=/run/vpn-names.pid --no-resolv --no-hosts --bind-interfaces --interface=wg0 --interface=tun9 --except-interface=lo \
    --address=/office.test/198.51.100.10 --address=/test/203.0.113.10 --address=/test/2001:db8::10
sudo tee /etc/nginx/conf.d/vpn.conf >/dev/null <<N
server {
    listen 203.0.113.10:443 ssl; listen [2001:db8::10]:443 ssl; listen 198.51.100.10:443 ssl;
    server_name only-vpn.test office.test;
    ssl_certificate $files/site.crt; ssl_certificate_key $work/site.key;
    allow 10.9.0.0/24; allow 10.8.0.0/24; allow fd09::/64; deny all;
    default_type text/plain;
    location / { return 200 "This is \$host."; }
}
N
# "return" would answer before "allow" is asked.
sudo sed -i 's|location / { return 200 "This is \\\?\$host."; }|location / { try_files /none @name; } location @name { return 200 "This is $host."; }|' /etc/nginx/conf.d/vpn.conf
sudo nginx -t -q && (sudo systemctl reload nginx || sudo nginx -s reload)
sudo wg show; sudo tail -3 "$work/openvpn.log"
