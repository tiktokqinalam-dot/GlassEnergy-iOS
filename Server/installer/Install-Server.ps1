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
& (Join-Path $PSScriptRoot 'Restore-Logger.ps1')
Write-Host 'Update finished. Existing connection codes and history are preserved.'
