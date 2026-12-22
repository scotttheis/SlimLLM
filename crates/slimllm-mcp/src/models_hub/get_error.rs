//! Why getting a model did not finish, in plain words.

/// Why a get did not finish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GetError {
    /// A gated model and no saved Hugging Face token.
    NeedsSignIn(String),
    /// A token was sent and the server still said no: the terms are not accepted yet.
    NeedsTerms { name: String, page: String },
    /// The user cancelled; the partial file stays for a resume.
    Cancelled,
    /// Anything else, in plain words (not enough space, a bad hash, no network, ...).
    Failed(String),
}

impl std::fmt::Display for GetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NeedsSignIn(name) => write!(
                f,
                "{name} needs a Hugging Face sign-in: accept its terms on its page, then give a token"
            ),
            Self::NeedsTerms { name, page } => write!(
                f,
                "{name} needs its terms accepted: open {page}, accept them, then try again"
            ),
            Self::Cancelled => f.write_str("cancelled"),
            Self::Failed(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for GetError {}
