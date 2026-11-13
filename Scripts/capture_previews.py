#!/usr/bin/env python3
"""Render real SwiftUI layouts in iOS Simulator with explicitly marked demo data."""
import json,pathlib,subprocess,time,re
root=pathlib.Path(__file__).resolve().parents[1]
out=root/'output/previews';out.mkdir(parents=True,exist_ok=True)
def command(*args):
    print('Running:',*args,flush=True)
    return subprocess.check_output(args,text=True,timeout=240).strip()
runtimes=json.loads(command('xcrun','simctl','list','runtimes','--json'))['runtimes']
runtime=max((r for r in runtimes if r.get('isAvailable') and re.fullmatch(r'com\.apple\.CoreSimulator\.SimRuntime\.iOS-\d+(?:-\d+)*',r['identifier'])),key=lambda r:tuple(int(x) for x in r['version'].split('.')))
app=root/'build-simulator/Build/Products/Debug-iphonesimulator/GlassEnergy.app'
for kind,shots in [('iPhone-14-Pro',['overview','history','device','settings','widgets','live']),('iPhone-SE-3rd-generation',['overview'])]:
    device=command('xcrun','simctl','create','GlassEnergy-preview-'+kind,'com.apple.CoreSimulator.SimDeviceType.'+kind,runtime['identifier'])
    try:
        command('xcrun','simctl','boot',device);command('xcrun','simctl','bootstatus',device,'-b')
        command('xcrun','simctl','status_bar',device,'override','--time','9:41','--batteryState','charged','--batteryLevel','100')
        command('xcrun','simctl','install',device,str(app))
        for tab in shots:
            args=['--demo','--preview-live'] if tab=='live' else ['--demo','--preview-widgets'] if tab=='widgets' else ['--demo','--preview-tab',tab]
            command('xcrun','simctl','launch','--terminate-running-process',device,'com.glassenergy.home',*args,'-AppleLanguages','(ru)','-AppleLocale','ru_RU')
            time.sleep(20 if tab=='history' else 10)
            command('xcrun','simctl','io',device,'screenshot',str(out/(kind+'-'+tab+'.png')))
    finally:
        subprocess.run(['xcrun','simctl','shutdown',device],check=False,timeout=15)
        subprocess.run(['xcrun','simctl','delete',device],check=False,timeout=15)
print('Real simulator screenshots:',out)
