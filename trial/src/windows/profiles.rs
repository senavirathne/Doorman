//! What Windows takes each network for: public, private, or the one of a company. Its firewall has rules for each kind.

use std::collections::HashMap;

use windows::Win32::Networking::NetworkListManager::{INetworkConnection, INetworkListManager, NetworkListManager};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::core::Result;

/// As the filters of Windows' firewall count them.
pub const PUBLIC: u32 = 1;
pub const ALL: [u32; 3] = [PUBLIC, 2, 3];

/// By the number (GUID) of the adapter. Windows takes one that isn't in it for public.
pub fn read() -> Result<HashMap<u128, u32>> {
    let mut profiles = HashMap::new();
    // SAFETY: these are calls to Windows' own objects, which count their users themselves.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED); // the thread can have done this before
        let networks: INetworkListManager = CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)?;
        let connections = networks.GetNetworkConnections()?;
        loop {
            let mut next: [Option<INetworkConnection>; 1] = [None];
            connections.Next(&mut next, None)?;
            let [Some(connection)] = next else { return Ok(profiles) };
            let category = connection.GetNetwork()?.GetCategory()?;
            profiles.insert(connection.GetAdapterId()?.to_u128(), category.0 as u32 + PUBLIC);
        }
    }
}
