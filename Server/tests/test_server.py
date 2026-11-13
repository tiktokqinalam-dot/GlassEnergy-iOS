import contextlib, base64, hashlib, importlib.util, json, os, pathlib, socket, ssl, struct, subprocess, tempfile, threading, time, unittest, urllib.error, urllib.request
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

@contextlib.contextmanager
def running_collector(extra_args=()):
    with tempfile.TemporaryDirectory() as folder:
        directory=pathlib.Path(folder);port=free_port();log=(directory/'log').open('w')
        process=subprocess.Popen([os.environ['ENERGY_COLLECTOR'],'--bind',f'127.0.0.1:{port}','--data-dir',str(directory),'--pn','EMULATOR',*extra_args],stdout=log,stderr=log)
        sockets=[]
        def connect(identity='EMULATOR',echo=False):
            stream=wait(lambda:socket.create_connection(('127.0.0.1',port),timeout=1));stream.settimeout(12);sockets.append(stream)
            if exact(stream,11)!=b'AT+DTUPN?\r\n':raise AssertionError('identity query')
            answer=f'AT+DTUPN:{identity}\r\n'.encode()
            stream.sendall((b'\r\nAT+DTUPN?\r\n' if echo else b'')+answer)
            if identity=='EMULATOR':
                request=exact(stream,8)
                if struct.unpack('>HH',request[2:6])!=(184,1):raise AssertionError('protocol query')
                frame=bytes([1,3,2,0,1]);stream.sendall(frame+struct.pack('<H',crc(frame)))
            return stream
        try:yield directory,process,connect
        finally:
            for stream in sockets:stream.close()
            process.terminate();process.wait(timeout=5);log.close()
def live_request(stream, heartbeat_events=None):
    while True:
        first=exact(stream,1)
        if first==b'A':
            if first+exact(stream,9)!=b'AT+HTBT?\r\n':raise AssertionError('heartbeat query')
            stream.sendall(b'AT+HTBT:\r\n')
            if heartbeat_events is not None:heartbeat_events.append(time.time())
            continue
        request=first+exact(stream,7)
        if crc(request)!=0 or struct.unpack('>HH',request[2:6])!=(201,34):raise AssertionError('live request')
        return
def live_frame(load=397):
    values={213:load,215:261,217:65025,229:26}
    frame=bytes([1,3,68])+b''.join(struct.pack('>H',values.get(n,0)) for n in range(201,235))
    return frame+struct.pack('<H',crc(frame))

