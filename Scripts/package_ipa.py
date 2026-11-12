#!/usr/bin/env python3
import plistlib, zipfile
from pathlib import Path
root=Path(__file__).resolve().parents[1]
app=root/'build/Build/Products/Release-iphoneos/GlassEnergy.app'
ext=app/'PlugIns/GlassEnergyWidget.appex'
# Refuse to produce a pretend IPA from source files or incomplete build products.
for bundle in [app,ext]:
 info=plistlib.loads((bundle/'Info.plist').read_bytes())
 binary=bundle/info['CFBundleExecutable']
 magic=binary.read_bytes()[:4]
 if magic not in [b'\xcf\xfa\xed\xfe',b'\xca\xfe\xba\xbe',b'\xca\xfe\xba\xbf']:
  raise SystemExit(f'Not a built Mach-O executable: {binary}')
out=root/'output/GlassEnergy-unsigned.ipa';out.parent.mkdir(exist_ok=True)
with zipfile.ZipFile(out,'w',zipfile.ZIP_DEFLATED) as archive:
 for path in sorted(app.rglob('*')):
  if path.is_file(): archive.write(path,'Payload/GlassEnergy.app/'+str(path.relative_to(app)))
with zipfile.ZipFile(out) as archive:assert archive.testzip() is None
print(out)
print('Unsigned build for subsequent signing in AltStore. Widget/App Group signing must be checked on device.')
