import base64, hashlib, importlib.util, json, os, pathlib, socket, ssl, struct, subprocess, tempfile, threading, time, unittest, urllib.error, urllib.request
ROOT=pathlib.Path(__file__).resolve().parents[1]
spec=importlib.util.spec_from_file_location('energy_api',ROOT/'server/api.py');api=importlib.util.module_from_spec(spec);spec.loader.exec_module(api)

def free_port():
    with socket.socket() as s:s.bind(('127.0.0.1',0));return s.getsockname()[1]
def crc(b):
    c=0xffff
    for x in b:
        c ^= x
        for _ in range(8):c=(c>>1)^(0xa001 if c&1 else 0)
    return c

def exact(s,n):
    b=b''
    while len(b)<n:
        part=s.recv(n-len(b))
        if not part:raise EOFError()
        b+=part
    return b

def wait(predicate, seconds=8):
    end=time.monotonic()+seconds
    while time.monotonic()<end:
        try:
            result=predicate()
            if result:return result
        except (OSError,ValueError):pass
        time.sleep(.05)
    raise AssertionError('condition timed out')

class ServerTests(unittest.TestCase):
    def test_snapshot_age_and_waiting(self):
        with tempfile.TemporaryDirectory() as d:
            p=pathlib.Path(d)/'snapshot.json'
            self.assertIsNone(api.snapshot(p)['timestamp'])
            p.write_text(json.dumps({'timestamp':1000,'connected':True,'values':{'output_power':397}}))
            self.assertTrue(api.snapshot(p,lambda:1010)['fresh'])
            self.assertFalse(api.snapshot(p,lambda:1100)['fresh'])
            self.assertEqual(api.snapshot(p,lambda:1100)['timestamp'],1000)
            p.write_text('{broken');self.assertFalse(api.snapshot(p)['fresh'])
    def test_auth_readonly_and_no_stale_fabrication(self):
        with tempfile.TemporaryDirectory() as d:
            path=pathlib.Path(d)/'snapshot.json';path.write_text(json.dumps({'timestamp':10,'connected':False,'values':{'output_power':20}}))
            server=api.Server(('127.0.0.1',0),api.Handler,token='x'*43,snapshot_path=path)
            thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
            url='http://127.0.0.1:'+str(server.server_port)
            try:
                with self.assertRaises(urllib.error.HTTPError) as error:urllib.request.urlopen(url+'/v1/snapshot')
                self.assertEqual(error.exception.code,401)
                request=urllib.request.Request(url+'/v1/snapshot',headers={'Authorization':'Bearer '+'x'*43})
                with urllib.request.urlopen(request) as response:
                    data=json.load(response);self.assertFalse(data['fresh']);self.assertEqual(data['timestamp'],10);self.assertEqual(response.headers['Cache-Control'],'no-store')
                with self.assertRaises(urllib.error.HTTPError) as error:urllib.request.urlopen(urllib.request.Request(url+'/v1/snapshot',data=b'{}'))
                self.assertEqual(error.exception.code,405)
            finally:server.shutdown();server.server_close()
    def test_https_process_and_certificate(self):
        with tempfile.TemporaryDirectory() as d:
            d=pathlib.Path(d);port=free_port();cert=d/'cert.pem';key=d/'key.pem'
            subprocess.run(['openssl','req','-x509','-newkey','rsa:2048','-nodes','-days','1','-subj','/CN=localhost','-addext','subjectAltName=IP:127.0.0.1','-keyout',str(key),'-out',str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
            config={'bind':'127.0.0.1','port':port,'token':'a'*43,'cert':str(cert),'key':str(key),'snapshot':str(d/'snapshot.json')}
            (d/'config.json').write_text(json.dumps(config))
            process=subprocess.Popen(['python3',str(ROOT/'server/api.py'),'--config',str(d/'config.json')],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
            try:
                context=ssl.create_default_context(cafile=str(cert))
                def call():
                    req=urllib.request.Request(f'https://127.0.0.1:{port}/v1/snapshot',headers={'Authorization':'Bearer '+'a'*43})
                    with urllib.request.urlopen(req,context=context,timeout=1) as r:return json.load(r)
                data=wait(call);self.assertFalse(data['fresh'])
                with socket.create_connection(('127.0.0.1',port)) as raw:
                    with context.wrap_socket(raw,server_hostname='127.0.0.1') as tls:
                        expected=hashlib.sha256(ssl.PEM_cert_to_DER_cert(cert.read_text())).hexdigest()
                        self.assertEqual(hashlib.sha256(tls.getpeercert(binary_form=True)).hexdigest(),expected)
            finally:process.terminate();process.wait(timeout=5)
    def test_collector_fragmentation_disconnect_reconnect_and_retention(self):
        collector=pathlib.Path(os.environ['ENERGY_COLLECTOR']).resolve()
        with tempfile.TemporaryDirectory() as d:
            d=pathlib.Path(d);port=free_port();snapshot=d/'snapshot.json';day=int(time.time()/86400)
            old=d/f'telemetry-{day-9}.jsonl';old.write_text('');keep=d/'unrelated.jsonl';keep.write_text('keep')
            log=(d/'log').open('w')
            process=subprocess.Popen([str(collector),'--bind',f'127.0.0.1:{port}','--data-dir',str(d),'--pn','EMULATOR'],stdout=log,stderr=log)
            def logger():
                s=wait(lambda:socket.create_connection(('127.0.0.1',port),timeout=1));s.settimeout(10)
                self.assertEqual(exact(s,11),b'AT+DTUPN?\r\n')
                s.sendall(b'AT+DT');s.sendall(b'UPN:EMULATOR\r\n')
                for address,count in [(184,1),(201,34)]:
                    request=exact(s,8);self.assertEqual(crc(request),0);self.assertEqual(struct.unpack('>HH',request[2:6]),(address,count))
                    values={184:1,213:397,215:261,217:65025,229:26}
                    body=bytes([1,3,count*2])+b''.join(struct.pack('>H',values.get(n,0)) for n in range(address,address+count))
                    frame=body+struct.pack('<H',crc(body));s.sendall(frame[:2]);s.sendall(frame[2:9]);s.sendall(frame[9:])
                return s
            try:
                s=logger();data=wait(lambda:json.loads(snapshot.read_text()))
                self.assertEqual(data['values']['battery_average_power'],-511)
                self.assertEqual(data['values']['battery_voltage'],26.1)
                self.assertIsNotNone(data['forecast']);self.assertFalse(old.exists());self.assertTrue(keep.exists())
                timestamp=data['timestamp'];s.close()
                wait(lambda:not json.loads(snapshot.read_text())['connected'],seconds=12)
                self.assertAlmostEqual(json.loads(snapshot.read_text())['timestamp'],timestamp,places=5)
                s=logger();wait(lambda:json.loads(snapshot.read_text())['timestamp']>timestamp,seconds=12);s.close()
                self.assertIsNone(process.poll())
            finally:process.terminate();process.wait(timeout=5);log.close()

if __name__=='__main__':unittest.main(verbosity=2)
