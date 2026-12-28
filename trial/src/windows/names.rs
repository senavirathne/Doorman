//! The servers that Windows asks for the addresses of sites. Each adapter has its own, and Windows asks them through that
//! adapter. So Doorman's gets the same as the one that leads to the internet, or those questions would go around Doorman.

use std::io;
use std::mem;
use std::net::IpAddr;
use std::ptr;

use socket2::SockAddr;
use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    ConvertInterfaceLuidToGuid, DNS_INTERFACE_SETTINGS, DNS_INTERFACE_SETTINGS_VERSION1, DNS_SETTING_IPV6,
    DNS_SETTING_NAMESERVER, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_FRIENDLY_NAME, GAA_FLAG_SKIP_MULTICAST,
    GAA_FLAG_SKIP_UNICAST, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH, SetInterfaceDnsSettings,
};
use windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;
use windows_sys::core::GUID;

use super::{check, wide};

/// Those of the adapter with this index.
pub fn servers(index: u32) -> io::Result<Vec<IpAddr>> {
    let flags = GAA_FLAG_SKIP_UNICAST | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_FRIENDLY_NAME;
    let mut size: u32 = 32 << 10;
    loop {
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: the buffer is as long as it says.
        let result = unsafe {
            GetAdaptersAddresses(AF_UNSPEC.into(), flags, ptr::null(), buffer.as_mut_ptr().cast(), &mut size)
        };
        match result {
            ERROR_BUFFER_OVERFLOW => continue, // now, the size is right
            ERROR_NO_DATA => return Ok(Vec::new()),
            result => check(result)?,
        }
        // SAFETY: Windows has filled the buffer with a list that points into it.
        return Ok(unsafe { read(buffer.as_ptr().cast(), index) });
    }
}

unsafe fn read(mut adapter: *const IP_ADAPTER_ADDRESSES_LH, index: u32) -> Vec<IpAddr> {
    let mut servers = Vec::new();
    // SAFETY: the caller says that this is Windows' list. Each part leads to the next, and the last one to nothing.
    unsafe {
        while let Some(this) = adapter.as_ref() {
            if this.Anonymous1.Anonymous.IfIndex == index || this.Ipv6IfIndex == index {
                let mut server = this.FirstDnsServerAddress;
                while let Some(this) = server.as_ref() {
                    let ((), address) = SockAddr::try_init(|storage, length| {
                        let size = this.Address.iSockaddrLength;
                        ptr::copy_nonoverlapping(this.Address.lpSockaddr.cast::<u8>(), storage.cast(), size as usize);
                        *length = size;
                        Ok(())
                    })
                    .expect("this can't fail");
                    // Windows invents these addresses for adapters without a server.
                    let is_invented = |address: &IpAddr| address.to_string().starts_with("fec0:");
                    servers.extend(address.as_socket().map(|address| address.ip()).filter(|it| !is_invented(it)));
                    server = this.Next;
                }
            }
            adapter = this.Next;
        }
    }
    servers
}

pub fn set_servers(luid: u64, servers: &[IpAddr]) -> io::Result<()> {
    // SAFETY: Windows fills the number, and only reads the settings, which live longer than the calls.
    unsafe {
        let mut guid: GUID = mem::zeroed();
        check(ConvertInterfaceLuidToGuid(&NET_LUID_LH { Value: luid }, &mut guid))?;
        for (is_ipv4, flag) in [(true, 0), (false, DNS_SETTING_IPV6)] {
            let list: Vec<String> =
                servers.iter().filter(|server| server.is_ipv4() == is_ipv4).map(IpAddr::to_string).collect();
            let mut list = wide(&list.join(","));
            let mut settings: DNS_INTERFACE_SETTINGS = mem::zeroed();
            settings.Version = DNS_INTERFACE_SETTINGS_VERSION1;
            settings.Flags = u64::from(DNS_SETTING_NAMESERVER | flag);
            settings.NameServer = list.as_mut_ptr();
            check(SetInterfaceDnsSettings(guid, &settings))?;
        }
    }
    Ok(())
}
