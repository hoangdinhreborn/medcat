export type ApiErrorKind = 'auth' | 'stale' | 'code_in_use' | 'rejected' | 'service';

export class AdminApiError extends Error {
  readonly kind: ApiErrorKind;

  constructor(kind: ApiErrorKind, message: string) {
    super(message);
    this.kind = kind;
  }
}

export function explainApiError(error: unknown, mutate = false): string {
  if (error instanceof AdminApiError) {
    return error.message;
  }
  return mutate
    ? 'Không xác nhận được kết quả. Đóng hộp thoại và tải lại danh sách để đối chiếu trước khi thực hiện lại.'
    : 'Chưa tải được dữ liệu. Hãy thử tải lại.';
}

export async function adminRequest<T>(path: string, payload?: unknown): Promise<T> {
  const mutate = payload !== undefined;
  const headers: Record<string, string> = { Accept: 'application/json' };
  if (mutate) {
    headers['Content-Type'] = 'application/json';
    headers['X-Medcat-Admin'] = '1';
  }

  let response: Response;
  try {
    response = await fetch(path, {
      method: mutate ? 'POST' : 'GET',
      headers,
      body: mutate ? JSON.stringify(payload) : undefined,
      cache: 'no-store',
      credentials: 'same-origin',
      mode: 'same-origin',
      redirect: 'manual',
      signal: AbortSignal.timeout(15_000),
    });
  } catch {
    throw new AdminApiError(
      'service',
      mutate
        ? 'Không xác nhận được kết quả. Đóng hộp thoại và tải lại danh sách để đối chiếu trước khi thực hiện lại.'
        : 'Không kết nối được tới máy chủ quản trị. Hãy thử tải lại.'
    );
  }

  if (response.type === 'opaqueredirect' || response.status === 401 || response.status === 403 || response.status === 302) {
    throw new AdminApiError('auth', 'Phiên quản trị đã hết hoặc không đủ quyền. Tải lại trang để đăng nhập lại.');
  }
  if (response.status === 409) {
    const body = await response.json().catch(() => null) as { error?: string } | null;
    if (body?.error === 'code_in_use') {
      throw new AdminApiError('code_in_use', 'Mã dùng chung này đã tồn tại. Hãy nhập mã khác hoặc để trống để tạo ngẫu nhiên.');
    }
    throw new AdminApiError('stale', 'Giấy phép không còn đáp ứng điều kiện. Tải lại danh sách trước khi thao tác tiếp.');
  }
  if (response.status === 404 || response.status === 422) {
    throw new AdminApiError('stale', 'Dữ liệu không còn phù hợp. Hãy tải lại danh sách trước khi thao tác tiếp.');
  }
  if (!response.ok) {
    throw new AdminApiError(
      response.status < 500 ? 'rejected' : 'service',
      response.status < 500
        ? 'Không thực hiện được yêu cầu. Kiểm tra thông tin rồi thử lại.'
        : mutate
          ? 'Không xác nhận được kết quả. Đóng hộp thoại và tải lại danh sách để đối chiếu trước khi thực hiện lại.'
          : 'Chưa tải được dữ liệu. Hãy thử tải lại.'
    );
  }

  const contentType = (response.headers.get('content-type') || '').toLowerCase();
  if (!contentType.startsWith('application/json')) {
    throw new AdminApiError('service', 'Phản hồi máy chủ không đúng định dạng.');
  }
  return (await response.json()) as T;
}
