use std::path::PathBuf;
use thiserror::Error;

/// Top-level error type for dd-map-peeker.
#[derive(Debug, Error)]
pub enum PeekerError {
    #[error("无法读取文件 {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("终端 I/O 错误: {0}")]
    Terminal(#[from] std::io::Error),

    #[error("DSON 二进制解码失败: {0}")]
    Dson(#[from] DsonError),

    #[error("未找到《暗黑地牢》存档目录。请通过参数指定 profile_0 路径，或使用 --demo 预览演示地图")]
    ProfileNotFound,

    #[error("当前存档目录 ({0}) 不存在 persist.map.json（队伍可能位于城镇中）")]
    NotInExpedition(PathBuf),

    #[error("存档数据结构缺失关键字段: {0}")]
    InvalidSaveStructure(&'static str),
}

/// Binary DSON decoder errors.
#[derive(Debug, Error)]
pub enum DsonError {
    #[error("文件过小 ({len} 字节)，不是合法的 DSON 文件")]
    TooSmall { len: usize },

    #[error("非法 DSON 魔数: 0x{magic:08x}（期望 0x0000b101）")]
    InvalidMagic { magic: u32 },

    #[error("DSON 偏移越界: {context} (范围 {start}..{end}, 文件大小 {file_len})")]
    OutOfBounds {
        context: &'static str,
        start: usize,
        end: usize,
        file_len: usize,
    },

    #[error("DSON 对象索引越界: {context} ({index} >= {limit})")]
    IndexOutOfBounds {
        context: &'static str,
        index: usize,
        limit: usize,
    },

    #[error("DSON 嵌套层级过深（超过 {max_depth} 层）")]
    RecursionLimit { max_depth: usize },
}

pub type Result<T> = std::result::Result<T, PeekerError>;
