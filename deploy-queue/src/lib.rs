//! A per-validator deploy queue. Clients deploy to the queue; the queue
//! holds each deploy durably and releases it to its validator as fast as
//! the validator takes deploys into its blocks, following the validator's
//! event stream rather than polling it.

// Added by the dev merge of 2026-11-18 (DR-138 item 18).
pub mod deploy;
pub mod engine;
pub mod error;
pub mod events;
pub mod grpc;
pub mod health;
pub mod http;
pub mod node;
pub mod record;
pub mod store;
