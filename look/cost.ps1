# For Windows PowerShell, which knows the objects of Windows' apps.
$ProgressPreference = 'SilentlyContinue'
[void][Windows.Networking.Connectivity.NetworkInformation, Windows.Networking.Connectivity, ContentType = WindowsRuntime]
Add-Type @'
using System;
using System.Runtime.InteropServices;
[ComImport, Guid("DCB00008-570F-4A9B-8D69-199FDBA5723B"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface INetworkCostManager { void GetCost(out uint cost, IntPtr address); }
[ComImport, Guid("DCB00C01-570F-4A9B-8D69-199FDBA5723B")]
public class NetworkListManager {}
public static class Cost { public static uint Now() { uint cost; ((INetworkCostManager)new NetworkListManager()).GetCost(out cost, IntPtr.Zero); return cost; } }
'@
$internet = [Windows.Networking.Connectivity.NetworkInformation]::GetInternetConnectionProfile()
if ($internet) { "apps:    the internet is '$($internet.ProfileName)' ($($internet.NetworkAdapter.NetworkAdapterId)), cost $($internet.GetConnectionCost().NetworkCostType)" } else { 'apps:    no internet' }
"Windows: cost $([Cost]::Now()) (1 unrestricted, 2 fixed, 4 variable)"
[Windows.Networking.Connectivity.NetworkInformation]::GetConnectionProfiles() | ForEach-Object { "         '$($_.ProfileName)' ($($_.NetworkAdapter.NetworkAdapterId)): $($_.GetNetworkConnectivityLevel()), cost $($_.GetConnectionCost().NetworkCostType)" }
