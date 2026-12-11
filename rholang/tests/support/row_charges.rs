//! The evidence of a space job or of a host program, for the host differentials of the space
//! suites (cost mapping C5). The evidence has two parts: the events of the event log of the
//! space, and the charges of the cost manager of the job.
//!
//! The events of a space transaction come in rows. A row is one host operation (cost mapping
//! C1.1): a produce or a consume event, then the COMM event of its fire, if any. A host program
//! makes one row for each host call. Equal rows show that the job and its host program make the
//! same operations, with the same records, waiters and COMMs.
//!
//! The charges of a row are the issue, the searches and the result, in that order. A job and its
//! host program make the same charges in the same order, with two exceptions. First, a
//! transaction walks the join groups of a channel as a set. A host walks them in the list order of
//! its store. A search prices its work before it searches, so only the order of the searches of
//! one row can differ.
//!
//! Second, a transaction keeps the join group of a consume that fired, and a host keeps none. The
//! search of such a group has no work and charges zero phlo. [`comparable_charges`] removes the
//! searches of zero phlo and sorts each run of searches by phlo.
//!
//! A job runs in the scope of the search charger of its cost manager ([`charged_job`]), as the
//! runtime runs a space job. [`logged_events`] reads the event log of a space through a soft
//! checkpoint. The log and the produce counters of the space do not change. The module replaces
//! the recording accounting observer of the old base.

use std::future::Future;

use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rholang::rust::interpreter::accounting::costs::{search_cost, Cost};
use rholang::rust::interpreter::accounting::CostManager;
use rholang::rust::interpreter::reified::charges::{search_charger, JobCharges};
use rholang::rust::interpreter::spaces::agent::{SpaceAgent, SpaceEnv, SpaceOp, SpaceOutcome};
use rholang::rust::interpreter::spaces::errors::SpaceError;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::search_charge::{self, SearchWork};
use rspace_plus_plus::rspace::trace::event::{Event, COMM};

use super::agent::run;

/// The maximum number of charges in the log of a cost manager. A log of this length can have
/// lost its first charges, so the evidence functions refuse it.
pub const CHARGE_LOG_CAP: usize = 1024;

/// The evidence of a space job or of a host program.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Evidence {
    /// The events, in log order.
    pub events: Vec<Event>,
    /// The charges of the cost manager, in charge order.
    pub charges: Vec<Cost>,
}

impl Evidence {
    /// The rows of the events ([`rows`]).
    pub fn rows(&self) -> Vec<Vec<Event>> { rows(&self.events) }

    /// The charges in comparable form ([`comparable_charges`]).
    pub fn comparable(&self) -> Vec<Cost> { comparable_charges(&self.charges) }

    /// Adds the evidence `later`, which comes after this evidence.
    pub fn append(&mut self, later: Evidence) {
        self.events.extend(later.events);
        self.charges.extend(later.charges);
    }
}

/// The rows of `events`. A produce or a consume event starts a row, and a COMM event ends the
/// row of the event before it. The function panics on a COMM that does not follow the event of
/// its row.
pub fn rows(events: &[Event]) -> Vec<Vec<Event>> {
    let mut rows: Vec<Vec<Event>> = Vec::with_capacity(events.len());
    for event in events {
        match event {
            Event::IoEvent(_) => {
                let mut row = Vec::with_capacity(2);
                row.push(event.clone());
                rows.push(row);
            }
            Event::Comm(comm) => match rows.last_mut() {
                Some(row) if row.len() == 1 => row.push(event.clone()),
                _ => panic!("a COMM follows the event of its row: {comm:?}"),
            },
        }
    }
    rows
}

/// The COMM of the row `row`, or `None` when the row did not fire.
pub fn comm_of(row: &[Event]) -> Option<&COMM> {
    match row {
        [Event::IoEvent(_), Event::Comm(comm)] => Some(comm),
        _ => None,
    }
}

/// The charges `charges` in comparable form. The function removes each search of zero phlo, and
/// it sorts each run of searches by phlo. The other charges keep their order.
pub fn comparable_charges(charges: &[Cost]) -> Vec<Cost> {
    let search = search_cost(SearchWork::default()).operation;
    let mut kept: Vec<Cost> = charges
        .iter()
        .filter(|charge| !(charge.operation == search && charge.value == 0))
        .cloned()
        .collect();
    for run in
        kept.chunk_by_mut(|left, right| left.operation == search && right.operation == search)
    {
        run.sort_by_key(|charge| charge.value);
    }
    kept
}

/// The event log of `space`, read through a soft checkpoint. The log and the produce counters of
/// the space do not change.
pub async fn logged_events(
    space: &impl ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
) -> Vec<Event> {
    let checkpoint = space.create_soft_checkpoint().await;
    let events = checkpoint.log.clone();
    space
        .revert_to_soft_checkpoint(checkpoint)
        .await
        .expect("the space restores its soft checkpoint");
    events
}

/// The environment of one job over the environment `env`: the cost manager `cost` and fresh job
/// charges, as the runtime gives each job.
pub fn job_env(env: &SpaceEnv, cost: &CostManager) -> SpaceEnv {
    SpaceEnv {
        cost: cost.clone(),
        charges: JobCharges::new(),
        ..env.clone()
    }
}

/// Runs `job` in the scope of the search charger of the cost manager of `env`, as the runtime
/// runs a space job. It returns the output of the job and the charges of the job, in charge order.
pub async fn charged_job<F: Future>(env: &SpaceEnv, job: F) -> (F::Output, Vec<Cost>) {
    env.cost.clear_log();
    let output = search_charge::charged(search_charger(&env.cost), job).await;
    let charges = env.cost.get_log();
    assert!(
        charges.len() < CHARGE_LOG_CAP,
        "the charge log of a job holds every charge"
    );
    (output, charges)
}

/// Runs `op` with `agent` in one job over `env`, and returns its result and its evidence. `space`
/// is the play space of `env`. The job has fresh job charges ([`job_env`]), and it runs in the
/// scope of the search charger ([`charged_job`]).
pub async fn agent_evidence(
    space: &impl ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
    agent: &dyn SpaceAgent,
    env: &SpaceEnv,
    op: SpaceOp,
) -> (Result<SpaceOutcome, SpaceError>, Evidence) {
    let logged = logged_events(space).await.len();
    let job = job_env(env, &env.cost);
    let (result, charges) = charged_job(&job, run(agent, &job, op)).await;
    let mut events = logged_events(space).await;
    assert!(
        events.len() >= logged,
        "the job keeps the event log of the space"
    );
    let events = events.split_off(logged);
    (result, Evidence { events, charges })
}
