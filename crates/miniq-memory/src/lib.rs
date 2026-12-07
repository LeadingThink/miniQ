//! miniq-memory: SQLite-backed persistence for workspaces, sessions,
//! messages, tool calls, approvals, memories and audit events.
//!
//! This crate only handles persistence. Business flow (agent loop, approval
//! decisions) lives elsewhere.

mod store;

pub use store::{
    cap_stored_output, new_id, now_iso, AgentTaskRow, CheckpointRow, ExternalImportOutcome,
    MemoryError, MemoryEvidence, MemoryJob, MemoryPage, MemoryRow, ModelContextSnapshot,
    ReviewSnapshot, SessionRecovery, SessionSearchMatch, SessionSearchPage, StartupRecovery, Store,
    TurnActivity, TurnCheckpoints, TurnContextSnapshot,
};
