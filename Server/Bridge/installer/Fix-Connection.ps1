param([switch]$Rollback)
$ErrorActionPreference='Stop'
$ssh=Join-Path $env:SystemRoot 'System32\OpenSSH\ssh.exe'
$scp=Join-Path $env:SystemRoot 'System32\OpenSSH\scp.exe'
if(!(Test-Path $ssh) -or !(Test-Path $scp)){throw 'Windows OpenSSH is required.'}
$config=Get-Content (Join-Path $PSScriptRoot 'connection.json') -Raw | ConvertFrom-Json
$address=[System.Net.IPAddress]::Parse($config.server)
$module=[System.Net.IPAddress]::Parse($config.module)
if($address.AddressFamily -ne 'InterNetwork' -or $module.AddressFamily -ne 'InterNetwork'){throw 'IPv4 addresses are required.'}
$target='root@'+$address.ToString()
$callback=$null
function Start-HomeCallback {
 if($script:callback){Stop-Job $script:callback -ErrorAction SilentlyContinue;Remove-Job $script:callback -Force -ErrorAction SilentlyContinue}
 $script:callback=Start-Job -ArgumentList $module.ToString(),$address.ToString() -ScriptBlock {
  param($moduleAddress,$serverAddress)
  $client=New-Object System.Net.Sockets.UdpClient
  try{
   $client.Connect($moduleAddress,58899)
   $bytes=[Text.Encoding]::ASCII.GetBytes(('set>server='+$serverAddress+':8899;'))
   1..90 | ForEach-Object {[void]$client.Send($bytes,$bytes.Length);Start-Sleep -Seconds 5}
  }finally{$client.Close()}
 }
}
try {
 if(!$Rollback){
  & $scp -P $config.sshPort (Join-Path $PSScriptRoot 'glass-energy-bridge-0.5.tar.gz') ($target+':/root/glass-energy-bridge-0.5.tar.gz')
  if($LASTEXITCODE -ne 0){throw 'Upload failed. Device settings have not been changed.'}
  & $ssh -o ConnectTimeout=10 -p $config.sshPort $target 'mkdir -p /opt/glass-energy/bridge-0.5 && tar -xzf /root/glass-energy-bridge-0.5.tar.gz -C /opt/glass-energy/bridge-0.5 && chmod 755 /opt/glass-energy/bridge-0.5/collector && python3 -m py_compile /opt/glass-energy/bridge-0.5/bridge.py /opt/glass-energy/bridge-0.5/activate.py'
  if($LASTEXITCODE -ne 0){throw 'Server preparation failed. Device settings have not been changed.'}
 }
 Start-HomeCallback
 $command='python3 -u /opt/glass-energy/bridge-0.5/activate.py --server-host '+$address.ToString()
 if($Rollback){$command+=' --rollback'}
 $success=$false
 & $ssh -o ConnectTimeout=10 -p $config.sshPort $target $command | ForEach-Object {
  $line=[string]$_;Write-Host $line
  if($line -eq 'BRIDGE_PERMANENT_TEST'){
   Stop-Job $script:callback -ErrorAction SilentlyContinue
   Write-Host 'Temporary home callback is OFF. Testing autonomous connection and reconnection...'
  }
  if($line -eq 'BRIDGE_NEEDS_HOME_RECOVERY'){Start-HomeCallback}
  if($line -eq 'BRIDGE_INSTALLED_0.5_SMARTESS_AND_GLASS_ENERGY'){$success=$true}
 }
 if($LASTEXITCODE -ne 0){throw 'Migration failed. Read the rollback result above; do not assume it succeeded.'}
 if(!$Rollback -and !$success){throw 'No completed validation marker was received.'}
 if($success){Write-Host 'PASS: SmartESS exchange, live readings, forced disconnect and autonomous reconnection.'}
} finally {
 if($script:callback){Stop-Job $script:callback -ErrorAction SilentlyContinue;Remove-Job $script:callback -Force -ErrorAction SilentlyContinue}
}
