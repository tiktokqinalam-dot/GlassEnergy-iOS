#!/bin/bash
set -euo pipefail
umask 027
cd "$(dirname "$0")"
if [ "$(id -u)" != 0 ]; then echo 'Run installer as root'; exit 1; fi
command -v python3 >/dev/null
command -v openssl >/dev/null
command -v systemctl >/dev/null
if [ "$(uname -m)" != x86_64 ]; then echo 'This package is for x86_64 Linux'; exit 1; fi
getent passwd glass-energy >/dev/null || useradd --system --home-dir /var/lib/glass-energy --shell /usr/sbin/nologin glass-energy
install -d -m 750 -o root -g glass-energy /etc/glass-energy
install -d -m 750 -o glass-energy -g glass-energy /var/lib/glass-energy
install -d -m 755 /opt/glass-energy
install -m 755 collector /opt/glass-energy/collector.new
mv -f /opt/glass-energy/collector.new /opt/glass-energy/collector
install -m 644 api.py /opt/glass-energy/api.py.new
mv -f /opt/glass-energy/api.py.new /opt/glass-energy/api.py
if [ ! -f /etc/glass-energy/server.crt ] || [ ! -f /etc/glass-energy/server.key ]; then
 openssl req -x509 -newkey rsa:2048 -nodes -days 825 -subj '/CN=Glass Energy' -addext 'subjectAltName=IP:217.24.170.234' -keyout /etc/glass-energy/server.key -out /etc/glass-energy/server.crt >/dev/null 2>&1
fi
chown root:glass-energy /etc/glass-energy/server.{crt,key}
chmod 640 /etc/glass-energy/server.{crt,key}
python3 - <<'PY'
import json,secrets,pathlib,os
p=pathlib.Path('/etc/glass-energy/server.json')
config=json.loads(p.read_text()) if p.exists() else {}
config.setdefault('token',secrets.token_urlsafe(32))
config.update(bind='0.0.0.0',port=42721,cert='/etc/glass-energy/server.crt',key='/etc/glass-energy/server.key',snapshot='/var/lib/glass-energy/snapshot.json')
p.write_text(json.dumps(config));os.chmod(p,0o640)
PY
chown root:glass-energy /etc/glass-energy/server.json
cat > /etc/systemd/system/glass-energy-collector.service <<'UNIT'
[Unit]
Description=Glass Energy read-only inverter collector
After=network-online.target
Wants=network-online.target
StartLimitIntervalSec=0
[Service]
Type=simple
User=glass-energy
Group=glass-energy
WorkingDirectory=/var/lib/glass-energy
ExecStart=/opt/glass-energy/collector --bind 0.0.0.0:8899 --data-dir /var/lib/glass-energy
Restart=always
RestartSec=3
NoNewPrivileges=true
PrivateTmp=true
ProtectHome=true
ProtectSystem=strict
ReadWritePaths=/var/lib/glass-energy
UMask=0027
[Install]
WantedBy=multi-user.target
UNIT
cat > /etc/systemd/system/glass-energy-api.service <<'UNIT'
[Unit]
Description=Glass Energy authenticated HTTPS snapshot API
After=network-online.target
Wants=network-online.target
StartLimitIntervalSec=0
[Service]
Type=simple
User=glass-energy
Group=glass-energy
WorkingDirectory=/var/lib/glass-energy
ExecStart=/usr/bin/python3 /opt/glass-energy/api.py --config /etc/glass-energy/server.json
Restart=always
RestartSec=3
NoNewPrivileges=true
PrivateTmp=true
ProtectHome=true
ProtectSystem=strict
ReadWritePaths=/var/lib/glass-energy
UMask=0027
[Install]
WantedBy=multi-user.target
UNIT
# Stop only the previously uploaded temporary probe, never another collector.
pkill -x cloud-probe 2>/dev/null || true
systemctl daemon-reload
systemctl enable glass-energy-collector glass-energy-api >/dev/null
systemctl restart glass-energy-collector glass-energy-api
sleep 2
systemctl is-active --quiet glass-energy-collector
systemctl is-active --quiet glass-energy-api
python3 - <<'PY'
import json,ssl,hashlib,base64,pathlib,os,urllib.request
cfg=json.loads(pathlib.Path('/etc/glass-energy/server.json').read_text())
cert=ssl.PEM_cert_to_DER_cert(pathlib.Path(cfg['cert']).read_text())
pin=hashlib.sha256(cert).hexdigest()
connection={'url':'https://217.24.170.234:42721/v1/snapshot','token':cfg['token'],'certificateSHA256':pin,'enabled':True}
code='GLASS1.'+base64.urlsafe_b64encode(json.dumps(connection,separators=(',',':')).encode()).decode().rstrip('=')
p=pathlib.Path('/root/glass-energy-connection.txt');p.write_text(code+'\n');os.chmod(p,0o600)
# Trust the exact local certificate for installation health verification.
ctx=ssl.create_default_context(cafile=cfg['cert']);ctx.check_hostname=False
req=urllib.request.Request('https://127.0.0.1:42721/v1/snapshot',headers={'Authorization':'Bearer '+cfg['token']})
with urllib.request.urlopen(req,context=ctx,timeout=8) as r:json.load(r)
print('\nSERVER_INSTALLED version=0.3.0: collector TCP 8899; HTTPS API TCP 42721\n')
print('IPHONE_CONNECTION_CODE (private; paste into Glass Energy settings):\n'+code+'\n')
print('The code is also saved in /root/glass-energy-connection.txt')
PY
systemctl --no-pager is-active glass-energy-collector glass-energy-api
journalctl -u glass-energy-collector -n 4 --no-pager
