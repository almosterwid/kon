pub mod pipeline;
pub mod repository;
pub mod service;

pub use pipeline::{evaluate_claim_with_evidence, extract_atomic_claims, generate_search_queries};
pub use repository::VerificationRepository;
pub use service::VerificationService;
