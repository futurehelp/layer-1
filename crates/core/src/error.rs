use thiserror::Error;

#[derive(Error, Debug)]
pub enum ChainError {
    #[error("insufficient balance: have {have}, need {need}")]
    InsufficientBalance { have: u64, need: u64 },

    #[error("invalid nonce: expected {expected}, got {got}")]
    InvalidNonce { expected: u64, got: u64 },

    #[error("invalid signature")]
    InvalidSignature,

    #[error("block not found: {0}")]
    BlockNotFound(u64),

    #[error("invalid block: {0}")]
    InvalidBlock(String),

    #[error("state error: {0}")]
    StateError(String),

    #[error("consensus error: {0}")]
    ConsensusError(String),

    #[error("network error: {0}")]
    NetworkError(String),

    #[error("l2 error: {0}")]
    L2Error(String),

    #[error("rpc error: {0}")]
    RpcError(String),

    #[error("{0}")]
    Other(String),
}

pub type ChainResult<T> = Result<T, ChainError>;
