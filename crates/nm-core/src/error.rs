use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum NmError {
    #[error("未找到指定的 Node 版本管理器: {0}")]
    ProviderNotFound(String),

    #[error("未找到指定的 Node 版本: {0}")]
    NodeVersionNotFound(String),

    #[error("当前来源不支持此操作: {0}")]
    UnsupportedOperation(String),

    #[error("非法版本号格式: {0}")]
    InvalidVersion(String),

    #[error("非法 npm 包名或版本规格: {0}")]
    InvalidPackageSpec(String),

    #[error("受保护的内置包不能直接卸载: {0}")]
    ProtectedPackage(String),

    #[error("操作已取消")]
    Cancelled,

    #[error("权限不足: {message}")]
    PermissionDenied { message: String, hint: Option<String> },

    #[error("命令执行失败 ({command}, exit={code:?}): {stderr}")]
    CommandFailed {
        command: String,
        code: Option<i32>,
        stderr: String,
    },

    #[error("网络请求失败: {0}")]
    Network(String),

    #[error("文件系统错误: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON 解析错误: {0}")]
    Json(#[from] serde_json::Error),

    #[error("已存在 Node 环境/管理器，无法重复安装: {0}")]
    ManagerAlreadyExists(String),

    #[error("并发冲突: {0}")]
    Busy(String),

    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, NmError>;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
    pub hint: Option<String>,
}

impl From<&NmError> for ErrorPayload {
    fn from(err: &NmError) -> Self {
        match err {
            NmError::ProviderNotFound(_) => Self {
                code: "PROVIDER_NOT_FOUND".into(),
                message: err.to_string(),
                hint: Some("请检查是否已安装 nvm / fnm / Homebrew，或在设置页手动指定路径。".into()),
            },
            NmError::NodeVersionNotFound(_) => Self {
                code: "NODE_VERSION_NOT_FOUND".into(),
                message: err.to_string(),
                hint: Some("请点击重新扫描刷新本地 Node 版本列表。".into()),
            },
            NmError::UnsupportedOperation(_) => Self {
                code: "UNSUPPORTED_OPERATION".into(),
                message: err.to_string(),
                hint: Some("系统自带 Node 为只读来源；如需多版本安装/删除，建议使用 nvm 或 fnm。".into()),
            },
            NmError::InvalidVersion(_) => Self {
                code: "INVALID_VERSION".into(),
                message: err.to_string(),
                hint: Some("请输入合法的语义化版本号，例如 v22.14.0 或 22。".into()),
            },
            NmError::InvalidPackageSpec(_) => Self {
                code: "INVALID_PACKAGE_SPEC".into(),
                message: err.to_string(),
                hint: Some("包名仅允许合法的 npm 包格式，例如 typescript 或 @scope/pkg@1.0.0。".into()),
            },
            NmError::ProtectedPackage(_) => Self {
                code: "PROTECTED_PACKAGE".into(),
                message: err.to_string(),
                hint: Some("移除内置 npm 可能导致该 Node 版本无法管理依赖包。".into()),
            },
            NmError::Cancelled => Self {
                code: "CANCELLED".into(),
                message: err.to_string(),
                hint: None,
            },
            NmError::PermissionDenied { message, hint } => Self {
                code: "PERMISSION_DENIED".into(),
                message: message.clone(),
                hint: hint.clone(),
            },
            NmError::CommandFailed { .. } => Self {
                code: "COMMAND_FAILED".into(),
                message: err.to_string(),
                hint: Some("请展开底部任务日志查看详细输出；若为网络超时，可尝试在设置中切换镜像源。".into()),
            },
            NmError::Network(_) => Self {
                code: "NETWORK_ERROR".into(),
                message: err.to_string(),
                hint: Some("请检查网络连接，或在设置中切换至 npmmirror 国内镜像源。".into()),
            },
            NmError::ManagerAlreadyExists(_) => Self {
                code: "MANAGER_ALREADY_EXISTS".into(),
                message: err.to_string(),
                hint: Some(
                    "为避免多个包/版本管理器在 PATH 与环境变量中产生冲突，仅允许在未检测到任何 Node 环境时一键安装单个管理器。"
                        .into(),
                ),
            },
            NmError::Busy(_) => Self {
                code: "BUSY".into(),
                message: err.to_string(),
                hint: Some("请等待当前进行中的任务完成或取消后再重试。".into()),
            },
            NmError::Io(_) | NmError::Json(_) | NmError::Other(_) => Self {
                code: "INTERNAL_ERROR".into(),
                message: err.to_string(),
                hint: None,
            },
        }
    }
}
