"""SmartESS AT/RTU bridge: one ordered owner for every module request.

No inverter write is generated here. Existing SmartESS requests are relayed;
the only generated inverter requests are Protocol-1 identification and live reads.
Unknown framing and ambiguous timeouts close the session instead of guessing.
"""
import asyncio
import contextlib
import json
import logging
import os
import re
import struct
import time
from pathlib import Path

LOG = logging.getLogger('glass-energy-bridge')
MAX_FRAME = 2048


def crc(data):
    value = 0xffff
    for byte in data:
        value ^= byte
        for _ in range(8):
            value = (value >> 1) ^ (0xa001 if value & 1 else 0)
    return value


def checked(frame):
    if len(frame) < 5 or crc(frame[:-2]) != int.from_bytes(frame[-2:], 'little'):
        raise ValueError('invalid_modbus_crc')
    return frame


def read_request(start, count):
    data = struct.pack('>BBHH', 1, 3, start, count)
    return data + struct.pack('<H', crc(data))


async def message(reader, response=False):
    prefix = await reader.readexactly(2)
    if prefix == b'\r\n':
        return await message(reader, response)
    if prefix == b'AT':
        rest = await reader.readuntil(b'\n')
        frame = prefix + rest
        if len(frame) > MAX_FRAME or not frame.startswith(b'AT+') or not frame.endswith(b'\r\n'):
            raise ValueError('invalid_at_frame')
        return frame
    address, function = prefix
    if not 1 <= address <= 247:
        raise ValueError('unknown_wire_address')
    if response and function & 0x80:
        return checked(prefix + await reader.readexactly(3))
    if function in (3, 4):
        if response:
            size = await reader.readexactly(1)
            if size[0] == 0 or size[0] > 250 or size[0] % 2:
                raise ValueError('invalid_modbus_length')
            return checked(prefix + size + await reader.readexactly(size[0] + 2))
        return checked(prefix + await reader.readexactly(6))
    if function == 6 or (function == 16 and response):
        return checked(prefix + await reader.readexactly(6))
    if function == 16:
        header = await reader.readexactly(5)
        if not 1 <= header[4] <= 246:
            raise ValueError('invalid_write_length')
        return checked(prefix + header + await reader.readexactly(header[4] + 2))
    raise ValueError('unsupported_wire_function')


def at_name(frame):
    match = re.match(rb'AT\+([A-Z][A-Z0-9]{0,31})(?:[?:=]|\r)', frame)
    return match[1] if match else None


def matches(request, reply):
    if request.startswith(b'AT+'):
        return at_name(request) == at_name(reply) and reply != request
    if reply[:1] != request[:1] or reply[1] not in (request[1], request[1] | 128):
        return False
    if reply[1] & 128:
        return True
    if request[1] in (3, 4):
        return reply[2] == int.from_bytes(request[4:6], 'big') * 2
    return reply[:6] == request[:6]


def endpoint_alias(request, reply, config):
    # Let the manufacturer see its original endpoint on readback. Its routine
    # refresh of that SAME endpoint must keep the user's explicit bridge route.
    if request == b'AT+CLDSRVHOST1?\r\n' and reply.startswith(b'AT+CLDSRVHOST1:'):
        return b'AT+CLDSRVHOST1:' + config['original_endpoint'].encode('ascii') + b'\r\n'
    return reply


def routed_request(request, config):
    original = b'AT+CLDSRVHOST1=' + config['original_endpoint'].encode('ascii') + b'\r\n'
    if request == original:
        return b'AT+CLDSRVHOST1=' + config['bridge_endpoint'].encode('ascii') + b'\r\n'
    return request


def atomic_json(path, value):
    path = Path(path)
    temporary = path.with_suffix(path.suffix + '.tmp')
    temporary.write_text(json.dumps(value, separators=(',', ':')))
    os.chmod(temporary, 0o640)
    os.replace(temporary, path)


async def send(writer, frame):
    writer.write(frame)
    await asyncio.wait_for(writer.drain(), 5)


async def close(writer):
    writer.close()
    with contextlib.suppress(Exception):
        await asyncio.wait_for(writer.wait_closed(), 2)


