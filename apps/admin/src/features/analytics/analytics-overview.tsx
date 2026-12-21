'use client';

import * as React from 'react';
import {
  Bar,
  BarChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from 'recharts';
import { Activity, Laptop, Layers, RefreshCw, ShieldCheck } from 'lucide-react';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Feedback } from '@/components/common/feedback';
import {
  formatDateTime,
  formatNumber,
  formatShortDay,
  LICENSE_MODE_LABELS,
  TOOL_LABELS,
} from '@/lib/format';
import type { AnalyticsSnapshot } from './types';

function MetricCard({
  title,
  value,
  sub,
  icon: Icon,
  loading,
}: {
  title: string;
  value: string;
  sub: string;
  icon: React.ComponentType<{ className?: string }>;
  loading: boolean;
}) {
  return (
    <Card className="p-5">
      <div className="flex items-center justify-between gap-2 pb-2">
        <span className="text-xs font-semibold text-[var(--muted-fg)]">{title}</span>
        <Icon className="size-4 text-[var(--muted-fg)]" aria-hidden="true" />
      </div>
      {loading ? (
        <div className="grid gap-2" aria-busy="true">
          <div className="h-8 w-24 animate-pulse rounded-[var(--radius-xs)] bg-[var(--soft)]" />
          <div className="h-4 w-36 animate-pulse rounded-[var(--radius-xs)] bg-[var(--soft)]" />
        </div>
      ) : (
        <>
          <div className="font-mono text-2xl font-bold tabular-nums text-[var(--ink)]">{value}</div>
          <p className="mt-1 text-xs text-[var(--muted-fg)]">{sub}</p>
        </>
      )}
    </Card>
  );
}

