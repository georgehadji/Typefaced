//! Why a build ends without fonts, with the stable error codes (implementation plan §10.1).

use tf_commands::query::{Finding, Severity};
use tf_commands::{CommandError, ErrorCode};
use tf_interp::InterpError;
use tf_ports::PortError;

/// A build that did not finish.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum BuildError {
    /// Every finding of the preflight, or what the preparation of the outlines found. At least
    /// one is blocking.
    #[error("the font has problems that stop the export: {}", first(.0))]
    Preflight(Vec<Finding>),
    #[error("a variable font cannot be hinted: export it without hinting")]
    HintedVariable,
    /// A style cannot be made from the masters. The preflight finds these first.
    #[error(transparent)]
    Instance(#[from] InterpError),
    /// The compiler, the hinter, the WOFF2 codec or the output sink failed.
    #[error("{}", .0.message)]
    Port(PortError),
    #[error("the export was cancelled")]
    Cancelled,
}

fn first(findings: &[Finding]) -> &str {
    findings.first().map_or("", |finding| &finding.message)
}

impl From<PortError> for BuildError {
    fn from(error: PortError) -> Self {
        Self::Port(error)
    }
}

impl From<BuildError> for CommandError {
    fn from(error: BuildError) -> Self {
        // All of them: the code and the message are all that a client gets.
        let message = match &error {
            BuildError::Preflight(findings) => {
                let blocking = findings.iter().filter(|f| f.severity == Severity::Blocking);
                let lines: String = blocking.map(|f| format!("\n- {}", f.message)).collect();
                format!("the font has problems that stop the export:{lines}")
            }
            _ => error.to_string(),
        };
        let code = match error {
            BuildError::Port(error) => return Self::from_wire(error.code, message),
            BuildError::HintedVariable => ErrorCode::InvalidField,
            BuildError::Instance(InterpError::Incompatible(_)) => ErrorCode::IncompatibleMasters,
            BuildError::Instance(InterpError::OutOfRange { .. }) => ErrorCode::LocationOutOfRange,
            BuildError::Preflight(_) | BuildError::Instance(_) => ErrorCode::PreflightFailed,
            BuildError::Cancelled => ErrorCode::ExportCancelled,
        };
        Self::new(code, message)
    }
}