class Bridge:
    def __init__(self, config):
        self.config = config
        self.active = False
        self.identifying = 0
        self.health = {'schema_version': 1, 'connected': False}

    def status(self, **fields):
        self.health.update(fields)
        self.health['updated_at'] = time.time()
        atomic_json(self.config['health_file'], self.health)

    async def handle(self, reader, writer):
        if self.identifying >= 4:
            await close(writer)
            return
        self.identifying += 1
        cloud = None
        tasks = []
        claimed = False
        try:
            await send(writer, b'AT+DTUPN?\r\n')
            async def identify():
                while True:
                    identity = await message(reader, True)
                    if identity == b'AT+DTUPN?\r\n':
                        continue
                    if identity != ('AT+DTUPN:' + self.config['pn'] + '\r\n').encode('ascii'):
                        raise ValueError('different_or_invalid_identity')
                    return
            await asyncio.wait_for(identify(), 8)
            if self.active:
                raise ValueError('verified_session_already_active')
            self.active = claimed = True
            # One physical session at a time; a scanner cannot replace it.
            cloud_reader, cloud = await asyncio.wait_for(asyncio.open_connection(
                self.config['upstream_host'], self.config['upstream_port'], limit=MAX_FRAME), 12)
            self.status(connected=True, cloud_connected=True, protocol_verified=False)
            LOG.info('BRIDGE_SESSION_STARTED verified_identity cloud_connected')
            events = asyncio.Queue(maxsize=64)

            async def pump(source, side):
                try:
                    while True:
                        frame = await message(source, side == 'module')
                        await events.put((side, frame))
                except Exception as error:
                    await events.put(('error', error))

            tasks = [asyncio.create_task(pump(reader, 'module')),
                     asyncio.create_task(pump(cloud_reader, 'cloud'))]
            queue = []
            pending = None
            deadline = 0
            raw_ready = False
            verified = False
            disable_polls_until = 0
            interval = self.config.get("poll_seconds", 5)
            next_poll = time.monotonic() + interval
            last_traffic = time.monotonic()
            while True:
                now = time.monotonic()
                if pending and now >= deadline:
                    # Raw RTU has no transaction id. Reusing this socket could
                    # assign a late reply to another owner; force a new session.
                    raise TimeoutError('request_owner_timeout_' + pending[0])
                if not pending and queue:
                    request = queue.pop(0)
                    await send(writer, routed_request(request, self.config))
                    pending = ('cloud', request, time.time())
                    deadline = now + 15
                elif (not pending and raw_ready and now >= next_poll
                      and now >= disable_polls_until and now - last_traffic >= .4):
                    request = read_request(201, 34) if verified else read_request(184, 1)
                    await send(writer, request)
                    pending = ('own', request, time.time())
                    deadline = now + self.config.get("own_timeout", 8)
                    next_poll = now + interval
                try:
                    side, frame = await asyncio.wait_for(events.get(), .1)
                except asyncio.TimeoutError:
                    continue
                if side == 'error':
                    raise frame
                last_traffic = time.monotonic()
                if side == 'cloud':
                    if len(queue) >= 32:
                        raise ValueError('cloud_request_queue_full')
                    queue.append(frame)
                    continue
                if pending and frame.startswith(b'AT+') and frame == routed_request(pending[1], self.config):
                    # Query echo is not a response and never releases ownership.
                    if pending[0] == 'cloud':
                        await send(cloud, pending[1])
                    continue
                if not pending or not matches(routed_request(pending[1], self.config), frame):
                    # Unsolicited AT notifications remain manufacturer's traffic.
                    # Unowned RTU is ambiguous; never publish or feed a new poll.
                    if frame.startswith(b'AT+'):
                        await send(cloud, frame)
                        continue
                    raise ValueError('unowned_modbus_reply')
                owner, request, requested_at = pending
                pending = None
                if owner == 'cloud':
                    await send(cloud, endpoint_alias(request, frame, self.config))
                    self.status(last_cloud_reply_at=time.time())
                    if not request.startswith(b'AT+') and request[1] in (3, 4) and not frame[1] & 128:
                        raw_ready = True
                        start = int.from_bytes(request[2:4], 'big')
                        count = int.from_bytes(request[4:6], 'big')
                        if start <= 234 and start + count > 201:
                            self.status(last_cloud_measurement_at=time.time())
                elif frame[1] & 128:
                    disable_polls_until = time.monotonic() + 60
                    LOG.warning('OWN_READ_EXCEPTION code=%s', frame[2])
                elif request[2:4] == b'\x00\xb8':
                    verified = frame[3:5] == b'\x00\x01'
                    self.status(protocol_verified=verified)
                    if not verified:
                        disable_polls_until = time.monotonic() + 3600
                        LOG.warning('OWN_READ_DISABLED unsupported_protocol')
                else:
                    raw = {str(201+i): int.from_bytes(frame[3+i*2:5+i*2], 'big') for i in range(34)}
                    atomic_json(self.config['observation_file'], {'schema_version': 1,
                        'timestamp': requested_at, 'registers': raw})
                    self.status(last_measurement_at=requested_at, protocol_verified=True)
                    LOG.info('BRIDGE_DATA_OK')
        except Exception as error:
            # Never print frames, PN, account details or raw endpoint replies.
            LOG.warning('BRIDGE_SESSION_ENDED kind=%s', type(error).__name__)
        finally:
            self.identifying -= 1
            for task in tasks:
                task.cancel()
            if tasks:
                await asyncio.gather(*tasks, return_exceptions=True)
            if cloud:
                await close(cloud)
            await close(writer)
            if claimed:
                self.active = False
                self.status(connected=False, cloud_connected=False)


def load_config(path):
    config = json.loads(Path(path).read_text())
    if config['upstream_host'] != 'dtu_ess.eybond.com' or config['upstream_port'] != 18899:
        raise ValueError('unverified_upstream_endpoint')
    if not re.fullmatch(r'[A-Za-z0-9]{8,32}', config['pn']):
        raise ValueError('invalid_expected_identity')
    for field in ('original_endpoint', 'bridge_endpoint'):
        if not re.fullmatch(r'[A-Za-z0-9.\-]+,[0-9]{1,5},TCP', config[field]):
            raise ValueError('invalid_endpoint')
    return config


async def main(config):
    bridge = Bridge(config)
    bridge.status(connected=False, cloud_connected=False)
    server = await asyncio.start_server(bridge.handle, config.get('bind', '0.0.0.0'),
                                        config.get('port', 18899), limit=MAX_FRAME)
    LOG.info('BRIDGE_LISTENING port=%d', config.get('port', 18899))
    async with server:
        await server.serve_forever()


if __name__ == '__main__':
    import argparse
    parser = argparse.ArgumentParser()
    parser.add_argument('--config', required=True)
    args = parser.parse_args()
    logging.basicConfig(level=logging.INFO, format='%(message)s')
    asyncio.run(main(load_config(args.config)))
