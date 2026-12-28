export type RuntimeState = 'not_installed' | 'stopped' | 'running' | 'installing' | 'starting' | 'stopping' | 'failed' | 'unsupported';

export interface RuntimeStatus {
  state: RuntimeState;
  distribution: string;
  installPath: string | null;
  message: string;
  blockedReasons: string[];
  retryableInstallation: boolean;
  operation?: { state: string; message: string; processId?: number; startedAt?: number; updatedAt?: number; completedAt?: number } | null;
}

export interface RuntimeInstallPreview {
  token: string | null;
  targets: string[];
  impact: string[];
  requirements: string[];
  eligible: boolean;
  retryableInstallation: boolean;
  blockedReasons: string[];
  expiresAt: number | null;
}

export interface RuntimeResult { state: RuntimeState; message: string }

export interface StartupSettings {
  startEngine: boolean;
  startApp: boolean;
  conflict: boolean;
  executable: string;
  autoStartAllowed: boolean;
  engineFromLogin: boolean;
}

export type HostPortException = 'allow' | 'exclude' | 'requireOriginalIp';

interface HostFirewallRuleMatch {
  conditional: boolean;
  rule: {
    name: string;
    displayName: string;
    source: string;
    action: 'Block' | 'Allow';
    profiles: string[];
    program: string;
    protocol: string;
    localAddresses: string[];
    localPorts: string[];
    remoteAddresses: string[];
    remotePorts: string[];
    interfaceAliases: string[];
    authenticatedBypass: boolean;
  };
}

export interface HostPortsStatus {
  enabled: boolean;
  checked: boolean;
  engineAvailable: boolean;
  elevated: boolean;
  mode: string;
  error?: string;
  preferenceError?: string | null;
  exceptions: { port: number; mode: HostPortException }[];
  rules: { address: string; port: number; active: boolean }[];
  firewallChecking: boolean;
  firewallFailed: boolean;
  connectionLimitReached: boolean;
  ports: {
    container: string;
    containerId: string;
    guestAddress: string;
    port: number;
    containerPort: number;
    protocol: string;
    state: 'local' | 'mirrored' | 'unsupported' | 'unverified' | 'guestOnly' | 'noInterface' | 'candidate' | 'notAllowed' | 'excluded' | 'directRequired';
    loopbackListening: boolean;
    bindings: {
      address: string;
      interface: string;
      state: 'forwarding' | 'off' | 'conflict' | 'bindConflict' | 'bindFailed' | 'ambiguous' | 'limit';
      pid: number | null;
      firewall: 'unknown' | 'disabled' | 'policyBlock' | 'ruleActive' | 'ruleInactive' | 'defaultBlock'
        | 'ruleConflict' | 'ruleBlocked' | 'externalAllow' | 'ruleScoped' | 'defaultAllow';
      firewallProfile: string | null;
      firewallRules: HostFirewallRuleMatch[];
    }[];
  }[];
}
