import type { Container } from './api';

type Port = NonNullable<Container['publishedPorts']>[number];
const databasePorts = new Set([1433, 1521, 3306, 5432, 5672, 6379, 6380, 9042, 11211, 27017, 27018, 27019]);
const loopback = (ip: string) => ip === '::1' || ip.startsWith('127.');
const anyAddress = (ip: string) => !ip || ip === '0.0.0.0' || ip === '::';
export const webPort = (port: Port) => port.protocol === 'tcp' && !databasePorts.has(port.privatePort);
export function portAddress(port: Port): string {
  const host = anyAddress(port.ip) || port.ip === '::1' ? '127.0.0.1' : port.ip;
  return `${host.includes(':') ? `[${host}]` : host}:${port.publicPort}`;
}
export const portScope = (port: Port) => loopback(port.ip) ? '이 PC에서만 접속' : anyAddress(port.ip) ? '다른 기기 접속 허용 설정' : '지정한 주소로만 접속';
export const unpublishedPorts = (container: Container) => [...new Set(container.ports.split(', ').filter(port => port && !port.includes('→') && /^\d/.test(port)))]
  .filter(port => !container.publishedPorts?.some(value => `${value.privatePort}/${value.protocol}` === port));
export function connectionAddress(port: Port): string {
  const address = portAddress(port);
  return [27017, 27018, 27019].includes(port.privatePort) && port.protocol === 'tcp' ? `mongodb://${address}/` : address;
}
