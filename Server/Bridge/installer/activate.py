"""Guarded, reversible migration from temporary callback to SmartESS bridge.

Runs locally on the user's VPS as root. The Windows helper supplies callback
packets only during discovery/rollback, never during permanent-route validation.
Existing API keys, certificate and telemetry history are not touched.
"""
import argparse
import ipaddress
import json
import os
import re
import shutil
import signal
import socket
import subprocess
import time
from pathlib import Path

ROOT=Path('/opt/glass-energy/bridge-0.5')
CONFIG=Path('/etc/glass-energy/bridge.json')
BACKUP=Path('/etc/glass-energy/bridge-backup')
UNIT=Path('/etc/systemd/system/glass-energy-collector.service')
BRIDGE_UNIT=Path('/etc/systemd/system/glass-energy-bridge.service')
DATA=Path('/var/lib/glass-energy')

def emit(text):
    try:print(text,flush=True)
    except BrokenPipeError:pass

def system(*args,check=True):
    return subprocess.run(['systemctl',*args],check=check,stdout=subprocess.DEVNULL)

def query(sock, command, value=None):
    request=('AT+'+command+('?' if value is None else '='+value)+'\r\n').encode('ascii')
    sock.sendall(request);deadline=time.monotonic()+8;buffer=b''
    while time.monotonic()<deadline and len(buffer)<2048:
        byte=sock.recv(1)
        if not byte:raise ConnectionError('module_closed_during_'+command)
        buffer+=byte
        if buffer.endswith(b'\r\n'):
            if buffer in (b'\r\n',request):buffer=b'';continue
            prefix=('AT+'+command+':').encode('ascii')
            if not buffer.startswith(prefix):raise ValueError('unexpected_reply_'+command)
            return buffer[len(prefix):-2].decode('ascii')
    raise TimeoutError('module_query_timeout_'+command)

def accept_module(listener, expected=None, timeout=120):
    end=time.monotonic()+timeout
    while time.monotonic()<end:
        try:
            sock,_=listener.accept();sock.settimeout(8)
        except socket.timeout:continue
        try:
            pn=query(sock,'DTUPN')
            if not re.fullmatch(r'[A-Za-z0-9]{8,32}',pn) or (expected and pn!=expected):
                raise ValueError('unexpected_module')
            return sock,pn
        except Exception:sock.close()
    raise TimeoutError('no_verified_home_callback')

def write_endpoint(sock, endpoint):
    if query(sock,'CLDSRVHOST1',endpoint)!='W000':raise ValueError('endpoint_write_not_acknowledged')
    if query(sock,'CLDSRVHOST1')!=endpoint:raise ValueError('endpoint_readback_failed')

def restart_module(sock):
    if query(sock,'RESET','S')!='W000':raise ValueError('module_restart_not_acknowledged')

def write_private(path, value, group=True):
    path.write_text(json.dumps(value,indent=2));os.chmod(path,0o640 if group else 0o600)
    if group:shutil.chown(path,user='root',group='glass-energy')

def units():
    common='User=glass-energy\nGroup=glass-energy\nRestart=always\nRestartSec=3\nNoNewPrivileges=true\nPrivateTmp=true\nProtectHome=true\nProtectSystem=strict\nReadWritePaths=/var/lib/glass-energy\nUMask=0027\n'
    BRIDGE_UNIT.write_text('[Unit]\nDescription=Glass Energy SmartESS bridge\nAfter=network-online.target\nWants=network-online.target\nStartLimitIntervalSec=0\n[Service]\nExecStart=/usr/bin/python3 /opt/glass-energy/bridge-0.5/bridge.py --config /etc/glass-energy/bridge.json\n'+common+'[Install]\nWantedBy=multi-user.target\n')
    UNIT.write_text('[Unit]\nDescription=Glass Energy verified bridge observations\nAfter=glass-energy-bridge.service\nStartLimitIntervalSec=0\n[Service]\nExecStart=/opt/glass-energy/bridge-0.5/collector --data-dir /var/lib/glass-energy --observation-file /var/lib/glass-energy/bridge-observation.json\n'+common+'[Install]\nWantedBy=multi-user.target\n')

def healthy(after):
    try:
        h=json.loads((DATA/'bridge-health.json').read_text())
        row=json.loads((DATA/'snapshot.json').read_text())
        return (h.get('connected') and h.get('cloud_connected') and h.get('protocol_verified')
            and h.get('last_measurement_at',0)>after and time.time()-h['last_measurement_at']<18
            and h.get('last_cloud_reply_at',0)>after and h.get('last_cloud_measurement_at',0)>after
            and row.get('connected')
            and row.get('timestamp',0)>after and time.time()-row['timestamp']<18)
    except (OSError,ValueError,KeyError,TypeError):return False

def wait_health(after,timeout=150):
    deadline=time.monotonic()+timeout;consecutive=0
    while time.monotonic()<deadline:
        if healthy(after):
            consecutive+=1
            if consecutive>=10:return
        else:consecutive=0
        time.sleep(1)
    raise TimeoutError('no_verified_smartess_and_live_measurements')

