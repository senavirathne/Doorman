#!/bin/bash
# vpn.sh <folder>: servers for WireGuard, OpenVPN and IKEv2 next to the virtual machine, and the settings for their users.
# The site only-vpn.test answers nobody but the users of a VPN.
set -euo pipefail
work=$1; files=$work/files; server=203.0.113.11

# Another try begins from zero.
sudo pkill openvpn || true
sudo ip link delete wg0 2>/dev/null || true
if which ipsec >/dev/null; then sudo ipsec stop || true; fi
if [ -s /run/vpn-names.pid ]; then sudo kill "$(cat /run/vpn-names.pid)" || true; fi
for address in 198.51.100.10/32 10.7.0.1/32; do sudo ip address delete $address dev internet 2>/dev/null || true; done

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
    --ifconfig-ipv6 fd08::1/64 fd08::2 --ifconfig-ipv6-pool fd08::1000/64 \
    --push "redirect-gateway def1 ipv6" --push "dhcp-option DNS 10.8.0.1" --keepalive 5 20 --cert vpn-server.crt --key vpn-server.key \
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

# IKEv2, the VPN that Windows has built in. PC and server know each other by certificates, as in many companies.
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq strongswan >/dev/null
certificate() {  # certificate <file> <name> <use>
    openssl req -newkey rsa:2048 -nodes -subj "/CN=$2" -keyout "$1.key" -out "$1.csr" 2>/dev/null
    openssl x509 -req -days 30 -in "$1.csr" -CA "$files/ike-ca.crt" -CAkey ike-ca.key -CAcreateserial -out "$1.crt" \
        -extfile <(printf 'subjectAltName=DNS:%s\nextendedKeyUsage=%s\n' "$2" "$3") 2>/dev/null
}
if [ ! -s "$files/ike-user.pfx" ]; then
    openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=Company" -keyout ike-ca.key -out "$files/ike-ca.crt" 2>/dev/null
    certificate ike vpn.test serverAuth
    certificate ike-user this-pc.test clientAuth
    openssl pkcs12 -export -passout pass:trial -in ike-user.crt -inkey ike-user.key -out "$files/ike-user.pfx"
fi
sudo cp "$files/ike-ca.crt" /etc/ipsec.d/cacerts/
sudo cp ike.crt /etc/ipsec.d/certs/
sudo cp ike.key /etc/ipsec.d/private/
sudo tee /etc/ipsec.conf >/dev/null <<I
conn windows
    keyexchange=ikev2
    ike=aes256-sha256-modp2048!
    esp=aes256-sha256!
    left=$server
    leftid=@vpn.test
    leftcert=ike.crt
    leftsendcert=always
    leftsubnet=0.0.0.0/0,::/0
    right=%any
    rightauth=pubkey
    rightsourceip=10.7.0.2/28,fd07::2/124
    rightdns=10.7.0.1
    auto=add
I
echo ": RSA ike.key" | sudo tee /etc/ipsec.secrets >/dev/null
sudo ipsec restart

# The names for the users of all three, and the sites that only they reach.
sleep 3
sudo ip address add 198.51.100.10/32 dev internet
sudo ip address add 10.7.0.1/32 dev internet
sudo dnsmasq --pid-file=/run/vpn-names.pid --no-resolv --no-hosts --bind-interfaces --interface=wg0 --interface=tun9 --except-interface=lo \
    --listen-address=10.7.0.1 \
    --address=/office.test/198.51.100.10 --address=/test/203.0.113.10 --address=/test/2001:db8::10
sudo rm -f /etc/nginx/conf.d/vpn.conf
sudo tee /etc/nginx/sites-enabled/vpn >/dev/null <<N  # after "default", which is for all other names
server {
    listen 203.0.113.10:443 ssl; listen [2001:db8::10]:443 ssl; listen 198.51.100.10:443 ssl;
    server_name only-vpn.test office.test;
    ssl_certificate $files/site.crt; ssl_certificate_key $work/site.key;
    allow 10.9.0.0/24; allow 10.8.0.0/24; allow 10.7.0.0/24; allow fd09::/64; allow fd08::/64; allow fd07::/64; deny all;
    default_type text/plain;
    # "return" alone would answer before "allow" is asked.
    location / { try_files /none @name; }
    location @name { return 200 "This is \$host."; }
}
N
sudo nginx -t -q && (sudo systemctl reload nginx || sudo nginx -s reload)
sudo wg show; sudo tail -3 "$work/openvpn.log"; sudo ipsec statusall | grep -A5 Connections
