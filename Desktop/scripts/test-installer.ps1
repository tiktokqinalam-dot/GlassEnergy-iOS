$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot -Parent
$setup=Join-Path $root 'output\GlassEnergy-Setup-4.0.0.exe'
$install=Join-Path $env:RUNNER_TEMP 'GlassEnergy-install-test'
$configDir=Join-Path $env:LOCALAPPDATA 'GlassEnergyRust'
New-Item -ItemType Directory -Force $configDir | Out-Null
$config=Join-Path $configDir 'config.json'
'{"ip":"127.0.0.1","pn":"TEST-FIXTURE","interval":5,"dark":true,"theme_revision":2,"server_mode":true}' | Set-Content $config -Encoding utf8NoBOM
$history=Join-Path $configDir 'history.jsonl'
'{"ts":0,"load":123,"pv":0,"grid":0,"battery":-123,"voltage":26,"soc":null}' | Set-Content $history -Encoding utf8NoBOM
$originalConfig=(Get-FileHash $config).Hash
$originalHistory=(Get-FileHash $history).Hash
function Install-App {
 $p=Start-Process $setup -ArgumentList @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/TASKS=desktopicon',('/DIR="'+$install+'"')) -Wait -PassThru
 if($p.ExitCode -ne 0){throw "Setup failed: $($p.ExitCode)"}
}
Install-App
$exe=Join-Path $install 'GlassEnergy.exe'
if(!(Test-Path $exe)){throw 'Installed application missing'}
if((Get-Item $exe).VersionInfo.ProductVersion -ne '4.0.0'){throw 'Incorrect executable version'}
$shell=New-Object -ComObject WScript.Shell
$start=Join-Path ([Environment]::GetFolderPath('Programs')) 'Glass Energy\Glass Energy.lnk'
$desktop=Join-Path ([Environment]::GetFolderPath('Desktop')) 'Glass Energy.lnk'
foreach($link in @($start,$desktop)){
 if(!(Test-Path $link)){throw "Shortcut missing: $link"}
 if($shell.CreateShortcut($link).TargetPath -ne $exe){throw 'Shortcut target is incorrect'}
}
Install-App
if((Get-FileHash $config).Hash -ne $originalConfig -or (Get-FileHash $history).Hash -ne $originalHistory){throw 'Upgrade altered user data'}
$uninstall=Join-Path $install 'unins000.exe'
$p=Start-Process $uninstall -ArgumentList @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART') -Wait -PassThru
if($p.ExitCode -ne 0){throw 'Uninstall failed'}
Start-Sleep -Seconds 2
if(Test-Path $exe){throw 'Uninstall left application executable'}
if((Test-Path $start) -or (Test-Path $desktop)){throw 'Uninstall left shortcuts'}
if(!(Test-Path $config) -or !(Test-Path $history)){throw 'Uninstall removed user data'}
if((Get-FileHash $config).Hash -ne $originalConfig -or (Get-FileHash $history).Hash -ne $originalHistory){throw 'Uninstall altered user data'}
'PASS: per-user install, application version, Start Menu shortcut, desktop shortcut, upgrade, uninstall and user-data preservation.' | Set-Content (Join-Path $root 'output\installer-validation.txt')
Write-Host 'Installer validation passed.'
