import os, signal, sys, time

wanted = {b'DOCKSLATE_TERMINAL=' + value.encode('ascii') for value in sys.argv[1:]}

def session(pid):
    try:
        with open('/proc/%d/stat' % pid, 'rb') as stat:
            fields = stat.read().rsplit(b') ', 1)[1].split()
        return int(fields[3]), fields[19]
    except (OSError, IndexError, ValueError):
        return None

pids = [int(name) for name in os.listdir('/proc') if name.isdigit()]
leaders = {}
for pid in pids:
    current = session(pid)
    if current is None or current[0] != pid:
        continue
    try:
        with open('/proc/%d/environ' % pid, 'rb') as environ:
            if wanted.intersection(environ.read().split(b'\0')):
                leaders[pid] = current
    except OSError:
        pass

members = [pid for pid in pids if (session(pid) or (0,))[0] in leaders and pid not in leaders]
for pid in members + list(leaders):
    for number in (signal.SIGHUP, signal.SIGCONT):
        try:
            os.kill(pid, number)
        except OSError:
            pass
deadline = time.monotonic() + 2
while time.monotonic() < deadline and any(session(pid) == value for pid, value in leaders.items()):
    time.sleep(0.05)
for pid, value in leaders.items():
    if session(pid) == value:
        try:
            os.kill(pid, signal.SIGKILL)
        except OSError:
            pass
