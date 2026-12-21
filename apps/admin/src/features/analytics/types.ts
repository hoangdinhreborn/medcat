export interface DailyActivityPoint {
  day: string;
  activeDevices: number;
  runs: number;
  rowsDone: number;
  rowsFailed: number;
}

export interface ToolUsagePoint {
  tool: 'lookup' | 'conclusion' | 'cls' | 'workplace' | 'intake';
  runs: number;
  finished: number;
  failedRuns: number;
  rowsTotal: number;
  rowsDone: number;
  rowsFailed: number;
  rowsSkipped: number;
}

export interface VersionDistributionPoint {
  version: string;
  devices: number;
}

export interface LicenseModeDistributionPoint {
  mode: string;
  devices: number;
}

export interface AnalyticsSnapshot {
  generatedAt: number;
  summary: {
    totalDevices: number;
    activeDevices24h: number;
    activeDevices7d: number;
    activeDevices30d: number;
    totalRuns: number;
    totalRowsTotal: number;
    totalRowsDone: number;
    totalRowsFailed: number;
    licenses: {
      total: number;
      active: number;
      unactivated: number;
      expired: number;
      unbound: number;
      revoked: number;
      sharedActiveDevices: number;
    };
  };
  versions: VersionDistributionPoint[];
  licenseModes: LicenseModeDistributionPoint[];
  dailyActivity: DailyActivityPoint[];
  byTool: ToolUsagePoint[];
}
