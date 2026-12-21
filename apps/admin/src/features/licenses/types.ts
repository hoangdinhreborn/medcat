export type LicenseStatus = 'unactivated' | 'active' | 'expired' | 'unbound' | 'revoked';
export type LicenseMode = 'trial' | 'shared';

export interface LicenseRecord {
  licenseId: string;
  status: LicenseStatus;
  mode: LicenseMode;
  days: number | null;
  createdAt: number;
  activatedAt: number | null;
  expiresAt: number | null;
  bound: boolean;
  deviceCount: number;
  revealable: boolean;
}

export interface LicenseListResponse {
  activationRequired: boolean;
  licenses: LicenseRecord[];
}

export interface LicenseMutationResponse {
  activationRequired?: boolean;
  licenseId?: string;
  mode?: LicenseMode;
  status?: LicenseStatus;
  expiresAt?: number;
  code?: string;
}

export type LicenseDialogState =
  | { kind: 'create' }
  | { kind: 'createShared' }
  | { kind: 'manage'; license: LicenseRecord }
  | { kind: 'reveal'; license: LicenseRecord }
  | { kind: 'setExpiry'; license: LicenseRecord }
  | { kind: 'extend'; license: LicenseRecord }
  | { kind: 'unbind'; license: LicenseRecord }
  | { kind: 'revoke'; license: LicenseRecord }
  | { kind: 'toggleMode'; nextRequired: boolean }
  | { kind: 'invite'; licenseId: string; mode: LicenseMode; expiresAt: number | null; code: string; revealed?: boolean };
