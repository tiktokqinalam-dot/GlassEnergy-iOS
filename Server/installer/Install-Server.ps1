$ErrorActionPreference = 'Stop'
$ssh = "$env:SystemRoot\System32\OpenSSH\ssh.exe"
$scp = "$env:SystemRoot\System32\OpenSSH\scp.exe"
if (!(Test-Path $ssh) -or !(Test-Path $scp)) { throw 'Windows OpenSSH is required.' }
$package = Join-Path $PSScriptRoot 'glass-energy-server.tar.gz'
& $scp -P 22136 $package 'root@217.24.170.234:/root/glass-energy-server.tar.gz'
if ($LASTEXITCODE -ne 0) { throw 'Upload failed.' }
& $ssh -p 22136 root@217.24.170.234 'mkdir -p /root/glass-energy-install && tar -xzf /root/glass-energy-server.tar.gz -C /root/glass-energy-install && bash /root/glass-energy-install/install.sh'
if ($LASTEXITCODE -ne 0) { throw 'Installation failed. See terminal output.' }
Write-Host 'Installation finished. Keep the iPhone connection code private.'
Write-Host 'Requesting logger callback from the home network (up to 90 seconds)...'
$u = New-Object System.Net.Sockets.UdpClient
try {
    $u.Connect('192.168.0.119', 58899)
    $b = [Text.Encoding]::ASCII.GetBytes('set>server=217.24.170.234:8899;')
    1..6 | ForEach-Object {
        [void]$u.Send($b, $b.Length)
        Start-Sleep -Seconds 15
    }
} catch { Write-Host 'Callback could not be requested. Repeat the request from your home network.' }
finally { $u.Close() }
Write-Host 'Done. Add the private GLASS1 connection code in the iPhone app settings.'

