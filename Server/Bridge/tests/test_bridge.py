import asyncio
import contextlib
import importlib.util
import json
import struct
import tempfile
import unittest
from pathlib import Path

spec=importlib.util.spec_from_file_location('bridge',Path(__file__).parents[1]/'server/bridge.py')
b=importlib.util.module_from_spec(spec);spec.loader.exec_module(b)

def response(words, address=1):
    raw=bytes([address,3,len(words)*2])+b''.join(struct.pack('>H',v) for v in words)
    return raw+struct.pack('<H',b.crc(raw))

class Framing(unittest.IsolatedAsyncioTestCase):
    async def test_fragmented_response_retains_all_bytes(self):
        reader=asyncio.StreamReader();raw=response(list(range(34)))
        async def feed():
            for x in raw:
                reader.feed_data(bytes([x]));await asyncio.sleep(0)
        task=asyncio.create_task(feed())
        self.assertEqual(await b.message(reader,True),raw);await task

    async def test_bad_crc_is_never_observation(self):
        reader=asyncio.StreamReader();reader.feed_data(response([1])[:-1]+b'\0')
        with self.assertRaises(ValueError):await b.message(reader,True)

    async def test_coalesced_frames_do_not_merge(self):
        reader=asyncio.StreamReader();a=b'AT+DTUPN:TEST123456\r\n';c=response([1])
        reader.feed_data(a+c)
        self.assertEqual(await b.message(reader,True),a)
        self.assertEqual(await b.message(reader,True),c)

    async def test_unknown_wire_fails_closed(self):
        reader=asyncio.StreamReader();reader.feed_data(b'\x01\x42garbage')
        with self.assertRaises(ValueError):await b.message(reader,True)

    def test_write_echo_is_valid_response_and_reads_check_count(self):
        raw=b'\x01\x06\x00\x10\x00\x01';raw+=struct.pack('<H',b.crc(raw))
        self.assertTrue(b.matches(raw,raw))
        self.assertFalse(b.matches(b.read_request(201,34),response([1])))
        self.assertFalse(b.matches(b'AT+HTBT?\r\n',b'AT+HTBT?\r\n'))

    def test_only_exact_original_endpoint_is_aliased(self):
        cfg={'original_endpoint':'dtu_ess.eybond.com,18899,TCP','bridge_endpoint':'server.example,18899,TCP'}
        q=b'AT+CLDSRVHOST1=dtu_ess.eybond.com,18899,TCP\r\n'
        self.assertEqual(b.routed_request(q,cfg),b'AT+CLDSRVHOST1=server.example,18899,TCP\r\n')
        q=b'AT+UART=9600,8,1,N\r\n';self.assertEqual(b.routed_request(q,cfg),q)


