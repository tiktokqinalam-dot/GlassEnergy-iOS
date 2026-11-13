from pathlib import Path
import hashlib,struct,zipfile
root=Path(__file__).resolve().parents[1];out=root/'output';out.mkdir(exist_ok=True)
exe=root/'app/target/release/glass-energy.exe';data=exe.read_bytes()
assert data[:2]==b'MZ'
pe=struct.unpack_from('<I',data,0x3c)[0]
assert data[pe:pe+4]==b'PE\0\0' and struct.unpack_from('<H',data,pe+4)[0]==0x8664
with zipfile.ZipFile(out/'GlassEnergy-4.0-Windows.zip','w',zipfile.ZIP_DEFLATED) as z:
 z.write(exe,'GlassEnergy/GlassEnergy.exe');z.write(root/'README.md','GlassEnergy/README.md')
 for p in (root/'app').rglob('*'):
  if p.is_file() and 'target' not in p.relative_to(root/'app').parts:z.write(p,'GlassEnergy/source/'+p.relative_to(root/'app').as_posix())
 z.writestr('GlassEnergy/DEMO.cmd','@echo off\r\ncd /d "%~dp0"\r\nstart "" "GlassEnergy.exe" --demo\r\n')
for p in out.glob('*.exe'):
 assert p.read_bytes()[:2]==b'MZ'
manifest={p.name:{'bytes':p.stat().st_size,'sha256':hashlib.sha256(p.read_bytes()).hexdigest()} for p in out.iterdir() if p.suffix in ('.zip','.exe')}
(out/'checksums.json').write_text(__import__('json').dumps(manifest,indent=2))
print(manifest)
