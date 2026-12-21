import type { LicenseListResponse, LicenseMutationResponse } from '@/features/licenses/types';
import { adminRequest } from './client';

export function fetchLicenses(): Promise<LicenseListResponse> {
  return adminRequest<LicenseListResponse>('/admin/api/licenses');
}

export type LicenseActionPayload =
  | { action: 'setActivationMode'; activationRequired: boolean }
  | { action: 'create'; days: number }
  | { action: 'createShared'; expiresAt: number; code?: string }
  | { action: 'reveal'; licenseId: string }
  | { action: 'setExpiry'; licenseId: string; expiresAt: number }
  | { action: 'extend'; licenseId: string; days: number }
  | { action: 'unbind'; licenseId: string }
  | { action: 'revoke'; licenseId: string };

export function mutateLicense(payload: LicenseActionPayload): Promise<LicenseMutationResponse> {
  return adminRequest<LicenseMutationResponse>('/admin/api/licenses', payload);
}
