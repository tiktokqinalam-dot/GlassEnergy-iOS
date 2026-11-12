#!/usr/bin/env python3
"""Read-only pinned-TLS snapshot API. No remote configuration or inverter commands."""
import argparse, hashlib, hmac, json, math, socket, ssl, threading, time
from urllib.parse import urlsplit, parse_qs
from http.server import BaseHTTPRequestHandler, HTTPServer
from socketserver import ThreadingMixIn
from pathlib import Path


def snapshot(path, clock=time.time):
    try:
        raw = json.loads(Path(path).read_text())
        timestamp = raw.get('timestamp')
        if not isinstance(timestamp, (float, int)) or not math.isfinite(timestamp) or timestamp > clock()+60:
            raise ValueError('invalid timestamp')
        values = raw.get('values', {})
        if not isinstance(values, dict) or any(not isinstance(v, (float, int)) or not math.isfinite(v) for v in values.values()):
            raise ValueError('invalid values')
        raw['fresh'] = bool(raw.get('connected')) and 0 <= clock()-timestamp <= 30
        raw['schema_version'] = 1
        return raw
    except (OSError, ValueError, TypeError):
        return {'schema_version': 1, 'timestamp': None, 'connected': False, 'fresh': False, 'values': {}, 'forecast': None}


def marks(path):
    try:
        data=json.loads(Path(path).read_text())
        return [m for m in data if m.get('kind') in ('full','empty') and isinstance(m.get('ts'),(int,float)) and math.isfinite(m['ts']) and isinstance(m.get('voltage'),(int,float)) and math.isfinite(m['voltage'])]
    except (OSError,ValueError,TypeError,AttributeError): return []


