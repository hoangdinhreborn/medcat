'use client';

import * as React from 'react';
import { KeyRound, Plus, RefreshCw } from 'lucide-react';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Feedback } from '@/components/common/feedback';
import { formatLicenseExpiry, LICENSE_STATUS_LABELS } from '@/lib/format';
import type { LicenseDialogState, LicenseListResponse, LicenseRecord, LicenseStatus } from './types';

const PAGE_SIZE = 15;

function statusTone(status: LicenseStatus): 'neutral' | 'primary' | 'success' | 'warning' | 'danger' {
  switch (status) {
    case 'active':
      return 'success';
    case 'expired':
    case 'unbound':
      return 'warning';
    case 'revoked':
      return 'danger';
    default:
      return 'neutral';
  }
}

export function LicenseDirectory({
  data,
  loading,
  error,
  notice,
  onReload,
  onOpenDialog,
}: {
  data: LicenseListResponse | null;
  loading: boolean;
  error: string;
  notice: string;
  onReload: () => void;
  onOpenDialog: (dialog: LicenseDialogState) => void;
}) {
  const [search, setSearch] = React.useState('');
  const [statusFilter, setStatusFilter] = React.useState<string>('all');
  const [page, setPage] = React.useState(1);

  const licenses = data?.licenses ?? [];
  const filtered = React.useMemo(() => {
    const term = search.trim().toLowerCase();
    return licenses.filter(
      (row) =>
        (statusFilter === 'all' || row.status === statusFilter) &&
        (!term || row.licenseId.toLowerCase().includes(term))
    );
  }, [licenses, search, statusFilter]);

  const totalPages = Math.max(1, Math.ceil(filtered.length / PAGE_SIZE));
  const safePage = Math.min(page, totalPages);
  const shown = filtered.slice((safePage - 1) * PAGE_SIZE, safePage * PAGE_SIZE);

  React.useEffect(() => {
    setPage(1);
  }, [search, statusFilter]);

  return (
    <div className="grid gap-6">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <h2 className="text-xl font-bold tracking-tight text-[var(--ink)]">Quản lý giấy phép</h2>
          <p className="mt-1 text-sm text-[var(--muted-fg)]">
            Mã dùng thử dành cho một máy, mặc định 14 ngày từ lần kích hoạt đầu tiên. Mã dùng chung hết hạn theo ngày đã chọn.
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button variant="outline" type="button" disabled={!data || loading} onClick={() => onOpenDialog({ kind: 'create' })}>
            <KeyRound aria-hidden="true" />
            Cấp mã dùng thử
          </Button>
          <Button type="button" disabled={!data || loading} onClick={() => onOpenDialog({ kind: 'createShared' })}>
            <Plus aria-hidden="true" />
            Tạo mã dùng chung
          </Button>
        </div>
      </div>

      <Card>
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div className="grid gap-1.5">
            <div className="flex flex-wrap items-center gap-2.5">
              <h3 className="text-base font-bold text-[var(--ink)]">Chế độ kích hoạt MedCat</h3>
              {!data ? (
                <Badge tone="neutral">Đang kiểm tra…</Badge>
              ) : data.activationRequired ? (
                <Badge tone="warning">Đang bật · Yêu cầu mã</Badge>
              ) : (
                <Badge tone="neutral">Đang tắt · Miễn phí</Badge>
              )}
            </div>
            <p className="text-sm text-[var(--muted-fg)]">
              {!data
                ? 'Đang tải cấu hình chế độ kích hoạt…'
                : data.activationRequired
                  ? 'Người dùng bản có nối kiểm tra chế độ phải có mã mời còn hạn để đối chiếu và ghi hồ sơ trên Medinet.'
                  : 'Người dùng bản có nối kiểm tra chế độ được dùng thẳng, không cần mã kích hoạt.'}
            </p>
          </div>
          <Button
            variant="outline"
            type="button"
            disabled={!data || loading}
            onClick={() => data && onOpenDialog({ kind: 'toggleMode', nextRequired: !data.activationRequired })}
          >
            {!data ? 'Chỉnh chế độ' : data.activationRequired ? 'Tắt kích hoạt (Miễn phí)' : 'Bật yêu cầu kích hoạt'}
          </Button>
        </div>
      </Card>

      <Card>
        <CardHeader className="flex flex-row flex-wrap items-baseline justify-between gap-2">
          <div>
            <CardTitle>Danh sách giấy phép</CardTitle>
            <CardDescription>Lọc theo mã định danh hoặc trạng thái giấy phép.</CardDescription>
          </div>
          <span className="font-mono text-xs text-[var(--muted-fg)] tabular-nums">
            {filtered.length === licenses.length
              ? `${licenses.length} giấy phép`
              : `${filtered.length} / ${licenses.length} giấy phép`}
          </span>
        </CardHeader>

        <CardContent className="grid gap-4">
          <div className="grid gap-3 md:grid-cols-[minmax(0,1fr)_220px_auto] md:items-end">
            <div className="grid gap-1.5">
              <Label htmlFor="license-search">Tìm mã giấy phép</Label>
              <Input
                id="license-search"
                type="search"
                placeholder="Nhập mã mcl_…"
                autoComplete="off"
                spellCheck={false}
                maxLength={128}
                value={search}
                onChange={(event) => setSearch(event.target.value)}
              />
            </div>

            <div className="grid gap-1.5">
              <Label htmlFor="license-status-filter">Trạng thái</Label>
              <Select value={statusFilter} onValueChange={setStatusFilter}>
                <SelectTrigger id="license-status-filter">
                  <SelectValue placeholder="Tất cả" />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="all">Tất cả</SelectItem>
                  <SelectItem value="unactivated">Chưa kích hoạt</SelectItem>
                  <SelectItem value="active">Đang hoạt động</SelectItem>
                  <SelectItem value="expired">Hết hạn</SelectItem>
                  <SelectItem value="unbound">Chờ đổi máy</SelectItem>
                  <SelectItem value="revoked">Đã thu hồi</SelectItem>
                </SelectContent>
              </Select>
            </div>

            <Button variant="outline" type="button" onClick={onReload} disabled={loading}>
              <RefreshCw className={loading ? 'animate-spin' : undefined} aria-hidden="true" />
              Tải lại
            </Button>
          </div>

          <Feedback message={error} tone="error" />
          <Feedback message={notice} tone="neutral" />

          <Table>
            <TableHeader>
              <TableRow>
                <TableHead className="w-[30%]">Mã giấy phép</TableHead>
                <TableHead className="w-[18%]">Trạng thái</TableHead>
                <TableHead className="w-[18%]">Loại giấy phép</TableHead>
                <TableHead className="w-[20%]">Hết hạn</TableHead>
                <TableHead className="w-[14%] text-right">Thao tác</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {loading && !data ? (
                Array.from({ length: 4 }, (_, index) => (
                  <TableRow key={index} aria-hidden="true">
                    <TableCell colSpan={5}>
                      <div className="h-5 w-full animate-pulse rounded-[var(--radius-xs)] bg-[var(--soft)]" />
                    </TableCell>
                  </TableRow>
                ))
              ) : shown.length > 0 ? (
                shown.map((row: LicenseRecord) => (
                  <TableRow key={row.licenseId}>
                    <TableCell className="font-mono text-xs sm:text-sm break-all">{row.licenseId}</TableCell>
                    <TableCell>
                      <Badge tone={statusTone(row.status)}>{LICENSE_STATUS_LABELS[row.status]}</Badge>
                    </TableCell>
                    <TableCell>{row.mode === 'shared' ? `Dùng chung · ${row.deviceCount} máy` : `Dùng thử · ${row.days} ngày`}</TableCell>
                    <TableCell className="font-mono text-xs tabular-nums">
                      {formatLicenseExpiry(row.mode, row.expiresAt)}
                    </TableCell>
                    <TableCell className="text-right">
                      <Button
                        variant="ghost"
                        size="sm"
                        type="button"
                        aria-label={`Quản lý ${row.licenseId}`}
                        onClick={() => onOpenDialog({ kind: 'manage', license: row })}
                      >
                        Quản lý
                      </Button>
                    </TableCell>
                  </TableRow>
                ))
              ) : (
                <TableRow>
                  <TableCell colSpan={5} className="py-8 text-center text-[var(--muted-fg)]">
                    {licenses.length > 0
                      ? 'Không có giấy phép khớp bộ lọc.'
                      : 'Chưa có giấy phép. Cấp mã dùng thử hoặc tạo mã dùng chung để bắt đầu.'}
                  </TableCell>
                </TableRow>
              )}
            </TableBody>
          </Table>

          {totalPages > 1 && (
            <div className="flex items-center justify-end gap-2 pt-2 text-sm text-[var(--muted-fg)]">
              <Button variant="ghost" size="sm" type="button" disabled={safePage <= 1} onClick={() => setPage((p) => p - 1)}>
                Trang trước
              </Button>
              <span className="font-mono text-xs tabular-nums">
                {safePage} / {totalPages}
              </span>
              <Button
                variant="ghost"
                size="sm"
                type="button"
                disabled={safePage >= totalPages}
                onClick={() => setPage((p) => p + 1)}
              >
                Trang sau
              </Button>
            </div>
          )}
        </CardContent>
      </Card>
    </div>
  );
}
