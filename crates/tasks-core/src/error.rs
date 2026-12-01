use thiserror::Error;

#[derive(Debug, Error)]
pub enum DomainError {
    #[error("Entidade não encontrada: {0}")]
    NotFound(String),

    #[error("Limite de profundidade atingido: Projetos aceitam no máximo um nível de subprojeto")]
    MaxProjectDepthExceeded,

    #[error("Seção {section_id} não pertence ao Projeto informado")]
    InvalidSectionProject { section_id: String },

    #[error("Bloco de tempo inválido: {0}")]
    InvalidTimeBlock(String),

    #[error("Entrada inválida: {0}")]
    InvalidInput(String),

    #[error("Conflito de estado: {0}")]
    Conflict(String),

    #[error("Schema do banco (v{found}) é mais novo que o suportado por este binário (v{supported})")]
    IncompatibleSchema { found: u32, supported: u32 },

    #[error("Erro no banco de dados: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("Erro de serialização: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("Erro de I/O: {0}")]
    Io(#[from] std::io::Error),
}

pub type DomainResult<T> = Result<T, DomainError>;