def history(directory, hours=168, points=1800, after=None, clock=time.time):
    end=clock(); start=max(end-min(720,max(1,hours))*3600, after or 0)
    step=max(5, math.ceil((end-start)/min(3200,max(100,points))))
    buckets={};fields=('load','pv','grid','battery','voltage')
    for day in range(int(start//86400),int(end//86400)+1):
        path=Path(directory)/f'telemetry-{day}.jsonl'
        try:
            with path.open() as file:
                for line in file:
                    if len(line)>4096:continue
                    try:
                        row=json.loads(line);ts=row['ts']
                        if not isinstance(ts,(int,float)) or not math.isfinite(ts) or not start<=ts<=end:continue
                        if any(not isinstance(row.get(k),(int,float)) or not math.isfinite(row[k]) for k in fields):continue
                        bucket=int((ts-start)//step);b=buckets.setdefault(bucket,{'count':0,'ts':0.,**{k:0. for k in fields},'soc_sum':0.,'soc_count':0})
                        b['count']+=1;b['ts']+=ts
                        for k in fields:b[k]+=row[k]
                        soc=row.get('soc')
                        if isinstance(soc,(int,float)) and math.isfinite(soc) and 0<=soc<=100:b['soc_sum']+=soc;b['soc_count']+=1
                    except (ValueError,KeyError,TypeError):continue
        except OSError:continue
    samples=[]
    for key,b in sorted(buckets.items()):
        sample={k:b[k]/b['count'] for k in ('ts',)+fields};sample['soc']=b['soc_sum']/b['soc_count'] if b['soc_count'] else None;samples.append(sample)
    return {'schema_version':1,'start':start,'end':end,'resolution_seconds':step,'samples':samples,'calibration':[m for m in marks(Path(directory)/'calibration.json') if start<=m['ts']<=end]}


def calibrate(path, snapshot_path, request, clock=time.time):
    if request.get('confirmed') is not True:raise ValueError('confirmation_required')
    data=marks(path);kind=request.get('kind')
    if kind=='undo':
        if not data:raise ValueError('no_marks')
        data.pop()
    else:
        if kind not in ('full','empty'):raise ValueError('invalid_kind')
        current=snapshot(snapshot_path,clock);voltage=current['values'].get('battery_voltage')
        if not isinstance(voltage,(int,float)) or (not current['fresh'] if kind=='full' else current['timestamp'] is None or not 0<=clock()-current['timestamp']<=120):raise ValueError('fresh_measurement_required')
        if kind=='full' and voltage<27.:raise ValueError('full_voltage_not_confirmed')
        if kind=='empty' and voltage>24.:raise ValueError('empty_voltage_not_confirmed')
        if data and data[-1]['kind']==kind and current['timestamp']-data[-1]['ts']<600:raise ValueError('already_marked')
        data.append({'kind':kind,'ts':current['timestamp'],'voltage':voltage})
    data=[m for m in data if m['ts']>=clock()-30*86400]
    temporary=Path(str(path)+'.tmp');temporary.write_text(json.dumps(data,allow_nan=False));temporary.replace(path)
    return data


class Server(ThreadingMixIn, HTTPServer):
    daemon_threads = True
    request_queue_size = 16
    def __init__(self, address, handler, *, token, snapshot_path):
        self.token, self.snapshot_path = token, snapshot_path
        self.calibration_lock = threading.Lock()
        self.slots = threading.BoundedSemaphore(8)
        super().__init__(address, handler)
    def process_request(self, request, address):
        if not self.slots.acquire(blocking=False):
            self.shutdown_request(request); return
        try:
            super().process_request(request, address)
        except BaseException:
            self.slots.release(); raise
    def process_request_thread(self, request, address):
        try:
            super().process_request_thread(request, address)
        finally:
            self.slots.release()
    def get_request(self):
        request, address = super().get_request()
        request.settimeout(5)
        return request, address
    def handle_error(self, request, client_address):
        pass  # Network disconnects must not log credentials or unbounded tracebacks.


class Handler(BaseHTTPRequestHandler):
    server_version = 'GlassEnergy/1'
    sys_version = ''
    def log_message(self, *_):
        pass
    def send_json(self, code, payload):
        body = json.dumps(payload, allow_nan=False, separators=(',', ':')).encode()
        self.send_response(code)
        self.send_header('Content-Type', 'application/json; charset=utf-8')
        self.send_header('Cache-Control', 'no-store')
        self.send_header('Content-Length', str(len(body)))
        self.send_header('Connection', 'close')
        self.end_headers()
        self.wfile.write(body)
    def authorized(self):
        value=self.headers.get('Authorization','')
        return hmac.compare_digest(value.encode(),('Bearer '+self.server.token).encode())
    def do_GET(self):
        if self.path == '/health':self.send_json(200,{'ok':True});return
        if not self.authorized():self.send_json(401,{'error':'unauthorized'});return
        route=urlsplit(self.path)
        if route.path=='/v1/snapshot' and not route.query:
            self.send_json(200,snapshot(self.server.snapshot_path));return
        if route.path=='/v1/history':
            try:
                query=parse_qs(route.query);hours=float(query.get('hours',['168'])[0]);points=int(query.get('points',['1800'])[0]);after=float(query.get('after',['0'])[0])
                if not all(math.isfinite(x) for x in (hours,after)) or after<0 or after>time.time():raise ValueError()
                self.send_json(200,history(Path(self.server.snapshot_path).parent,hours,points,after))
            except (ValueError,OverflowError):self.send_json(400,{'error':'invalid_range'})
            return
        self.send_json(404,{'error':'not_found'})
    def do_POST(self):
        if not self.authorized():self.send_json(401,{'error':'unauthorized'});return
        if self.path!='/v1/calibration':self.send_json(405,{'error':'read_only'});return
        try:
            size=int(self.headers.get('Content-Length','0'))
            if not 0<size<=1024:raise ValueError('invalid_size')
            request=json.loads(self.rfile.read(size))
            if not isinstance(request,dict):raise ValueError('invalid_request')
            with self.server.calibration_lock:
                result=calibrate(Path(self.server.snapshot_path).parent/'calibration.json',self.server.snapshot_path,request)
            self.send_json(200,{'schema_version':1,'calibration':result})
        except (ValueError,TypeError) as error:self.send_json(400,{'error':str(error)})
        except OSError:self.send_json(500,{'error':'storage_unavailable'})


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--config', default='/etc/glass-energy/server.json')
    args = parser.parse_args()
    config = json.loads(Path(args.config).read_text())
    if len(config['token']) < 32:
        raise SystemExit('token must be at least 32 characters')
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.minimum_version = ssl.TLSVersion.TLSv1_2
    context.load_cert_chain(config['cert'], config['key'])
    server = Server((config.get('bind', '0.0.0.0'), config.get('port', 42721)), Handler,
                    token=config['token'], snapshot_path=config.get('snapshot', '/var/lib/glass-energy/snapshot.json'))
    # Handshake timeout applies before header processing as well.
    # Wrap accepted sockets individually, not the listening socket, so a slow TLS
    # handshake cannot hold the single accept loop indefinitely.
    plain_get_request = server.get_request
    def get_tls_request():
        sock, peer = plain_get_request()
        try:
            return context.wrap_socket(sock, server_side=True, do_handshake_on_connect=False), peer
        except (ssl.SSLError, OSError):
            sock.close(); raise
    server.get_request = get_tls_request
    print('HTTPS API listening on port', config.get('port', 42721), flush=True)
    server.serve_forever()

if __name__ == '__main__':
    main()
