#!/usr/bin/env python3
"""Read-only pinned-TLS snapshot API. No remote configuration or inverter commands."""
import argparse, hashlib, hmac, json, math, socket, ssl, threading, time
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


class Server(ThreadingMixIn, HTTPServer):
    daemon_threads = True
    request_queue_size = 16
    def __init__(self, address, handler, *, token, snapshot_path):
        self.token, self.snapshot_path = token, snapshot_path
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
    def do_GET(self):
        if self.path == '/health':
            self.send_json(200, {'ok': True}); return
        authorization = self.headers.get('Authorization', '')
        if not hmac.compare_digest(authorization.encode(), ('Bearer '+self.server.token).encode()):
            self.send_json(401, {'error': 'unauthorized'}); return
        if self.path != '/v1/snapshot':
            self.send_json(404, {'error': 'not_found'}); return
        self.send_json(200, snapshot(self.server.snapshot_path))
    def do_POST(self):
        self.send_json(405, {'error': 'read_only'})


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
