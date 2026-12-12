export const TOOL_IDS = ['lookup', 'conclusion', 'cls', 'workplace'] as const;
export type Tool = typeof TOOL_IDS[number];
export type Result<T> = { ok: true; value: T } | { ok: false; error: { code: string; message: string } };
export type SessionView = { state: 'signed-out' | 'signing-in' | 'active' | 'refreshing' | 'expired'; account?: string; expiresAt?: number };
export type RowView = {
  id: string; label: string; detail: string;
  candidates: { id: string; label: string }[];
  state: 'ready' | 'choose' | 'skipped' | 'failed' | 'done' | 'working' | 'unknown';
  message: string; choice?: string;
};
export type JobView = { id: string; tool: Tool; phase: 'preparing' | 'review' | 'running' | 'paused' | 'finished' | 'failed'; rows: RowView[]; completed: number; total: number; message: string; requiresRefusalConfirmation: boolean };
export type DraftInfo = { tool: Tool; sourceName: string; updatedAt: number; requiresFile: boolean; total: number; remaining: number };
export type HistoryInfo = {
  id: string; tool: Tool; sourceName: string; updatedAt: number;
  phase: JobView['phase'] | 'discarded'; total: number; done: number; failed: number;
  remaining: number; unknown: number; resumable: boolean;
};
export type Snapshot = { session: SessionView; jobs: Partial<Record<Tool, JobView>>; drafts: Partial<Record<Tool, DraftInfo>>; workplaces: { id: number; name: string }[] };
export type PreviewInput = { tool: Tool; from: string; to: string; list?: string; fileId?: string; sample?: string; workplace?: number; all?: boolean; refuseBlanks?: boolean };
export type PickedFile = { id: string; name: string; size: number };
export type DesktopApi = {
  state(): Promise<Result<Snapshot>>;
  login(input: { username: string; password: string; policyAccepted: boolean }): Promise<Result<void>>;
  logout(): Promise<Result<void>>;
  pickFile(): Promise<Result<PickedFile | null>>;
  preview(input: PreviewInput): Promise<Result<void>>;
  choose(input: { jobId: string; rowId: string; candidateId: string }): Promise<Result<void>>;
  start(input: { jobId: string; confirmRefusal: boolean }): Promise<Result<void>>;
  stop(input: { jobId: string }): Promise<Result<void>>;
  restore(input: { tool: Tool; fileId?: string; jobId?: string }): Promise<Result<void>>;
  discard(input: { tool: Tool }): Promise<Result<void>>;
  reconcile(input: { jobId: string; rowId: string; outcome: 'done' | 'skipped' }): Promise<Result<void>>;
  exportReport(input: { jobId: string; format: 'csv' | 'xlsx' | 'pdf' }): Promise<Result<boolean>>;
  downloadTemplate(input: { tool: 'conclusion' | 'cls' }): Promise<Result<boolean>>;
  history(): Promise<Result<HistoryInfo[]>>;
  historyDetails(input: { jobId: string }): Promise<Result<JobView>>;
  onChange(callback: (snapshot: Snapshot) => void): () => void;
};
export type Action = Exclude<keyof DesktopApi, 'onChange'>;
