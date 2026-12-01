//! Owned LSP JSON-RPC envelopes, bounded framing and explicit stdio ownership.
//!
//! This is a transport foundation, not an integrated language server. Protocol
//! domain validation, document quotas, active request IDs, cancellation and
//! publication ordering remain responsibilities of its consumer. JSON-RPC batch
//! arrays are deliberately unsupported by this LSP transport. The JSON codec's
//! Unicode/duplicate-key policies and allocation bounds apply to decoded bodies.
//!
//! `prepare` consumes a message and serializes before queue admission. Use it
//! outside publication/pending locks. `Outbound::try_send` is nonblocking with
//! respect to capacity and preserves ownership on refusal. Wait for space only
//! after releasing application locks, then retry and recheck application state.
//! Never coalesce/drop accepted command responses to admit diagnostics.
//!
//! A single writer serializes all admitted output. Queue byte quotas count JSON
//! body bytes; count quotas and per-frame codec allocation limits separately
//! bound queued ASTs. The reader has at most one additional in-flight frame/AST;
//! the writer has at most one additional in-flight body. Caller-prepared messages
//! and buffers are caller-owned, outside these queue quotas. Quotas are not RSS
//! measurements. An output failure wakes an otherwise blocked incoming receiver.
//!
//! A valid exit notification terminates the reader after delivering that frame,
//! permitting a completed shutdown/exit handshake to join with stdin still open.
//! Standard blocking Read/Write has no portable cancellation mechanism. Dropping
//! IO ownership closes/wakes queues and *detaches* threads blocked in external IO;
//! it does not cancel stdin or a blocked stdout write. `join_after_exit` drains
//! admitted output, and can still wait for a peer which is not reading stdout.

mod envelope;
mod frame;
mod lifecycle;
mod transport;

pub use envelope::*;
pub use frame::*;
pub use lifecycle::*;
pub use transport::*;
