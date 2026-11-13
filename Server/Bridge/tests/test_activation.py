import importlib.util
import json
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

spec=importlib.util.spec_from_file_location('activation',Path(__file__).parents[1]/'installer/activate.py')
a=importlib.util.module_from_spec(spec);spec.loader.exec_module(a)

class Socket:
    def __init__(self,data):self.data=bytearray(data);self.sent=[]
    def sendall(self,data):self.sent.append(data)
    def recv(self,size):
        if not self.data:return b''
        value=bytes(self.data[:1]);del self.data[:1];return value

class Activation(unittest.TestCase):
    def test_failed_restore_keeps_bridge_available_and_does_not_claim_success(self):
        with tempfile.TemporaryDirectory() as tmp,patch.object(a,'CONFIG',Path(tmp)/'bridge.json'):
            a.CONFIG.write_text('{}')
            with patch.object(a,'accept_module',side_effect=TimeoutError),patch.object(a,'system') as system,patch.object(a,'restore_services') as restore:
                with self.assertRaises(TimeoutError):a.rollback(None,{'pn':'TEST123456'})
                restore.assert_not_called()
                system.assert_any_call('start','glass-energy-bridge',check=False)
                self.assertTrue(a.CONFIG.exists())

    def test_query_echo_and_fragmentation_do_not_count_as_ack(self):
        s=Socket(b'AT+CLDSRVHOST1?\r\nAT+CLDSRVHOST1:dtu_ess.eybond.com,18899,TCP\r\n')
        self.assertEqual(a.query(s,'CLDSRVHOST1'),'dtu_ess.eybond.com,18899,TCP')
        s=Socket(b'AT+CLDSRVHOST1?\r\n')
        with self.assertRaises(ConnectionError):a.query(s,'CLDSRVHOST1')

    def test_negative_write_ack_and_wrong_readback_abort(self):
        s=Socket(b'AT+CLDSRVHOST1:W001\r\n')
        with self.assertRaises(ValueError):a.write_endpoint(s,'server.example,18899,TCP')
        self.assertEqual(len(s.sent),1)
        s=Socket(b'AT+CLDSRVHOST1:W000\r\nAT+CLDSRVHOST1:other.example,18899,TCP\r\n')
        with self.assertRaises(ValueError):a.write_endpoint(s,'server.example,18899,TCP')
        self.assertFalse(any(b'RESET' in frame for frame in s.sent))

    def test_reconnect_validation_needs_new_cloud_exchange_and_fresh_ingestion(self):
        with tempfile.TemporaryDirectory() as tmp,patch.object(a,'DATA',Path(tmp)):
            root=Path(tmp);now=time.time();health={'connected':True,'cloud_connected':True,'protocol_verified':True,
                'last_measurement_at':now,'last_cloud_reply_at':now-30,'last_cloud_measurement_at':now-30}
            (root/'bridge-health.json').write_text(json.dumps(health))
            (root/'snapshot.json').write_text(json.dumps({'connected':True,'timestamp':now}))
            self.assertFalse(a.healthy(now-5))
            health['last_cloud_reply_at']=now;(root/'bridge-health.json').write_text(json.dumps(health))
            self.assertFalse(a.healthy(now-5))
            health['last_cloud_measurement_at']=now;(root/'bridge-health.json').write_text(json.dumps(health))
            self.assertTrue(a.healthy(now-5))
            (root/'snapshot.json').write_text(json.dumps({'connected':True,'timestamp':now-60}))
            self.assertFalse(a.healthy(now-5))

if __name__=='__main__':unittest.main()
