//! Passes on pings, and hands the answers to the apps.

use std::io;
use std::mem;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::ptr;
use std::sync::Arc;

use socket2::SockAddr;
use tokio::runtime::Handle;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    ICMP_ECHO_REPLY, ICMPV6_ECHO_REPLY_LH, IP_OPTION_INFORMATION, IP_SUCCESS, IP_TTL_EXPIRED_TRANSIT, Icmp6CreateFile,
    Icmp6SendEcho2, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho2Ex,
};

use super::interfaces;
use super::network::any;
use super::ways::Ways;
use super::wintun::Adapter;
use crate::log::problem;
use crate::ping::Ping;

const LONGEST: u32 = 5_000; // milliseconds, longer than any program waits

pub struct Pings {
    pub adapter: Arc<Adapter>,
    pub ways: Arc<Ways>,
    pub runtime: Handle,
}

impl Pings {
    pub fn pass_on(&self, ping: Ping) {
        let (adapter, ways) = (self.adapter.clone(), self.ways.clone());
        self.runtime.spawn_blocking(move || match send(&ping, &ways) {
            Ok(Some((IP_SUCCESS, _))) => hand_over(&adapter, &ping.answer()),
            Ok(Some((IP_TTL_EXPIRED_TRANSIT, router))) => hand_over(&adapter, &ping.expired(router)),
            Ok(_) => (), // the app notices that there is no answer
            Err(error) => problem("can’t ping", format_args!("{}: {error}", ping.destination)),
        });
    }
}

fn hand_over(adapter: &Adapter, packet: &[u8]) {
    adapter.send(packet.len(), |room| room.copy_from_slice(packet));
}

/// What has come back, and from whom. None if nothing has.
fn send(ping: &Ping, ways: &Ways) -> io::Result<Option<(u32, IpAddr)>> {
    let own = own_address(ping.destination, ways)?;
    let options =
        IP_OPTION_INFORMATION { Ttl: ping.lives, Tos: 0, Flags: 0, OptionsSize: 0, OptionsData: ptr::null_mut() };
    let mut reply = vec![0u64; (ping.payload.len() + 256) / 8]; // more than the structure, the payload and an error need
    let size = (reply.len() * 8) as u32;
    let (payload, length) = (ping.payload.as_ptr().cast(), ping.payload.len() as u16);
    // SAFETY: all of it lives longer than the calls, which wait for the answer. The reply begins with the structure.
    unsafe {
        match (own, ping.destination) {
            (IpAddr::V4(own), IpAddr::V4(destination)) => {
                let handle = IcmpCreateFile();
                let count = IcmpSendEcho2Ex(
                    handle,
                    ptr::null_mut(),
                    None,
                    ptr::null(),
                    u32::from_ne_bytes(own.octets()),
                    u32::from_ne_bytes(destination.octets()),
                    payload,
                    length,
                    &options,
                    reply.as_mut_ptr().cast(),
                    size,
                    LONGEST,
                );
                IcmpCloseHandle(handle);
                let reply = &*reply.as_ptr().cast::<ICMP_ECHO_REPLY>();
                Ok((count > 0).then(|| (reply.Status, IpAddr::from(reply.Address.to_ne_bytes()))))
            }
            (own, destination) => {
                let (own, destination) =
                    (SockAddr::from(SocketAddr::new(own, 0)), SockAddr::from(SocketAddr::new(destination, 0)));
                let handle = Icmp6CreateFile();
                let count = Icmp6SendEcho2(
                    handle,
                    ptr::null_mut(),
                    None,
                    ptr::null(),
                    own.as_ptr().cast(),
                    destination.as_ptr().cast(),
                    payload,
                    length,
                    &options,
                    reply.as_mut_ptr().cast(),
                    size,
                    LONGEST,
                );
                IcmpCloseHandle(handle);
                let reply = ptr::read_unaligned(reply.as_ptr().cast::<ICMPV6_ECHO_REPLY_LH>());
                let address: [u8; 16] = mem::transmute(reply.Address.sin6_addr);
                Ok((count > 0).then(|| (reply.Status, IpAddr::from(address))))
            }
        }
    }
}

/// The one that this PC has on the way there.
fn own_address(destination: IpAddr, ways: &Ways) -> io::Result<IpAddr> {
    let way = ways.to(SocketAddr::new(destination, 0)).ok_or(io::ErrorKind::NetworkUnreachable)?;
    let socket = UdpSocket::bind((any(destination.is_ipv4()), 0))?;
    interfaces::use_interface(&socket, destination.is_ipv4(), way)?;
    socket.connect((destination, 1))?; // this sends nothing
    Ok(socket.local_addr()?.ip())
}