def restore_services():
    system('stop','glass-energy-bridge',check=False)
    if (BACKUP/'collector.service').exists():shutil.copy2(BACKUP/'collector.service',UNIT)
    system('disable','glass-energy-bridge',check=False)
    system('daemon-reload');system('restart','glass-energy-collector')

def rollback(listener, state, connected=None):
    system('stop','glass-energy-bridge',check=False)
    emit('BRIDGE_NEEDS_HOME_RECOVERY')
    if connected:connected.close()
    sock=None
    try:
        sock,_=accept_module(listener,state['pn'],120)
        current=query(sock,'CLDSRVHOST1')
        if current!=state['original_endpoint']:
            write_endpoint(sock,state['original_endpoint'])
            restart_module(sock)
        emit('ORIGINAL_SMARTESS_ENDPOINT_RESTORED')
    except Exception:
        # Never disable the only remaining route if endpoint restoration has
        # NOT been confirmed. Keep the bridge available for reconnect/retry.
        if CONFIG.exists():system('start','glass-energy-bridge',check=False)
        raise
    else:
        restore_services()
        if CONFIG.exists():CONFIG.unlink()
    finally:
        if sock:sock.close()


def activate(host, rollback_only=False):
    if os.geteuid()!=0:raise PermissionError('root_required')
    ipaddress.IPv4Address(host)
    if not UNIT.exists():raise ValueError('existing_server_installation_required')
    BACKUP.mkdir(mode=0o700,exist_ok=True)
    state=None;sock=None;changed=False;services_changed=False
    system('stop','glass-energy-collector')
    listener=socket.socket();listener.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1)
    try:
        listener.bind(('0.0.0.0',8899));listener.listen(4);listener.settimeout(1)
        if rollback_only:
            state=json.loads((BACKUP/'module.json').read_text());rollback(listener,state);return
        if CONFIG.exists():raise ValueError('bridge_configuration_already_exists_use_rollback_first')
        # Fail before changing the module if the listening port is occupied.
        with socket.socket() as check:check.bind(('0.0.0.0',18899))
        emit('WAITING_HOME_CALLBACK')
        sock,pn=accept_module(listener)
        firmware=query(sock,'FWVER');kind=query(sock,'DTUTYPE')
        if firmware!='8.50.12.3' or kind not in ('Wi-Fi.DTU','WFBLE.DTU.Module'):
            raise ValueError('unverified_firmware_or_module_type')
        endpoint=query(sock,'CLDSRVHOST1')
        if endpoint!='dtu_ess.eybond.com,18899,TCP':
            raise ValueError('unexpected_original_endpoint_no_changes_made')
        state={'pn':pn,'original_endpoint':endpoint,'bridge_endpoint':host+',18899,TCP','firmware':firmware}
        shutil.copy2(UNIT,BACKUP/'collector.service')
        write_private(BACKUP/'module.json',state,False)
        config=dict(state,upstream_host='dtu_ess.eybond.com',upstream_port=18899,port=18899,
                    observation_file=str(DATA/'bridge-observation.json'),health_file=str(DATA/'bridge-health.json'))
        write_private(CONFIG,config)
        units();services_changed=True
        system('daemon-reload');system('enable','glass-energy-bridge');system('restart','glass-energy-bridge','glass-energy-collector')
        system('is-active','--quiet','glass-energy-bridge')
        # Readback plus ACK required. No guessed writes to inverter registers.
        changed=True
        write_endpoint(sock,state['bridge_endpoint'])
        emit('BRIDGE_PERMANENT_TEST')
        time.sleep(3) # Windows helper stops its temporary callback sender.
        since=time.time();restart_module(sock);sock.close();sock=None
        wait_health(since)
        emit('BRIDGE_INITIAL_HEALTH_OK')
        # Reproduce the observed EOF intentionally. Recovery must succeed with
        # the home callback sender OFF, not merely during its 90-second window.
        since=time.time();system('restart','glass-energy-bridge')
        wait_health(since)
        emit('BRIDGE_RECONNECT_WITHOUT_PC_OK')
        write_private(BACKUP/'validation.json',{'validated_at':time.time(),
            'cloud_exchange':True,'protocol':1,'reconnect_without_callback':True},False)
        emit('BRIDGE_INSTALLED_0.5_SMARTESS_AND_GLASS_ENERGY')
    except Exception as error:
        emit('BRIDGE_SETUP_FAILED kind='+type(error).__name__+' reason='+str(error))
        if changed and state:
            try:rollback(listener,state,sock);sock=None
            except Exception as recovery_error:
                emit('ROLLBACK_INCOMPLETE_RUN_ROLLBACK_CMD reason='+type(recovery_error).__name__)
                raise
        elif services_changed:restore_services()
        else:system('restart','glass-energy-collector',check=False)
        if services_changed and CONFIG.exists():CONFIG.unlink()
        raise
    finally:
        if sock:sock.close()
        listener.close()

if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--server-host',required=True);p.add_argument('--rollback',action='store_true')
    a=p.parse_args()
    def interrupted(signum,frame):raise InterruptedError('setup_interrupted')
    signal.signal(signal.SIGHUP,interrupted);signal.signal(signal.SIGTERM,interrupted)
    activate(a.server_host,a.rollback)
