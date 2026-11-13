import json
import os
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

@unittest.skipUnless(os.environ.get('COLLECTOR_BIN'),'Rust binary supplied by CI')
class Ingestion(unittest.TestCase):
    def test_history_and_timestamp_never_advance_without_a_new_valid_observation(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp);source=root/'input.json'
            words=[3,0,0,0,2300,22,5000,385,0,2300,17,5000,362,391,263,65534,65058,3706,270,0,0,0,0,0,9,24,28,23,82,0,96,65534,0,0]
            registers={str(201+i):v for i,v in enumerate(words)}
            def write(ts,raw=registers):
                (root/'input.tmp').write_text(json.dumps({'schema_version':1,'timestamp':ts,'registers':raw}))
                os.replace(root/'input.tmp',source)
            def launch():
                return subprocess.Popen([os.environ['COLLECTOR_BIN'],'--data-dir',tmp,'--observation-file',str(source)],stdout=subprocess.DEVNULL)
            def snapshot():return json.loads((root/'snapshot.json').read_text())
            def wait(check):
                end=time.monotonic()+3
                while time.monotonic()<end:
                    try:
                        if check():return
                    except (OSError,ValueError):pass
                    time.sleep(.05)
                self.fail('expected snapshot state not reached')
            process=launch()
            try:
                ts=time.time();write(ts);wait(lambda:snapshot().get('connected'))
                self.assertEqual(snapshot()['timestamp'],ts)
                file=next(root.glob('telemetry-*.jsonl'));original=file.read_bytes()
                time.sleep(.6);self.assertEqual(file.read_bytes(),original)
                write(time.time()+600);wait(lambda:not snapshot()['connected'])
                self.assertEqual(snapshot()['timestamp'],ts);self.assertEqual(file.read_bytes(),original)
                write(time.time(),{'201':3});time.sleep(.35)
                self.assertFalse(snapshot()['connected']);self.assertEqual(file.read_bytes(),original)
                ts2=time.time();write(ts2);wait(lambda:snapshot().get('timestamp')==ts2)
                process.terminate();process.wait(timeout=3)
                process=launch();wait(lambda:not snapshot()['connected'])
                self.assertEqual(snapshot()['timestamp'],ts2)
            finally:process.terminate();process.wait(timeout=3)

if __name__=='__main__':unittest.main()
