//! Privileged Medinet session and HTTP boundary. Credentials never reach the renderer.

mod api;
mod auth;

pub use api::{Medinet, RequestKind, RequestSpec};
pub use auth::{RememberStore, RememberedSession, Session, SessionStatus};

use serde::Serialize;

pub type ApiResult<T> = Result<T, ApiError>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ApiError {
    pub code: &'static str,
    pub message: String,
}

impl ApiError {
    /// Gateway errors intentionally never include upstream content, URLs or error chains.
    pub fn new(code: &'static str) -> Self {
        let message = match code {
            "invalid-input" => "Yêu cầu không hợp lệ.",
            "signed-out" => "Vui lòng đăng nhập trước.",
            "busy" => "Phiên đang hoạt động hoặc đang đăng nhập.",
            "cancelled" => "Phiên đăng nhập đã thay đổi.",
            "login-rejected" => "Đăng nhập bị từ chối.",
            "expired" => "Phiên đã hết hạn. Vui lòng đăng nhập lại.",
            "auth-unavailable" => "Chưa thể gia hạn phiên. Vui lòng thử lại sau.",
            "permission" => "Bạn không có quyền thực hiện yêu cầu này.",
            "network" => "Không thể kết nối đến máy chủ.",
            "timeout" => "Máy chủ không phản hồi kịp thời.",
            "size" => "Yêu cầu hoặc phản hồi vượt quá giới hạn dung lượng.",
            "invalid-response" => "Phản hồi từ máy chủ không hợp lệ.",
            "http" => "Máy chủ từ chối yêu cầu.",
            "write-unknown" => {
                "Chưa xác nhận được kết quả ghi. Hãy kiểm tra hồ sơ trước khi tiếp tục."
            }
            _ => "Không thể hoàn thành yêu cầu.",
        };
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}
