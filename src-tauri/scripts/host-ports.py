import http.client
import ipaddress
import json
import os
import socket
import struct
import subprocess
import sys
from contextlib import closing


class Engine(http.client.HTTPConnection):
    def connect(self):
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.settimeout(4)
        self.sock.connect('/var/run/docker.sock')


def read(connection, api, path, missing=False):
    connection.request('GET', '/v' + api + path)
    response = connection.getresponse()
    data = response.read(8 * 1024 * 1024 + 1)
    if response.status == 404 and missing:
        return None
    if response.status != 200 or len(data) > 8 * 1024 * 1024:
        raise RuntimeError('Docker port query failed')
    return json.loads(data)


def published(connection, api):
    for item in read(connection, api, '/containers/json'):
        if not any(port.get('PublicPort', 0) for port in item.get('Ports') or []):
            continue
        key = item['Id']
        if len(key) != 64 or any(ch not in '0123456789abcdef' for ch in key):
            raise RuntimeError('Invalid container ID')
        container = read(connection, api, '/containers/' + key + '/json', missing=True)
        if not container or container['State']['Status'] != 'running':
            continue
        config = container['HostConfig']
        if config['NetworkMode'] == 'host' or config['NetworkMode'].startswith('container:'):
            continue
        for target, bindings in (container['NetworkSettings']['Ports'] or {}).items():
            private, protocol = target.split('/')
            for actual in bindings or []:
                host_port = actual.get('HostPort')
                if not isinstance(host_port, str) or not host_port.isdecimal():
                    continue
                port = int(host_port)
                address = ipaddress.ip_address(actual['HostIp'])
                expected = (config.get('PortBindings') or {}).get(target) or []
                approved = any(
                    (binding['HostPort'] in ('', '0', str(port)))
                    and (not binding['HostIp'] or ipaddress.ip_address(binding['HostIp']) == address)
                    for binding in expected
                )
                if 0 < port < 65536 and (approved or (not expected and config.get('PublishAllPorts', False))):
                    yield dict(container=container['Name'].lstrip('/'), containerId=key,
                               guestAddress=str(address), port=port,
                               containerPort=int(private), protocol=protocol)


def topology():
    tool = next((path for path in ('/usr/lib/wsl/wslinfo', '/usr/bin/wslinfo') if os.path.isfile(path)), None)
    if not tool:
        return dict(mode='unknown')
    try:
        mode = subprocess.check_output([tool, '--networking-mode'], timeout=2).decode().strip().lower()
    except (OSError, subprocess.SubprocessError, UnicodeError):
        return dict(mode='unknown')
    if mode != 'nat':
        return dict(mode=mode if mode in ('mirrored', 'virtioproxy', 'none', 'bridged') else 'unknown')
    import fcntl

    routes = []
    with open('/proc/net/route', encoding='ascii') as routing:
        next(routing, None)
        for line in routing:
            device, destination, gateway, flags, _, _, metric, mask, *_ = line.split()
            if destination == mask == '00000000' and int(flags, 16) & 3 == 3:
                routes.append((int(metric), device, gateway))
    if not routes:
        return dict(mode=mode)
    _, device, gateway = min(routes)
    query = struct.pack('256s', device.encode('ascii'))
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as fd:
            interface = fcntl.ioctl(fd, 0x8915, query)
    except OSError:
        return dict(mode=mode)
    return dict(mode=mode, guest=socket.inet_ntoa(interface[20:24]),
                gateway=socket.inet_ntoa(struct.pack('<I', int(gateway, 16))))


def main(api, expected_engine):
    with closing(Engine('localhost')) as connection:
        if read(connection, api, '/info')['ID'] != expected_engine:
            raise RuntimeError('Docker engine identity changed')
        result = list(published(connection, api))
    print(json.dumps(dict(topology(), ports=result)))


if __name__ == '__main__':
    main(*sys.argv[1:])