class Integration(unittest.IsolatedAsyncioTestCase):
    async def test_smartess_and_own_poll_share_one_ordered_stream(self):
        with tempfile.TemporaryDirectory() as tmp:
            seen=[];cloud_done=asyncio.Event();own_seen=asyncio.Event()
            async def cloud(reader,writer):
                try:
                    for query,expected in [
                        (b'AT+DTUPN?\r\n',b'AT+DTUPN:TEST123456\r\n'),
                        (b'AT+CLDSRVHOST1?\r\n',b'AT+CLDSRVHOST1:dtu_ess.eybond.com,18899,TCP\r\n'),
                        (b.read_request(184,1),response([1])),
                        (b.read_request(201,34),response(list(range(34))))]:
                        await b.send(writer,query);self.assertEqual(await b.message(reader,True),expected)
                    await own_seen.wait()
                    # Arrives while our live request owns the module socket.
                    await b.send(writer,b.read_request(100,1))
                    self.assertEqual(await b.message(reader,True),response([777]))
                    # A legitimate manufacturer FC06 echo must release ownership.
                    q=b'\x01\x06\x00\x10\x00\x01';q+=struct.pack('<H',b.crc(q))
                    await b.send(writer,q);self.assertEqual(await b.message(reader,True),q)
                    # Our 68-byte live reply must never leak into the cloud socket.
                    with self.assertRaises(asyncio.TimeoutError):
                        await asyncio.wait_for(reader.read(1),.25)
                    cloud_done.set();await reader.read()
                finally:await b.close(writer)
            upstream=await asyncio.start_server(cloud,'127.0.0.1',0)
            cfg={'pn':'TEST123456','upstream_host':'127.0.0.1','upstream_port':upstream.sockets[0].getsockname()[1],
                'original_endpoint':'dtu_ess.eybond.com,18899,TCP','bridge_endpoint':'server.example,18899,TCP',
                'health_file':tmp+'/health.json','observation_file':tmp+'/observation.json','poll_seconds':.1}
            bridge=b.Bridge(cfg);gateway=await asyncio.start_server(bridge.handle,'127.0.0.1',0)
            reader,writer=await asyncio.open_connection('127.0.0.1',gateway.sockets[0].getsockname()[1])
            async def module():
                try:
                    while True:
                        q=await b.message(reader);seen.append(q)
                        if q==b'AT+DTUPN?\r\n':r=b'AT+DTUPN:TEST123456\r\n'
                        elif q==b'AT+CLDSRVHOST1?\r\n':r=b'AT+CLDSRVHOST1:server.example,18899,TCP\r\n'
                        elif q.startswith(b'\x01\x06'):r=q
                        elif q==b.read_request(184,1):r=response([1])
                        elif q==b.read_request(100,1):r=response([777])
                        elif q==b.read_request(201,34):
                            if seen.count(b.read_request(201,34)) >= 2:own_seen.set()
                            await asyncio.sleep(.12);r=response(list(range(34)))
                        else:raise AssertionError(q.hex())
                        # Fragment every response so TCP boundaries cannot be assumed.
                        for offset in range(0,len(r),3):await b.send(writer,r[offset:offset+3])
                except asyncio.IncompleteReadError:pass
            task=asyncio.create_task(module())
            try:
                await asyncio.wait_for(cloud_done.wait(),5)
                row=json.loads(Path(cfg['observation_file']).read_text())
                self.assertEqual(len(row['registers']),34);self.assertEqual(row['registers']['234'],33)
                self.assertTrue(bridge.health['protocol_verified'])
                self.assertGreater(bridge.health['last_cloud_measurement_at'],0)
                self.assertIn(b.read_request(100,1),seen)
            finally:
                await b.close(writer);task.cancel();await asyncio.gather(task,return_exceptions=True)
                gateway.close();upstream.close();await gateway.wait_closed();await upstream.wait_closed()

    async def test_own_timeout_closes_ambiguous_socket_without_fake_measurement(self):
        with tempfile.TemporaryDirectory() as tmp:
            async def cloud(reader,writer):
                try:
                    await b.send(writer,b.read_request(184,1))
                    await b.message(reader,True)
                    await reader.read()
                finally:await b.close(writer)
            upstream=await asyncio.start_server(cloud,'127.0.0.1',0)
            cfg={'pn':'TEST123456','upstream_host':'127.0.0.1','upstream_port':upstream.sockets[0].getsockname()[1],
                 'original_endpoint':'dtu_ess.eybond.com,18899,TCP','bridge_endpoint':'server.example,18899,TCP',
                 'health_file':tmp+'/health.json','observation_file':tmp+'/observation.json','poll_seconds':.01,'own_timeout':.15}
            bridge=b.Bridge(cfg);gateway=await asyncio.start_server(bridge.handle,'127.0.0.1',0)
            reader,writer=await asyncio.open_connection('127.0.0.1',gateway.sockets[0].getsockname()[1])
            try:
                self.assertEqual(await b.message(reader),b'AT+DTUPN?\r\n')
                await b.send(writer,b'AT+DTUPN:TEST123456\r\n')
                for _ in range(2):
                    self.assertEqual(await b.message(reader),b.read_request(184,1))
                    await b.send(writer,response([1]))
                self.assertEqual(await asyncio.wait_for(b.message(reader),2),b.read_request(201,34))
                self.assertEqual(await asyncio.wait_for(reader.read(),1),b'')
                self.assertFalse(Path(cfg['observation_file']).exists())
            finally:
                await b.close(writer);gateway.close();upstream.close()
                await gateway.wait_closed();await upstream.wait_closed()

    async def test_wrong_identity_cannot_replace_session_or_create_snapshot(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg={'pn':'TEST123456','health_file':tmp+'/health.json','observation_file':tmp+'/observation.json'}
            bridge=b.Bridge(cfg);server=await asyncio.start_server(bridge.handle,'127.0.0.1',0)
            reader,writer=await asyncio.open_connection('127.0.0.1',server.sockets[0].getsockname()[1])
            self.assertEqual(await b.message(reader),b'AT+DTUPN?\r\n')
            await b.send(writer,b'AT+DTUPN:WRONG123456\r\n')
            self.assertEqual(await asyncio.wait_for(reader.read(),1),b'')
            self.assertFalse(bridge.active);self.assertFalse(Path(cfg['observation_file']).exists())
            await b.close(writer);server.close();await server.wait_closed()

if __name__=='__main__':unittest.main()
