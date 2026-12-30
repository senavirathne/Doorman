# share.ps1 <public adapter> <private adapter> [off]: for Windows PowerShell. What the switch "Internet Connection Sharing" does.
param($public, $private, $off)
$sharing = New-Object -ComObject HNetCfg.HNetShare
foreach ($side in @{ name = $public; kind = 0 }, @{ name = $private; kind = 1 }) {
    $connection = $sharing.EnumEveryConnection | Where-Object { $sharing.NetConnectionProps.Invoke($_).Name -eq $side.name }
    $configuration = $sharing.INetSharingConfigurationForINetConnection.Invoke($connection)
    if ($off) { $configuration.DisableSharing() } else { $configuration.EnableSharing($side.kind) }
    "$($side.name): shared $($configuration.SharingEnabled), kind $($configuration.SharingConnectionType)"
}
