'use client';

import * as React from 'react';
import { BarChart3, Shield } from 'lucide-react';
import { AdminHeader } from '@/components/layout/admin-header';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { AnalyticsOverview } from '@/features/analytics/analytics-overview';
import type { AnalyticsSnapshot } from '@/features/analytics/types';
import { LicenseActionDialog } from '@/features/licenses/license-dialogs';
import { LicenseDirectory } from '@/features/licenses/license-directory';
import type { LicenseDialogState, LicenseListResponse } from '@/features/licenses/types';
import { fetchAnalytics } from '@/lib/api/analytics';
import { explainApiError } from '@/lib/api/client';
import { fetchLicenses } from '@/lib/api/licenses';

export default function AdminDashboardPage() {
  const [tab, setTab] = React.useState<'analytics' | 'licenses'>('analytics');
  const [analytics, setAnalytics] = React.useState<AnalyticsSnapshot | null>(null);
  const [analyticsLoading, setAnalyticsLoading] = React.useState(true);
  const [analyticsError, setAnalyticsError] = React.useState('');

  const [licenseData, setLicenseData] = React.useState<LicenseListResponse | null>(null);
  const [licensesLoading, setLicensesLoading] = React.useState(true);
  const [licensesError, setLicensesError] = React.useState('');
  const [licenseNotice, setLicenseNotice] = React.useState('');
  const [dialog, setDialog] = React.useState<LicenseDialogState | { kind: 'signout' } | null>(null);

  const loadAnalytics = React.useCallback(async () => {
    setAnalyticsLoading(true);
    setAnalyticsError('');
    try {
      setAnalytics(await fetchAnalytics());
    } catch (error) {
      setAnalyticsError(explainApiError(error, false));
    } finally {
      setAnalyticsLoading(false);
    }
  }, []);

  const loadLicenses = React.useCallback(async () => {
    setLicensesLoading(true);
    setLicensesError('');
    try {
      setLicenseData(await fetchLicenses());
    } catch (error) {
      setLicensesError(explainApiError(error, false));
    } finally {
      setLicensesLoading(false);
    }
  }, []);

  React.useEffect(() => {
    void Promise.all([loadAnalytics(), loadLicenses()]);
  }, [loadAnalytics, loadLicenses]);

  return (
    <div className="min-h-dvh bg-[var(--canvas)]">
      <AdminHeader onSignOut={() => setDialog({ kind: 'signout' })} />

      <main className="mx-auto w-full max-w-[1120px] px-6 py-8 pb-12">
        <div className="mb-6 flex flex-wrap items-end justify-between gap-4">
          <div>
            <h1 className="text-3xl font-bold tracking-tight text-[var(--ink)]">Bảng điều khiển MedCat</h1>
            <p className="mt-1.5 text-sm text-[var(--muted-fg)]">
              Theo dõi tình trạng sử dụng ẩn danh và quản lý mã kích hoạt MedCat.
            </p>
          </div>
        </div>

        <Tabs value={tab} onValueChange={(value) => setTab(value as 'analytics' | 'licenses')}>
          <TabsList aria-label="Phân hệ quản trị">
            <TabsTrigger value="analytics">
              <BarChart3 className="size-4" aria-hidden="true" />
              Thống kê sử dụng
            </TabsTrigger>
            <TabsTrigger value="licenses">
              <Shield className="size-4" aria-hidden="true" />
              Giấy phép
            </TabsTrigger>
          </TabsList>

          <TabsContent value="analytics">
            <AnalyticsOverview
              data={analytics}
              loading={analyticsLoading}
              error={analyticsError}
              onReload={() => void loadAnalytics()}
            />
          </TabsContent>

          <TabsContent value="licenses">
            <LicenseDirectory
              data={licenseData}
              loading={licensesLoading}
              error={licensesError}
              notice={licenseNotice}
              onReload={() => void loadLicenses()}
              onOpenDialog={(next) => {
                setLicenseNotice('');
                setDialog(next);
              }}
            />
          </TabsContent>
        </Tabs>
      </main>

      <LicenseActionDialog
        dialog={dialog}
        onChange={setDialog}
        onCompleted={async (message) => {
          if (message) setLicenseNotice(message);
          await Promise.all([loadLicenses(), loadAnalytics()]);
        }}
        onSignOutConfirm={() => {
          window.location.assign('/cdn-cgi/access/logout');
        }}
      />
    </div>
  );
}
