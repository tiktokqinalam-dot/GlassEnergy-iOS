"""Test the real Rust client against a local TLS endpoint, using no user secrets."""
import base64,hashlib,http.server,json,pathlib,ssl,subprocess,tempfile,threading,unittest
ROOT=pathlib.Path(__file__).resolve().parents[1]
class TLSTests(unittest.TestCase):
 def test_pinning_before_auth_wrong_key_and_redirect(self):
  with tempfile.TemporaryDirectory() as folder:
   d=pathlib.Path(folder);cert=d/'cert';key=d/'key'
   subprocess.run(['openssl','req','-x509','-newkey','rsa:2048','-nodes','-days','1','-subj','/CN=localhost','-keyout',str(key),'-out',str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
   observed=[];mode=['ok']
   class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self,*a):pass
    def do_GET(self):
     observed.append(self.headers.get('Authorization'))
     if mode[0]=='redirect':self.send_response(302);self.send_header('Location','https://example.invalid/');self.end_headers();return
     if observed[-1]!='Bearer '+'a'*43:self.send_response(401);self.end_headers();return
     if mode[0] in ('history','bad-history'):
      points=[{'ts':1000,'load':400,'pv':0,'grid':0,'battery':-500,'voltage':26.1,'soc':80},{'ts':5000,'load':400,'pv':0,'grid':0,'battery':-500,'voltage':25.9,'soc':90}]
      if mode[0]=='bad-history':points.reverse()
      body=json.dumps({'schema_version':1,'resolution_seconds':216,'samples':points,'calibration':[]}).encode()
      self.send_response(200);self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body);return
     body=json.dumps({'schema_version' :1,'timestamp':None,'connected':False,'fresh':False,'values':{},'forecast':None}).encode()
     self.send_response(200);self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
   server=http.server.ThreadingHTTPServer(('127.0.0.1',0),Handler);ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);ctx.load_cert_chain(cert,key);server.socket=ctx.wrap_socket(server.socket,server_side=True)
   thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
   config={'url':f'https://127.0.0.1:{server.server_port}/v1/snapshot','token':'a'*43,'certificateSHA256':hashlib.sha256(ssl.PEM_cert_to_DER_cert(cert.read_text())).hexdigest(),'enabled':True}
   def call(c,args=()):
    code='GLASS1.'+base64.urlsafe_b64encode(json.dumps(c).encode()).decode().rstrip('=')
    return subprocess.run([str(ROOT/'target/debug/examples/cloud_check'),*args],input=code+'\n',text=True,capture_output=True,timeout=15)
   try:
    success=call(config);self.assertEqual(success.returncode,0,success.stderr);self.assertEqual(len(observed),1)
    wrong=dict(config,certificateSHA256='0'*64);self.assertNotEqual(call(wrong).returncode,0);self.assertEqual(len(observed),1,'wrong pin must fail before Authorization is sent')
    self.assertNotEqual(call(dict(config,token='b'*43)).returncode,0)
    mode[0]='redirect';self.assertNotEqual(call(config).returncode,0)
    mode[0]='history';result=call(config,['--history']);self.assertEqual(result.returncode,0,result.stderr);self.assertEqual(json.loads(result.stdout)['samples'],2)
    mode[0]='bad-history';self.assertNotEqual(call(config,['--history']).returncode,0)
   finally:server.shutdown();server.server_close()
if __name__=='__main__':unittest.main(verbosity=2)
