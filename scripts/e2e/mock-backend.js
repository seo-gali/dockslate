(config => {
  const listeners = new Map(), callbacks = new Map();
  const state = {
    calls: [], unknown: [], streams: new Set(), terminals: new Set(), events: new Set(),
    tokens: new Set(), fail: new Set(), delay: {}, containers: [], images: [], volumes: [], networks: [],
    hostPorts: { enabled: true, exceptions: [], ports: [] },
  };
  let sequence = 0;
  const id = (prefix, index) => prefix + index.toString(16).padStart(63, '0');
  const states = ['running', 'exited', 'running', 'created', 'paused'];
  for (let index = 0; index < config.containers; index++) {
    const value = states[index % states.length];
    state.containers.push({
      id: id('c', index), name: 'service-' + index, image: id('a', index % config.images), state: value,
      status: value === 'exited' ? 'Exited (0) 2 hours ago' : value, ports: '',
      publishedPorts: index % 2 ? [] : [{ privatePort: 80, publicPort: 8000 + index, protocol: 'tcp', ip: '127.0.0.1' }],
      composeProject: index % 3 ? 'project-' + (index % 7) : null,
    });
  }
  for (let index = 0; index < config.images; index++) state.images.push({ id: id('a', index), tags: ['repo/image-' + index + ':latest'], size: 1000000 * (index + 1), containers: index % 4 ? 1 : 0, references: [], created: 1700000000 + index });
  state.volumes.push({ name: 'data', driver: 'local', scope: 'local', mountpoint: '/var/lib/docker/volumes/data', createdAt: '2026-01-01T00:00:00Z', labels: null, options: null, referenceCount: 0, activeReferences: 0, containers: [], sizeBytes: 4096, fileSupported: true });
  state.networks.push({ id: id('b', 1), name: 'app', driver: 'bridge', scope: 'local', internal: false, builtin: false, ipam: { Config: [{ Subnet: '172.20.0.0/16', Gateway: '172.20.0.1' }] }, containers: [], deletable: true, deleteBlockedReason: null });

  const engine = () => ({ state: 'connected', context: 'dockslate', endpoint: 'wsl://DockSlate/var/run/docker.sock', engine: 'moby', serverVersion: '29.1.0', apiVersion: '1.51', ownerPath: 'C:\\DockSlate\\runtime', id: 'engine-1', os: 'Ubuntu 24.04', kernel: '6.6', architecture: 'x86_64', storageDriver: 'overlayfs', cpuCount: 8, memoryTotalBytes: 16e9, dockerRootDir: '/var/lib/docker', appVersion: '0.1.37', message: 'Verified independent DockSlate Moby Engine' });
  const runtime = () => ({ state: 'running', distribution: 'DockSlate', installPath: 'C:\\DockSlate\\runtime', message: '', blockedReasons: [], retryableInstallation: false });
  const builds = () => ({ version: '0.20', selectedBuilder: 'default', builders: [{ name: 'default', driver: 'docker', current: true, nodes: [{ name: 'default', endpoint: 'default', status: 'running', version: '0.20', platforms: ['linux/amd64'] }], platforms: ['linux/amd64'] }], history: { builder: 'default', state: 'ready', records: [{ ref: 'r1', name: 'web', status: 'completed', createdAt: '2026-01-01T00:00:00Z', completedAt: '2026-01-01T00:01:00Z', totalSteps: 5, cachedSteps: 2 }], message: '' }, imported: [], transfer: null });

  const emit = (name, payload) => { for (const [eventId, entry] of listeners) if (entry.event === name) callbacks.get(entry.handler)?.({ event: name, id: eventId, payload }); };

  const read = {
    engine_status: engine, runtime_status: runtime, installer_setup_mode: () => false,
    overview: () => ({ engine: engine(), containersRunning: state.containers.filter(c => c.state === 'running').length, containersStopped: state.containers.filter(c => c.state === 'exited' || c.state === 'created').length, images: state.images.length, dockerBytes: 5e9, reclaimableBytes: 1e9 }),
    containers_list: () => state.containers.map(c => ({ ...c })), images_list: () => state.images,
    disk_usage: () => ({ imagesBytes: 4e9, containersBytes: 1e6, volumesBytes: 4096, buildCacheBytes: 2e8, reclaimableBytes: 1e9, images: [{ id: state.images[0]?.id ?? 'x', label: 'repo/image-0:latest', size: 1e6, eligible: true, reason: null }], buildCache: [], warnings: [] }),
    wsl_inventory: () => ({ status: 'ready', disks: [], runningDistributions: ['DockSlate'], admin: false, diagnostics: [] }),
    volumes_list: () => state.volumes, networks_list: () => state.networks,
  };
  const snapshot = names => Object.fromEntries(names.map(name => [name, state.fail.has(name) ? { Err: name + ' failed' } : { Ok: read[name]() }]));
  const preview = (kind, ids) => { const token = 'token-' + ++sequence; state.tokens.add(token); return { token, kind, targets: ids, impact: [], recoverable: false, expiresAt: Date.now() + 60000, estimatedBytes: null }; };
  const act = (containerId, action) => {
    const item = state.containers.find(c => c.id === containerId);
    item.state = item.status = action === 'start' || action === 'restart' || action === 'unpause' ? 'running' : action === 'pause' ? 'paused' : 'exited';
    return item;
  };

  const commands = {
    ...read,
    dashboard_snapshot: args => snapshot(Object.keys(read).filter(name => args?.includeWsl || name !== 'wsl_inventory')),
    docker_events_snapshot: () => snapshot(['engine_status', 'overview', 'containers_list', 'images_list', 'disk_usage', 'volumes_list', 'networks_list']),
    engine_events_start: args => { state.events.add(args.streamId); queueMicrotask(() => emit('docker-engine-events', { streamId: args.streamId, state: 'ready', mask: 31 })); },
    engine_events_stop: args => { state.events.delete(args.streamId); },
    containers_metrics: args => ({ samples: args.ids.map(value => ({ id: value, cpuPercent: 1.5, memoryUsageBytes: 2e7, memoryLimitBytes: 16e9, memoryPercent: 0.1, readAt: new Date().toISOString(), cpuReason: null, memoryReason: null })), engineCpuCount: 8, memoryTotalBytes: 16e9, measuredAt: Date.now() }),
    container_stats: args => commands.containers_metrics({ ids: [args.id] }).samples[0],
    container_action: args => { const item = act(args.id, args.action); return { message: 'ok', state: item.state, exitCode: 0 }; },
    containers_action: args => ({ results: args.ids.map(value => { const item = args.action.startsWith('autostart') ? state.containers.find(c => c.id === value) : act(value, args.action); return { id: value, name: item.name, outcome: 'completed', state: item.state }; }) }),
    container_project_action: args => ({ results: state.containers.filter(c => c.composeProject === args.project).map(c => ({ id: c.id, name: c.name, outcome: 'completed', state: act(c.id, args.action).state })) }),
    container_inspect: args => ({ Id: args.id, State: { Running: true }, Config: { Env: Array.from({ length: 3000 }, (_, i) => 'KEY_' + i + '=value') } }),
    container_top: () => ({ titles: ['PID', 'CMD'], processes: [['1', 'node server.js']] }),
    container_changes: () => ({ total: 1, changes: [{ path: '/tmp/a', kind: 'added' }] }),
    container_files: args => ({ path: args.path || '/', truncated: false, entries: [{ name: 'etc', path: '/etc', kind: 'directory', size: null, modifiedAt: 1700000000 }] }),
    container_program_version: () => 'v24.0.0',
    container_logs_start: args => { state.streams.add(args.streamId); setTimeout(() => emit('container-log-stream', { streamId: args.streamId, id: args.id, state: 'streaming', content: 'first line\n', reset: true, truncated: false, sequence: 0 }), 0); },
    container_logs_stop: args => { state.streams.delete(args.streamId); },
    terminal_open: () => { const sessionId = 'term-' + ++sequence; state.terminals.add(sessionId); return { sessionId }; },
    terminal_read: args => ({ bytes: args.cursor ? [] : [...new TextEncoder().encode('/ # ')], cursor: 4, truncated: false, exited: false, exitCode: null }),
    terminal_input: () => {}, terminal_resize: () => {},
    terminal_close: args => { state.terminals.delete(args.sessionId); },
    project_logs: () => ({ content: 'web | ready\n' }),
    destructive_preview: args => preview(args.request.kind, args.request.ids ?? args.request.imageIds ?? args.request.buildCacheIds ?? [args.request.project]),
    destructive_execute: args => { state.tokens.delete(args.token); return { message: 'ok', deleted: [], failed: [] }; },
    discard_preview: args => ({ discarded: state.tokens.delete(args.token) }),
    builds_snapshot: builds,
    builds_history_list: () => builds().history,
    builds_history_detail: () => ({ details: { Name: 'web' }, logs: 'done', truncated: false }),
    image_details: args => ({ id: args.id, tags: ['repo/image-0:latest'], exposedPorts: ['80/tcp'], entrypoint: [], command: ['node'] }),
    image_search: args => Array.from({ length: 25 }, (_, i) => ({ name: args.term + '-' + i, description: 'image', starCount: 100 - i, isOfficial: i === 0 })),
    image_pull: async args => { for (let i = 1; i <= 200; i++) emit('image-pull-progress', { requestId: args.requestId, reference: args.reference, phase: 'downloading', status: '', layers: [{ id: 'layer', status: 'Downloading', current: i, total: 200 }], receivedBytes: i * 1000, totalBytes: 200000 }); await new Promise(resolve => setTimeout(resolve, config.pullMs)); return { message: 'ok' }; },
    registry_list: () => [],
    startup_settings: () => ({ startEngine: false, startApp: false, conflict: false, executable: 'C:\\DockSlate\\DockSlate.exe', autoStartAllowed: true, engineFromLogin: false }),
    host_ports_status: () => ({ ...structuredClone(state.hostPorts), checked: true, engineAvailable: true, elevated: false, mode: 'nat', rules: [], firewallChecking: false, firewallFailed: false, connectionLimitReached: false }),
    host_ports_set_exception: args => {
      const hosts = state.hostPorts;
      hosts.exceptions = hosts.exceptions.filter(item => item.port !== args.port);
      if (args.exception) hosts.exceptions.push({ port: args.port, mode: args.exception });
      for (const item of hosts.ports.filter(item => item.port === args.port)) {
        item.state = args.exception === 'allow' ? 'candidate' : 'notAllowed';
        item.bindings = args.exception === 'allow' ? [{ address: '192.168.0.10', interface: 'Ethernet', state: 'forwarding', pid: null, firewall: 'defaultAllow', firewallProfile: 'Private', firewallRules: [] }] : [];
      }
      return commands.host_ports_status();
    },
    desktop_tray_language: () => {}, desktop_edit_menu: () => {},
    volume_browse: args => ({ path: args.path, entries: [{ name: 'file.txt', kind: 'file', size: 12, modified: 1700000000 }] }),
  };

  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: (_, eventId) => { listeners.delete(eventId); } };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main' } },
    transformCallback(callback) { const value = ++sequence; callbacks.set(value, callback); return value; },
    unregisterCallback(value) { callbacks.delete(value); },
    async invoke(command, args) {
      if (command === 'plugin:event|listen') { const eventId = ++sequence; listeners.set(eventId, { event: args.event, handler: args.handler }); return eventId; }
      if (command === 'plugin:event|unlisten') { listeners.delete(args.eventId); return; }
      state.calls.push(command);
      if (state.delay[command]) await new Promise(resolve => setTimeout(resolve, state.delay[command]));
      if (state.fail.has(command)) throw new Error(command + ' failed');
      if (!commands[command]) { state.unknown.push(command); throw new Error('Unmocked command ' + command); }
      return commands[command](args);
    },
  };
  window.__e2e = {
    state, emit,
    counts: () => ({ listeners: listeners.size, streams: state.streams.size, terminals: state.terminals.size, events: state.events.size, tokens: state.tokens.size }),
    count: command => state.calls.filter(value => value === command).length,
  };
})
