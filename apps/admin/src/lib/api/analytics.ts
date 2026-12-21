import type { AnalyticsSnapshot } from '@/features/analytics/types';
import { adminRequest } from './client';

export function fetchAnalytics(): Promise<AnalyticsSnapshot> {
  return adminRequest<AnalyticsSnapshot>('/admin/api/analytics');
}