class ServerTests(unittest.TestCase):
    def test_heartbeat_is_periodic_and_never_fabricates_measurement_time(self):
        with running_collector(('--heartbeat-seconds','1')) as (directory,process,connect):
            stream=connect();events=[];live_request(stream,events);stream.sendall(live_frame())
            path=directory/'snapshot.json';first=wait(lambda:json.loads(path.read_text()))
            live_request(stream,events) # A second acknowledged heartbeat followed by a data request.
            time.sleep(.1)
            self.assertEqual(len(events),2)
            self.assertEqual(json.loads(path.read_text())['timestamp'],first['timestamp'])
            self.assertEqual(sum(len(p.read_text().splitlines()) for p in directory.glob('telemetry-*.jsonl')),1)
            self.assertGreaterEqual((directory/'log').read_text().count('HEARTBEAT_OK'),2)
            stream.sendall(live_frame(456));wait(lambda:json.loads(path.read_text())['values']['output_power']==456)
            self.assertIsNone(process.poll())
    def test_failed_heartbeat_leaves_last_measurement_stale_instead_of_publishing_ack(self):
        with running_collector(('--heartbeat-seconds','1')) as (directory,process,connect):
            stream=connect();live_request(stream);stream.sendall(live_frame())
            path=directory/'snapshot.json';first=wait(lambda:json.loads(path.read_text()))
            self.assertEqual(exact(stream,10),b'AT+HTBT?\r\n');stream.sendall(b':R001\r\n')
            row=wait(lambda:(row if not (row:=json.loads(path.read_text()))['connected'] else None))
            self.assertEqual(row['timestamp'],first['timestamp']);self.assertIn('HEARTBEAT_FAILED',(directory/'log').read_text())
    def test_explicit_no_heartbeat_option_preserves_old_read_only_polling(self):
        with running_collector(('--no-heartbeat',)) as (directory,process,connect):
            stream=connect();request=exact(stream,8);self.assertEqual(crc(request),0)
            self.assertEqual(struct.unpack('>HH',request[2:6]),(201,34));stream.sendall(live_frame())
            wait(lambda:json.loads((directory/'snapshot.json').read_text())['connected'])
            self.assertNotIn('HEARTBEAT_OK',(directory/'log').read_text())
    def test_delayed_partial_reply_recovers_without_fake_samples(self):
        with running_collector() as (directory,process,connect):
            stream=connect();live_request(stream);stream.sendall(live_frame())
            path=directory/'snapshot.json';first=wait(lambda:json.loads(path.read_text()))
            live_request(stream);sent_at=time.time();frame=live_frame(456);stream.sendall(frame[:7])
            time.sleep(9) # Beyond the old 8-second deadline, with a partial RTU frame.
            unchanged=json.loads(path.read_text());self.assertEqual(unchanged['timestamp'],first['timestamp'])
            stream.sendall(frame[7:])
            recovered=wait(lambda:(row if (row:=json.loads(path.read_text()))['values']['output_power']==456 else None))
            self.assertTrue(recovered['connected']);self.assertLess(abs(recovered['timestamp']-sent_at),1)
            self.assertGreater(time.time()-recovered['timestamp'],8)
            self.assertIn('DATA_RESUMED',(directory/'log').read_text());self.assertIsNone(process.poll())
            self.assertEqual(sum(len(p.read_text().splitlines()) for p in directory.glob('telemetry-*.jsonl')),2)
    def test_bad_identity_cannot_interrupt_active_logger_and_verified_reconnect_can(self):
        with running_collector() as (directory,process,connect):
            old=connect();live_request(old);old.sendall(live_frame())
            path=directory/'snapshot.json';first=wait(lambda:json.loads(path.read_text()))
            live_request(old) # Leave the old connection stalled on its pending response.
            bad=connect(identity='OTHER');self.assertEqual(bad.recv(1),b'')
            unchanged=json.loads(path.read_text());self.assertTrue(unchanged['connected']);self.assertEqual(unchanged['timestamp'],first['timestamp'])
            started=time.monotonic();replacement=connect(echo=True);live_request(replacement);replacement.sendall(live_frame(555))
            recovered=wait(lambda:(row if (row:=json.loads(path.read_text()))['values']['output_power']==555 else None))
            self.assertLess(time.monotonic()-started,3);self.assertTrue(recovered['connected']);self.assertEqual(old.recv(1),b'')
            self.assertIn('CANDIDATE_REJECTED',(directory/'log').read_text());self.assertIsNone(process.poll())
    def test_bad_crc_is_never_published_as_new_measurement(self):
        with running_collector() as (directory,process,connect):
            stream=connect();live_request(stream);stream.sendall(live_frame())
            path=directory/'snapshot.json';first=wait(lambda:json.loads(path.read_text()))
            live_request(stream);frame=bytearray(live_frame(999));frame[-1]^=1;stream.sendall(frame)
            offline=wait(lambda:(row if not (row:=json.loads(path.read_text()))['connected'] else None))
            self.assertEqual(offline['timestamp'],first['timestamp']);self.assertEqual(offline['values']['output_power'],397)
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
                with self.assertRaises(urllib.error.HTTPError) as error:urllib.request.urlopen(urllib.request.Request(url+'/v1/snapshot',data=b'{}',headers={'Authorization':'Bearer '+'x'*43}))
                self.assertEqual(error.exception.code,405)
            finally:server.shutdown();server.server_close()
    def test_history_resamples_retains_gaps_and_survives_reopen(self):
        with tempfile.TemporaryDirectory() as d:
            d=pathlib.Path(d);now=200000.;rows=[]
            for ts in list(range(196400,196500,5))+list(range(199900,200000,5)):
                rows.append({'ts':ts,'load':400,'pv':0,'grid':0,'battery':-500,'voltage':26.1,'soc':80})
            (d/f'telemetry-{int(now//86400)}.jsonl').write_text('\n'.join(json.dumps(r) for r in rows)+'\n{broken\n')
            a=api.history(d,hours=1,points=100,clock=lambda:now)
            b=api.history(d,hours=1,points=100,clock=lambda:now)
            self.assertEqual(a,b);self.assertLessEqual(len(a['samples']),101)
            self.assertTrue(any(y['ts']-x['ts']>1000 for x,y in zip(a['samples'],a['samples'][1:])))
            self.assertTrue(all(x['battery']==-500 for x in a['samples']))
            self.assertLessEqual(len(api.history(d,points=100000,clock=lambda:now)['samples']),3201)
    def test_calibration_requires_confirmation_real_voltage_fresh_data_and_undo(self):
        with tempfile.TemporaryDirectory() as d:
            d=pathlib.Path(d);state=d/'snapshot.json';marks=d/'calibration.json'
            def write(voltage,ts=1000):state.write_text(json.dumps({'timestamp':ts,'connected':True,'values':{'battery_voltage':voltage}}))
            write(28.2)
            with self.assertRaises(ValueError):api.calibrate(marks,state,{'kind':'full'},lambda:1001)
            a=api.calibrate(marks,state,{'kind':'full','confirmed':True},lambda:1001)
            self.assertEqual(a[0]['voltage'],28.2)
            with self.assertRaises(ValueError):api.calibrate(marks,state,{'kind':'empty','confirmed':True},lambda:1001)
            write(23.4,2000)
            a=api.calibrate(marks,state,{'kind':'empty','confirmed':True},lambda:2001);self.assertEqual(len(a),2)
            a=api.calibrate(marks,state,{'kind':'undo','confirmed':True},lambda:2001);self.assertEqual(len(a),1)
            with self.assertRaises(ValueError):api.calibrate(marks,state,{'kind':'empty','confirmed':True},lambda:2201)
            write(26.1,2200)
            with self.assertRaises(ValueError):api.calibrate(marks,state,{'kind':'full','confirmed':True},lambda:2201)
    def test_history_and_calibration_authentication(self):
        with tempfile.TemporaryDirectory() as d:
            path=pathlib.Path(d)/'snapshot.json';path.write_text(json.dumps({'timestamp':time.time(),'connected':True,'values':{'battery_voltage':28.2}}))
            server=api.Server(('127.0.0.1',0),api.Handler,token='x'*43,snapshot_path=path)
            threading.Thread(target=server.serve_forever,daemon=True).start();base='http://127.0.0.1:'+str(server.server_port)
            try:
                for route,body in [('/v1/history',None),('/v1/calibration',b'{"kind":"full","confirmed":true}')]:
                    with self.assertRaises(urllib.error.HTTPError) as e:urllib.request.urlopen(urllib.request.Request(base+route,data=body))
                    self.assertEqual(e.exception.code,401)
                headers={'Authorization':'Bearer '+'x'*43}
                with urllib.request.urlopen(urllib.request.Request(base+'/v1/calibration',data=b'{"kind":"full","confirmed":true}',headers=headers)) as r:self.assertEqual(len(json.load(r)['calibration']),1)
                with urllib.request.urlopen(urllib.request.Request(base+'/v1/history?hours=168&points=1800',headers=headers)) as r:self.assertEqual(len(json.load(r)['calibration']),1)
                with self.assertRaises(urllib.error.HTTPError) as e:urllib.request.urlopen(urllib.request.Request(base+'/v1/history?hours=nan',headers=headers))
                self.assertEqual(e.exception.code,400)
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
            old=d/f'telemetry-{day-40}.jsonl';old.write_text('');keep=d/'unrelated.jsonl';keep.write_text('keep')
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
                    if address==184:
                        self.assertEqual(exact(s,10),b'AT+HTBT?\r\n');s.sendall(b'AT+HTBT:\r\n')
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