export function AnalyticsOverview({
  data,
  loading,
  error,
  onReload,
}: {
  data: AnalyticsSnapshot | null;
  loading: boolean;
  error: string;
  onReload: () => void;
}) {
  const summary = data?.summary;
  const chartData = (data?.dailyActivity ?? []).map((point) => ({
    ...point,
    shortDay: formatShortDay(point.day),
  }));

  return (
    <div className="grid gap-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-xl font-bold tracking-tight text-[var(--ink)]">Thống kê sử dụng ẩn danh</h2>
          <p className="mt-1 text-sm text-[var(--muted-fg)]">
            Chỉ tổng hợp lượt máy, phiên bản app và số lượng theo công cụ. Không thu thập dữ liệu bệnh nhân hay tài khoản Medinet.
          </p>
        </div>
        <div className="flex items-center gap-3">
          {data && (
            <span className="font-mono text-xs text-[var(--muted-fg)] tabular-nums">
              Cập nhật: {formatDateTime(data.generatedAt)}
            </span>
          )}
          <Button variant="outline" type="button" onClick={onReload} disabled={loading}>
            <RefreshCw className={loading ? 'animate-spin' : undefined} aria-hidden="true" />
            Tải lại
          </Button>
        </div>
      </div>

      <Feedback message={error} tone="error" />

      <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
        <MetricCard
          title="Máy hoạt động (24 giờ)"
          value={formatNumber(summary?.activeDevices24h ?? 0)}
          sub={`7 ngày: ${formatNumber(summary?.activeDevices7d ?? 0)} · Tổng đã ghi nhận: ${formatNumber(summary?.totalDevices ?? 0)}`}
          icon={Laptop}
          loading={loading && !data}
        />
        <MetricCard
          title="Tổng lượt chạy (01–05)"
          value={formatNumber(summary?.totalRuns ?? 0)}
          sub={`30 ngày có ${formatNumber(summary?.activeDevices30d ?? 0)} máy hoạt động`}
          icon={Activity}
          loading={loading && !data}
        />
        <MetricCard
          title="Số dòng xử lý thành công"
          value={formatNumber(summary?.totalRowsDone ?? 0)}
          sub={`Tổng đầu vào: ${formatNumber(summary?.totalRowsTotal ?? 0)} · Lỗi: ${formatNumber(summary?.totalRowsFailed ?? 0)}`}
          icon={Layers}
          loading={loading && !data}
        />
        <MetricCard
          title="Giấy phép đang hoạt động"
          value={formatNumber(summary?.licenses.active ?? 0)}
          sub={`Tổng: ${formatNumber(summary?.licenses.total ?? 0)} · Máy dùng mã chung: ${formatNumber(summary?.licenses.sharedActiveDevices ?? 0)}`}
          icon={ShieldCheck}
          loading={loading && !data}
        />
      </div>

      <div className="grid gap-6 lg:grid-cols-3">
        <Card className="lg:col-span-2">
          <CardHeader>
            <CardTitle>Hoạt động 30 ngày gần nhất</CardTitle>
            <CardDescription>Số máy hoạt động theo ngày và tổng lượt chạy công cụ (giờ Việt Nam).</CardDescription>
          </CardHeader>
          <CardContent>
            {loading && !data ? (
              <div className="h-[260px] w-full animate-pulse rounded-[var(--radius-md)] bg-[var(--soft)]" />
            ) : (
              <div className="h-[260px] w-full min-w-0">
                <ResponsiveContainer width="100%" height="100%">
                  <BarChart data={chartData} margin={{ top: 8, right: 8, left: -16, bottom: 0 }}>
                    <CartesianGrid strokeDasharray="3 3" vertical={false} stroke="#d9d9d9" />
                    <XAxis dataKey="shortDay" tick={{ fontSize: 11, fill: '#595959' }} tickLine={false} axisLine={false} interval={4} />
                    <YAxis allowDecimals={false} tick={{ fontSize: 11, fill: '#595959' }} tickLine={false} axisLine={false} />
                    <Tooltip
                      formatter={(val, name) => [
                        formatNumber(Number(val ?? 0)),
                        name === 'activeDevices' ? 'Máy hoạt động' : 'Lượt chạy',
                      ]}
                      labelFormatter={(label) => `Ngày ${String(label ?? '')}`}
                    />
                    <Bar dataKey="activeDevices" name="activeDevices" fill="#4338ca" radius={[4, 4, 0, 0]} />
                    <Bar dataKey="runs" name="runs" fill="#a5b4fc" radius={[4, 4, 0, 0]} />
                  </BarChart>
                </ResponsiveContainer>
              </div>
            )}
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>Phiên bản &amp; Chế độ</CardTitle>
            <CardDescription>Phân bổ theo máy đã kết nối gần đây.</CardDescription>
          </CardHeader>
          <CardContent className="grid gap-5">
            <div>
              <h3 className="mb-2 text-xs font-semibold uppercase tracking-wide text-[var(--muted-fg)]">Phiên bản MedCat</h3>
              {data && data.versions.length > 0 ? (
                <ul className="grid gap-2">
                  {data.versions.map((item) => (
                    <li key={item.version} className="flex items-center justify-between text-sm">
                      <span className="font-mono">{item.version}</span>
                      <Badge tone="primary">{formatNumber(item.devices)} máy</Badge>
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="text-sm text-[var(--muted-fg)]">Chưa có dữ liệu phiên bản.</p>
              )}
            </div>
            <div className="border-t border-[var(--soft)] pt-4">
              <h3 className="mb-2 text-xs font-semibold uppercase tracking-wide text-[var(--muted-fg)]">Chế độ dùng</h3>
              {data && data.licenseModes.length > 0 ? (
                <ul className="grid gap-2">
                  {data.licenseModes.map((item) => (
                    <li key={item.mode} className="flex items-center justify-between text-sm">
                      <span>{LICENSE_MODE_LABELS[item.mode] ?? item.mode}</span>
                      <span className="font-mono font-semibold tabular-nums">{formatNumber(item.devices)}</span>
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="text-sm text-[var(--muted-fg)]">Chưa có dữ liệu chế độ.</p>
              )}
            </div>
          </CardContent>
        </Card>
      </div>

      <Card>
        <CardHeader>
          <CardTitle>Thống kê theo công cụ MedCat</CardTitle>
          <CardDescription>Tổng số lượt chạy và kết quả từng dòng qua các công cụ 01–05.</CardDescription>
        </CardHeader>
        <CardContent>
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Công cụ</TableHead>
                <TableHead className="text-right">Lượt chạy</TableHead>
                <TableHead className="text-right">Hoàn tất</TableHead>
                <TableHead className="text-right">Tổng dòng</TableHead>
                <TableHead className="text-right">Thành công</TableHead>
                <TableHead className="text-right">Lỗi</TableHead>
                <TableHead className="text-right">Bỏ qua</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {(data?.byTool ?? []).map((row) => (
                <TableRow key={row.tool}>
                  <TableCell className="font-semibold">{TOOL_LABELS[row.tool] ?? row.tool}</TableCell>
                  <TableCell className="text-right font-mono tabular-nums">{formatNumber(row.runs)}</TableCell>
                  <TableCell className="text-right font-mono tabular-nums">{formatNumber(row.finished)}</TableCell>
                  <TableCell className="text-right font-mono tabular-nums">{formatNumber(row.rowsTotal)}</TableCell>
                  <TableCell className="text-right font-mono tabular-nums text-[var(--success)]">
                    {formatNumber(row.rowsDone)}
                  </TableCell>
                  <TableCell className="text-right font-mono tabular-nums text-[var(--danger)]">
                    {formatNumber(row.rowsFailed)}
                  </TableCell>
                  <TableCell className="text-right font-mono tabular-nums text-[var(--muted-fg)]">
                    {formatNumber(row.rowsSkipped)}
                  </TableCell>
                </TableRow>
              ))}
              {!loading && (!data || data.byTool.length === 0) && (
                <TableRow>
                  <TableCell colSpan={7} className="py-8 text-center text-[var(--muted-fg)]">
                    Chưa có số liệu chạy công cụ.
                  </TableCell>
                </TableRow>
              )}
            </TableBody>
          </Table>
        </CardContent>
      </Card>
    </div>
  );
}
