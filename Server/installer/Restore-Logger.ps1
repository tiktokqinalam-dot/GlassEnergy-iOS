param(
    [string]$LoggerIP = '192.168.0.119'
)
$ErrorActionPreference = 'Stop'
Write-Host 'Requesting the logger to connect to VPS 217.24.170.234:8899.'
Write-Host 'Run this from your home network. Six requests, approximately 90 seconds.'
$udp = New-Object System.Net.Sockets.UdpClient
try {
    $udp.Connect($LoggerIP, 58899)
    $bytes = [Text.Encoding]::ASCII.GetBytes('set>server=217.24.170.234:8899;')
    1..6 | ForEach-Object {
        [void]$udp.Send($bytes, $bytes.Length)
        Start-Sleep -Seconds 15
    }
} finally { $udp.Close() }
Write-Host 'Requests sent. Confirm a changing measurement time in Glass Energy.'
Write-Host 'UDP sending alone does not confirm the logger has connected.'
