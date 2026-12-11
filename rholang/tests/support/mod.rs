//! The shared harness of the P5 integration tests of Reified RSpaces (P5 design v3, A.3.2).
//!
//! Each P5 test file includes it with `#[path = "support/mod.rs"] mod support;`. The P4 files
//! keep their inline harnesses. The harness has fourteen parts:
//!
//! * [`props`]: the property runner, with the fixed seed of P5 and the case counts of P4: 64
//!   cases for a pure property or a property over the in-memory agent, and 16 cases for a
//!   property that evaluates deploys. It also holds the racing runtimes of decisions 93 and 111.
//! * [`agent`]: an in-memory agent environment over play and replay, with the operations and
//!   the readers of the agent tests.
//! * [`session`]: a session over one play runtime, as the P4 queue suite runs deploys: the setup
//!   of a space of any family, deploys that must fail with exact error codes, the rigged-replay
//!   certification of each deploy, and the readers of records, waiters, counters and values.
//! * [`row_charges`]: the evidence of a space job or of a host program (cost mapping C5). This is
//!   the rows of its event log and the charges of its cost manager.
//! * [`charged_host`]: the host side of the host differentials. A host program runs on an
//!   in-memory RSpace under `ChargingRSpace`, with the picks of the agent as pins.
//! * [`certify`]: the certification of a deploy as Casper plays and replays a user deploy: the
//!   play from a pre-state root, chains of deploys, rigged replay from the event log of play, the
//!   replay data check, and the readers of event logs.
//! * [`backends`]: the test backends of the recorded VectorDB processes of P6 step 7, a mock
//!   embedder and a fake mirror, and the lock of the services of the process.
//! * [`family_programs`]: the family programs of the space suites, with a qualifier (P7). It
//!   also holds the profiles that compose them from one row for each store and each discipline
//!   (decision 146).
//! * [`merge`]: the merge functions of the merge suites over a history repository: the merge
//!   index, the merged root as `dag_merger.rs` computes it, and the log filters (P9).
//! * [`coverage`]: the merge-level event coverage of a deploy: the merge of its own log over its
//!   pre-state gives its post-state (P9, amendment A4).
//! * [`process`]: the child processes of the P9 suites: the run directory, the spawn of a role,
//!   and the records of the deploys of a run (P9, amendment A13).
//! * [`blocks`]: the three blocks of the P9 suites over space state: the 26 families with
//!   their stashed handles and names, and the reference agent (P9 steps 3 and 4).
//! * [`kind_kit`]: the kind kit (decision 146): the cross-cutting checks of a space family, each
//!   in one copy, over the profiles of [`family_programs`]. A kind calls it with one line.
//! * [`replay_order`]: the adversarial replay orders of R.10 of the replay design. It has a play
//!   script, a replay drive in any order with parks and wakes, and seeded permutations.
//!
//! A test file uses only some of the helpers, so the harness allows dead code, as the shared
//! encoding strategies of P2 do (`models/tests/support/reified_strategies.rs`).

#![allow(dead_code)]

pub mod agent;
pub mod backends;
pub mod blocks;
pub mod certify;
pub mod charged_host;
pub mod coverage;
pub mod family_programs;
pub mod kind_kit;
pub mod merge;
pub mod process;
pub mod props;
pub mod replay_order;
pub mod row_charges;
pub mod session;
