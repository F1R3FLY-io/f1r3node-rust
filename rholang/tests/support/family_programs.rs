//! The family programs of the native suites (decision 47 design v2, section 6, and P7), and the
//! profiles that compose them (decision 146).
//!
//! Each program creates a space of one family, draws the names `a` to `e` from it, and runs the
//! parts of its discipline, a same-space join and the part of its outer store. The values on
//! `out` go to the public channel [`OUT`]. `reified_native_spaces.rs` plays them with the
//! `default` qualifier, and the P7 suites play them with `temp`.
//!
//! Added by decision 146 (kind kit, finding F11): a profile holds the test texts of one family.
//! It composes the row of the store and the row of the discipline, as the engine composes
//! `GenericSpace<S, D>`. The registry gives the families ([`Family::registered`]) and the
//! qualifiers of each family ([`Family::supports_qualifier`]). A kind adds one row for a new
//! store and one row for a new discipline ([`Profiles::with`]). The kind kit
//! (`support::kind_kit`) then checks its families. The kind kit names no built-in store and no
//! built-in discipline. It reads them from the rows of [`Profiles::built_in`].

use std::borrow::Cow;
use std::fmt;

use models::rust::space_factory_urn::SpaceQualifier;
use rholang::rust::interpreter::spaces::families::Family;

use super::native::{AMPLE_LIMIT, OUT};

// ─── Rows ──────────────────────────────────────────────────────────────────────────────────────

/// Added by decision 146: one part of a family program, with the labels of its deliveries on
/// `out`. The suites compare the deliveries of a play with these labels.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    /// The Rholang text of the part.
    pub source: &'static str,
    /// The labels that the part delivers in every interleaving.
    pub certain: &'static [&'static str],
    /// The labels that the part delivers in some interleavings only.
    pub optional: &'static [&'static str],
}

/// Added by decision 146: the payload shape that a store takes. It is a capability and not the
/// name of a kind, so the kind kit can read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Payload {
    /// The store takes values. Its families run the parts of their disciplines.
    Values,
    /// The store takes units only. Its families run the part of the store alone.
    Unit,
}

/// Added by decision 146: the parts of a discipline in the three blocks of `support::blocks`,
/// over the names `a` to `d` of a stored space.
#[derive(Clone, Copy, Debug)]
pub struct BlockParts {
    /// Block 1: records on `a` and a waiter on `b`.
    pub state: &'static str,
    /// Block 2: a take of a record of `a`, a store, and a send that fires the waiter on `b`.
    pub touch: &'static str,
    /// Block 3: a join of `d` and `a`.
    pub join: &'static str,
}

/// Added by decision 146: the row of one outer store. Each family of the store takes its store
/// texts from this row.
#[derive(Clone, Copy, Debug)]
pub struct StoreProfile {
    /// The name of the store in a factory URN: `<S as OuterStore>::NAME`.
    pub name: &'static str,
    /// The named params that the constructor of the store needs, or the empty text.
    pub params: &'static str,
    /// The part of a family program that exercises the store. A store of values runs it over the
    /// name `e`. A store of units runs it over the handle `S` and the names `x` and `y`.
    pub part: Part,
    /// The payload shape that the store takes.
    pub payload: Payload,
    /// True when the store keeps the routed layout (A5). Each channel then has one data channel
    /// `D(sid,k)` and one counter `S(sid,k)`. The merge rows of the kind kit read both, so they
    /// run only on such a store. A store with a layout of its own pins its merge row in its own
    /// suite.
    pub routed: bool,
    /// The label of the result that [`StoreProfile::part`] delivers. The play checks look for it.
    pub result: &'static str,
    /// Block 1 of the stored family of the store, over `space`, `a` and `b`. The text is empty
    /// for a store whose layout needs no stored state of its own.
    pub state: &'static str,
    /// Block 2 of the stored family of the store. It delivers `take` and `fired`.
    pub touch: &'static str,
    /// The part that the store adds to block 3 of `support::blocks`, over the name `c`, or the
    /// empty text.
    pub block: &'static str,
}

/// Added by decision 146: the row of one discipline. Each family of the discipline takes its
/// discipline texts from this row.
#[derive(Clone, Copy, Debug)]
pub struct DisciplineProfile {
    /// The name of the discipline in a factory URN: `<D as Discipline>::NAME`.
    pub name: &'static str,
    /// The named params that the constructor of the discipline needs, or the empty text.
    pub params: &'static str,
    /// The part of a family program that exercises the discipline, over the names `a` and `b`.
    /// Each interleaving delivers the labels `take` and `peek`.
    pub part: Part,
    /// The same-space join of a family program, over the names `c` and `d`.
    pub join: Part,
    /// Block 2 of the warm and cold check of the kind kit, over the stored name `a`. It takes one
    /// record that the part leaves on `a`, delivers `again`, and stores one record back.
    pub again: &'static str,
    /// Block 1 of the stored family of the discipline, over `space`, `a` and `b`. The text is
    /// empty for a discipline without a stored family.
    pub state: &'static str,
    /// Block 2 of the stored family of the discipline. It delivers `take` and `fired`.
    pub touch: &'static str,
    /// The parts of the discipline in the three blocks of `support::blocks`.
    pub blocks: BlockParts,
    /// Two sample values that the discipline stores. The branches of a merge row send them. Two
    /// equal values say that the discipline keeps them as one class, so one take retires both.
    pub values: [&'static str; 2],
    /// The query of a take of the merge rows: the empty text, or a query that both values pass.
    pub query: &'static str,
    /// True when each operation on a collection bumps its counter:
    /// `<D as Discipline>::USES_COUNTER`.
    pub ordered: bool,
}

/// The join of `c` and `d` that every family program runs.
pub const JOIN: &str = r#"for (@p <- c & @q <- d) { out!(["join", p, q]) } | c!(5) | d!(6)"#;

/// Added by decision 146: [`JOIN`] as the join part of a discipline row.
const JOIN_PART: Part = Part {
    source: JOIN,
    certain: &["join"],
    optional: &[],
};

/// Added by decision 146: the block parts of a discipline that stores two integers on `a`.
const INTEGER_BLOCKS: BlockParts = BlockParts {
    state: r#"a!(1) | a!(2) | for (@v <- b) { out!(["fired", v]) }"#,
    touch: r#"for (@x <- a) { out!(["take", x]) | a!(x + 10) } | b!(3)"#,
    join: r#"for (@p <- d & @q <- a) { out!(["join", p, q]) } | d!(5)"#,
};

/// Added by decision 146: block 2 of the warm and cold check of a discipline that stores
/// integers. The take stores the integer back with 10 added.
const INTEGER_AGAIN: &str = r#"for (@x <- a) { out!(["again", x]) | a!(x + 10) }"#;

/// Added by decision 146: the store part of the Array store and of the Vector store, over the
/// name `e`. It holds an allocation by `new` in `use`, and a persistent waiter (F11).
const ALLOCATION_PART: Part = Part {
    source: r#"use space { new n in { n!(1) | for (@v <- n) { out!(["alloc", v]) } } } |
for (@v <= e) { out!(["each", v]) } | e!(7)"#,
    certain: &["alloc", "each"],
    optional: &[],
};

/// Added by decision 146: the part of the Queue discipline and of the Stack discipline. `two`
/// fires only when the 2 reaches the head of `b`.
const HEAD_PART: Part = Part {
    source: r#"a!(1) | a!(2) | a!(3) |
for (@x <- a) { out!(["take", x]) } |
for (@y <<- a) { out!(["peek", y]) } |
for (@2 <- b) { out!(["two", 2]) } | b!(1) | b!(2)"#,
    certain: &["peek", "take"],
    optional: &["two"],
};

/// Added by decision 146: the row of the HashMap store. Its part parks a persistent waiter.
pub const HASHMAP_STORE: StoreProfile = StoreProfile {
    name: "hashmap",
    params: "",
    part: Part {
        source: r#"for (@v <= e) { out!(["each", v]) } | e!(7)"#,
        certain: &["each"],
        optional: &[],
    },
    payload: Payload::Values,
    routed: true,
    result: "each",
    state: "",
    touch: "",
    block: "",
};

/// Added by decision 146: the row of the PathMap store. Its parts make prefix deliveries
/// (decision 9.3), in a family program, in a stored family and in block 3. The store has a
/// layout of its own: each path has a data channel, and the token of the space replaces the
/// collection counters.
pub const PATHMAP_STORE: StoreProfile = StoreProfile {
    name: "pathmap",
    params: "",
    part: Part {
        source: r#"use space { @[*e, 1]!(5) | @[*e, 2]!(6) } | for (@v <- e) { out!(["prefix", v]) }"#,
        certain: &["prefix"],
        optional: &[],
    },
    payload: Payload::Values,
    routed: false,
    result: "prefix",
    state: r#"use space { @[*a, 1]!(5) | @[*a, 2]!(6) } | for (@v <- b) { out!(["fired", v]) }"#,
    touch: r#"for (@v <- a) { out!(["take", v]) } | use space { @[*b, 3]!(7) }"#,
    block: r#"use space { @[*c, 9]!(7) } | for (@v <- c) { out!(["prefix", v]) }"#,
};

/// Added by decision 146: the row of the Array store. An array needs its size (F7).
pub const ARRAY_STORE: StoreProfile = StoreProfile {
    name: "array",
    params: "size=8",
    part: ALLOCATION_PART,
    payload: Payload::Values,
    routed: true,
    result: "each",
    state: "",
    touch: "",
    block: "",
};

/// Added by decision 146: the row of the Vector store.
pub const VECTOR_STORE: StoreProfile = StoreProfile {
    name: "vector",
    params: "",
    part: ALLOCATION_PART,
    payload: Payload::Values,
    routed: true,
    result: "each",
    state: "",
    touch: "",
    block: "",
};

/// Added by decision 146: the row of the HashSet store. Its part adds one unit to `x` through
/// the handle and takes it, because the store takes units only (`reified_hashset.rs`).
pub const HASHSET_STORE: StoreProfile = StoreProfile {
    name: "hashset",
    params: "",
    part: Part {
        source: r#"S!?("produce", *x, []); for ( <- x) { out!(["took", 1]) }"#,
        certain: &["took"],
        optional: &[],
    },
    payload: Payload::Unit,
    routed: true,
    result: "took",
    state: "",
    touch: "",
    block: "",
};

/// Added by decision 146: the row of the Bag discipline. Its part is the runtime program of the
/// determinism suite (N9).
pub const BAG_DISCIPLINE: DisciplineProfile = DisciplineProfile {
    name: "bag",
    params: "",
    part: Part {
        source: r#"a!(3) | a!(1) | a!(2) | a!(1) | b!!(7) |
for (@x <- a) { out!(["take", x]) } |
for (@1 <- a) { out!(["one", 1]) } |
for (@y <<- a) { out!(["peek", y]) } |
for (@z <- b) { out!(["persistent", z]) } |
for (@w <<- b) { out!(["peek persistent", w]) }"#,
        certain: &["one", "peek", "peek persistent", "persistent", "take"],
        optional: &[],
    },
    join: JOIN_PART,
    again: INTEGER_AGAIN,
    state: "",
    touch: "",
    blocks: INTEGER_BLOCKS,
    values: ["1", "2"],
    query: "",
    ordered: false,
};

/// Added by decision 146: the row of the Queue discipline. Its stored family is the queue of
/// the restart suites (design v3 section 10).
pub const QUEUE_DISCIPLINE: DisciplineProfile = DisciplineProfile {
    name: "queue",
    params: "",
    part: HEAD_PART,
    join: JOIN_PART,
    again: INTEGER_AGAIN,
    state: r#"a!(1) | a!(2) | a!(3) | for (@2 <- b) { out!(["fired", 2]) }"#,
    touch: r#"for (@x <- a) { out!(["take", x]) | a!(x + 10) } | b!(2)"#,
    blocks: INTEGER_BLOCKS,
    values: ["1", "2"],
    query: "",
    ordered: true,
};

/// Added by decision 146: the row of the Stack discipline.
pub const STACK_DISCIPLINE: DisciplineProfile = DisciplineProfile {
    name: "stack",
    params: "",
    part: HEAD_PART,
    join: JOIN_PART,
    again: INTEGER_AGAIN,
    state: "",
    touch: "",
    blocks: INTEGER_BLOCKS,
    values: ["1", "2"],
    query: "",
    ordered: true,
};

/// Added by decision 146: the row of the Set discipline. `class` fires only when a 1 is left
/// for it. The two sample values are equal, so a merged set holds two members of one class.
pub const SET_DISCIPLINE: DisciplineProfile = DisciplineProfile {
    name: "set",
    params: "",
    part: Part {
        source: r#"a!(3) | a!(1) | a!(2) | a!(1) | b!!(7) |
for (@1 <- a) { out!(["class", 1]) } |
for (@x <- a) { out!(["take", x]) } |
for (@y <<- a) { out!(["peek", y]) } |
for (@z <- b) { out!(["persistent", z]) }"#,
        certain: &["peek", "persistent", "take"],
        optional: &["class"],
    },
    join: JOIN_PART,
    again: INTEGER_AGAIN,
    state: r#"a!(1) | a!(1) | a!(2) | for (@3 <- b) { out!(["fired", 3]) }"#,
    touch: r#"for (@1 <- a) { out!(["take", 1]) | a!(11) } | b!(3)"#,
    blocks: INTEGER_BLOCKS,
    values: ["1", "1"],
    query: "",
    ordered: false,
};

/// Added by decision 146: the row of the Cell discipline. A cell holds one record, so block 1
/// stores one.
pub const CELL_DISCIPLINE: DisciplineProfile = DisciplineProfile {
    name: "cell",
    params: "",
    part: Part {
        source: r#"a!(1) | for (@x <- a) { out!(["take", x]) | a!(x + 1) } |
for (@y <<- b) { out!(["peek", y]) } | b!(5)"#,
        certain: &["peek", "take"],
        optional: &[],
    },
    join: JOIN_PART,
    again: INTEGER_AGAIN,
    state: "",
    touch: "",
    blocks: BlockParts {
        state: r#"a!(1) | for (@v <- b) { out!(["fired", v]) }"#,
        touch: INTEGER_BLOCKS.touch,
        join: INTEGER_BLOCKS.join,
    },
    values: ["1", "2"],
    query: "",
    ordered: true,
};

/// Added by decision 146: the row of the PriorityQueue discipline. `lane` fires only when the
/// take leaves the record of priority 1.
pub const PRIORITY_QUEUE_DISCIPLINE: DisciplineProfile = DisciplineProfile {
    name: "priorityqueue",
    params: "",
    part: Part {
        source: r#"a!(1; priority=1) | a!(2; priority=0) | a!(3) |
for (@x <- a) { out!(["take", x]) } |
for (@y <<- a) { out!(["peek", y]) } |
for (@z <- a ~ (; priority=1)) { out!(["lane", z]) } |
for (@2 <- b ~ (; priority=0)) { out!(["two", 2]) } | b!(1) | b!(2; priority=0)"#,
        certain: &["peek", "take", "two"],
        optional: &["lane"],
    },
    join: JOIN_PART,
    again: INTEGER_AGAIN,
    state: r#"a!(1; priority=1) | a!(2; priority=0) | a!(3) |
for (@z <- b ~ (; priority=0)) { out!(["fired", z]) }"#,
    touch: r#"for (@x <- a) { out!(["take", x]) | a!(x + 10; priority=1) } | b!(9; priority=0)"#,
    blocks: INTEGER_BLOCKS,
    values: ["1", "2"],
    query: "",
    ordered: true,
};

/// Added by decision 146: the row of the VectorDB discipline, for a space of two dimensions
/// with the default metric `cosine`. Its part holds the single-collection query shapes that a
/// source program can write (design v3 4.4 and 4.5). The shapes are single mode, a peek, a
/// threshold, a radius over a persistent record, and a list of all records with scores. Only a
/// linear bind takes a query (`syntax-contract.md`), so the peek reads the canonical order. The
/// payload is the vector by default, and `embedding` gives the vector of the document. Each
/// bind of its join has a query of its own. Its take of the warm and cold check has no query,
/// so it takes the record that the part leaves on `a`.
pub const VECTORDB_DISCIPLINE: DisciplineProfile = DisciplineProfile {
    name: "vectordb",
    params: "capacity=16, dimensions=2",
    part: Part {
        source: r#"a!([1.0, 0.0]) | a!([0.6, 0.8]) | a!("doc"; embedding=[0.0, 1.0]) | b!!([1.0, 1.0]) |
for (@x <- a ~ ([1.0, 0.0])) { out!(["take", x]) } |
for (@y <<- a) { out!(["peek", y]) } |
for (@z <- a ~ ([1.0, 0.0]; threshold=0.5)) { out!(["near", z]) } |
for (@w <- b ~ ([1.0, 1.0]; metric="euclidean", radius=0.5)) { out!(["persistent", w]) } |
for (@all <- b ~ ([1.0, 1.0]; results="all", scores=true)) { out!(["all", all]) }"#,
        certain: &["take", "peek", "near", "persistent", "all"],
        optional: &[],
    },
    join: Part {
        source: r#"for (@p <- c ~ ([1.0, 0.0]) & @q <- d ~ ([0.0, 1.0])) { out!(["join", p, q]) } |
c!([1.0, 0.0]) | d!([0.0, 1.0])"#,
        certain: &["join"],
        optional: &[],
    },
    again: r#"for (@x <- a) { out!(["again", x]) | a!([0.0, 2.0]) }"#,
    state: VECTORDB_BLOCKS.state,
    touch: VECTORDB_BLOCKS.touch,
    blocks: VECTORDB_BLOCKS,
    values: ["[1.0, 0.0]", "[0.6, 0.8]"],
    query: " ~ ([1.0, 0.0]; threshold=0.5)",
    ordered: false,
};

/// Added by decision 146: the block parts of the VectorDB discipline. Blocks 1 and 2 are the
/// two blocks of its stored family.
const VECTORDB_BLOCKS: BlockParts = BlockParts {
    state: r#"a!([1.0, 0.0]) | a!([0.6, 0.8]) |
for (@w <- b ~ ([0.0, 1.0]; threshold=0.9)) { out!(["fired", w]) }"#,
    touch: r#"for (@x <- a ~ ([1.0, 0.0])) { out!(["take", x]) | a!([0.0, 2.0]) } | b!([0.0, 1.0])"#,
    join: r#"for (@p <- d & @q <- a) { out!(["join", p, q]) } | d!([1.0, 1.0])"#,
};

// ─── Profiles ──────────────────────────────────────────────────────────────────────────────────

/// Added by decision 146: the rows of the stores and of the disciplines. A registered family
/// has a profile when the rows of its store and of its discipline are present.
#[derive(Clone, Debug)]
pub struct Profiles {
    stores: Vec<&'static StoreProfile>,
    disciplines: Vec<&'static DisciplineProfile>,
}

impl Profiles {
    /// The rows of the built-in stores and disciplines: five store rows and seven discipline
    /// rows, in family-index order. The kind kit reads the built-in kinds from these rows only.
    pub fn built_in() -> Profiles {
        Profiles {
            stores: vec![
                &HASHMAP_STORE,
                &PATHMAP_STORE,
                &ARRAY_STORE,
                &VECTOR_STORE,
                &HASHSET_STORE,
            ],
            disciplines: vec![
                &BAG_DISCIPLINE,
                &QUEUE_DISCIPLINE,
                &STACK_DISCIPLINE,
                &SET_DISCIPLINE,
                &CELL_DISCIPLINE,
                &PRIORITY_QUEUE_DISCIPLINE,
                &VECTORDB_DISCIPLINE,
            ],
        }
    }

    /// These rows with the rows `stores` and `disciplines` after them. A kind calls it with one
    /// row for each store and each discipline that it brings.
    pub fn with(
        mut self,
        stores: &[&'static StoreProfile],
        disciplines: &[&'static DisciplineProfile],
    ) -> Profiles {
        self.stores.extend_from_slice(stores);
        self.disciplines.extend_from_slice(disciplines);
        self
    }

    /// The profile of `family`: the rows with the names of its URN. A family without both rows
    /// has no profile.
    pub fn of(&self, family: &'static Family) -> Option<KindProfile> {
        let urn = family.urn();
        let store = self
            .stores
            .iter()
            .copied()
            .find(|store| store.name == urn.outer.as_str())?;
        let discipline = self
            .disciplines
            .iter()
            .copied()
            .find(|discipline| discipline.name == urn.inner.as_str())?;
        Some(KindProfile {
            family,
            store,
            discipline,
        })
    }

    /// The profile of each registered family with both rows. The plain families come first, by
    /// store row and then by discipline row, so each family program keeps its index. The other
    /// families follow in the same row order.
    pub fn registered(&self) -> Vec<KindProfile> {
        let families: Vec<&'static Family> = Family::registered().collect();
        let mut plain = Vec::with_capacity(families.len());
        let mut other = Vec::with_capacity(families.len());
        for &store in &self.stores {
            for &discipline in &self.disciplines {
                let found = families.iter().copied().find(|family| {
                    let urn = family.urn();
                    urn.outer.as_str() == store.name && urn.inner.as_str() == discipline.name
                });
                let Some(family) = found else {
                    continue;
                };
                let profile = KindProfile {
                    family,
                    store,
                    discipline,
                };
                match profile.plain() {
                    true => plain.push(profile),
                    false => other.push(profile),
                }
            }
        }
        plain.append(&mut other);
        plain
    }

    /// The URN of each registered family without a profile. A suite of a kind checks that this
    /// list is empty, so no family misses the cross-cutting checks.
    pub fn missing(&self) -> Vec<String> {
        Family::registered()
            .filter(|family| self.of(family).is_none())
            .map(|family| family.urn().to_string())
            .collect()
    }

    /// The profile of the registered family `store:discipline`. A suite picks one family by its
    /// names with it.
    pub fn family(&self, store: &str, discipline: &str) -> KindProfile {
        self.registered()
            .into_iter()
            .find(|profile| profile.store.name == store && profile.discipline.name == discipline)
            .unwrap_or_else(|| panic!("{store}:{discipline}: a registered family with a profile"))
    }

    /// The plain families, in the order of [`Profiles::registered`]: the 24 family programs of
    /// the built-in rows.
    pub fn plain(&self) -> Vec<KindProfile> {
        self.registered()
            .into_iter()
            .filter(KindProfile::plain)
            .collect()
    }

    /// The registered families of the store row `store`, in discipline row order.
    pub fn on_store(&self, store: &str) -> Vec<KindProfile> {
        let mut profiles = self.registered();
        profiles.retain(|profile| profile.store.name == store);
        profiles.sort_by_key(|profile| self.discipline_index(profile.discipline.name));
        profiles
    }

    /// The plain families of the store row `store`, in discipline row order.
    pub fn plain_on(&self, store: &str) -> Vec<KindProfile> {
        let mut profiles = self.on_store(store);
        profiles.retain(KindProfile::plain);
        profiles
    }

    /// The registered families whose store takes units only, in the order of
    /// [`Profiles::registered`].
    pub fn units(&self) -> Vec<KindProfile> {
        self.registered()
            .into_iter()
            .filter(|profile| profile.store.payload == Payload::Unit)
            .collect()
    }

    /// The store rows that take values, in row order. A property draws a store from them.
    pub fn value_stores(&self) -> Vec<&'static StoreProfile> {
        self.stores
            .iter()
            .copied()
            .filter(|store| store.payload == Payload::Values)
            .collect()
    }

    /// The discipline rows without a query, in row order. A property draws a discipline from
    /// them.
    pub fn plain_disciplines(&self) -> Vec<&'static DisciplineProfile> {
        self.disciplines
            .iter()
            .copied()
            .filter(|discipline| discipline.query.is_empty())
            .collect()
    }

    /// The stored families of the restart and rehydration suites, in order (design v3 section
    /// 10, `reified_restart_rehydrate.rs`). First comes each discipline row with a stored state,
    /// on its first durable family whose store row holds none. Then comes each store row with a
    /// stored state, on its first durable family. The built-in rows give a queue, a set, a
    /// priority queue, a VectorDB space and a PathMap space.
    pub fn stored(&self) -> Vec<StoredFamily> {
        let durable: Vec<KindProfile> = self
            .registered()
            .into_iter()
            .filter(KindProfile::durable)
            .collect();
        let mut stored = Vec::with_capacity(self.stores.len() + self.disciplines.len());
        for discipline in &self.disciplines {
            if discipline.state.is_empty() {
                continue;
            }
            stored.extend(
                durable
                    .iter()
                    .find(|profile| {
                        profile.discipline.name == discipline.name && profile.store.state.is_empty()
                    })
                    .and_then(KindProfile::stored),
            );
        }
        for store in &self.stores {
            if store.state.is_empty() {
                continue;
            }
            stored.extend(
                durable
                    .iter()
                    .find(|profile| profile.store.name == store.name)
                    .and_then(KindProfile::stored),
            );
        }
        stored
    }

    /// The index of the discipline row `name`.
    fn discipline_index(&self, name: &str) -> usize {
        self.disciplines
            .iter()
            .position(|discipline| discipline.name == name)
            .expect("a profile holds a discipline row of its set")
    }
}

/// Added by decision 146: the profile of one registered family, composed from the row of its
/// store and the row of its discipline.
#[derive(Clone, Copy)]
pub struct KindProfile {
    /// The registered family. It gives the URN, the factory and the qualifiers.
    pub family: &'static Family,
    /// The row of the store of the family.
    pub store: &'static StoreProfile,
    /// The row of the discipline of the family.
    pub discipline: &'static DisciplineProfile,
}

/// The Debug form of a profile is its label, so the message of a property case stays short.
impl fmt::Debug for KindProfile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.store.name, self.discipline.name)
    }
}

impl KindProfile {
    /// The label of the family in the messages and the deploy labels of the suites:
    /// `store:discipline`.
    pub fn label(&self) -> String { format!("{}:{}", self.store.name, self.discipline.name) }

    /// The factory URN of the family, as the registry holds it.
    pub fn urn(&self) -> &'static str { self.family.factory().urn }

    /// True for a plain family: its store takes values and its discipline has no query. The
    /// family programs of the plain families keep the index that the suites pin.
    pub fn plain(&self) -> bool {
        self.store.payload == Payload::Values && self.discipline.query.is_empty()
    }

    /// True when the family program plays with `qualifier`. The registry says which qualifiers
    /// the family takes. A program of values runs its parts in parallel, which a `seq` space
    /// refuses.
    pub fn plays(&self, qualifier: SpaceQualifier) -> bool {
        self.family.supports_qualifier(qualifier)
            && match (self.store.payload, qualifier) {
                (Payload::Values, SpaceQualifier::Seq) => false,
                (Payload::Values, SpaceQualifier::Default | SpaceQualifier::Temp)
                | (Payload::Unit, _) => true,
            }
    }

    /// True when the family keeps values in a durable space: its store takes values, and the
    /// registry gives it the `default` qualifier. The checks over a stored space need both.
    pub fn durable(&self) -> bool {
        match (
            self.store.payload,
            self.family.supports_qualifier(SpaceQualifier::Default),
        ) {
            (Payload::Values, true) => true,
            (Payload::Values, false) | (Payload::Unit, _) => false,
        }
    }

    /// The phlo limit of a play of the family program. A program of units gets the limit of the
    /// Seq suite, as the suites give it to each deploy that creates a space of units.
    pub fn limit(&self) -> u64 {
        match self.store.payload {
            Payload::Values => AMPLE_LIMIT,
            Payload::Unit => 20 * AMPLE_LIMIT,
        }
    }

    /// The named params of the constructor: the params of the store row, then the params of the
    /// discipline row.
    pub fn params(&self) -> String {
        [self.store.params, self.discipline.params]
            .into_iter()
            .filter(|params| !params.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The constructor of the factory call with the qualifier `qualifier` and the params of
    /// both rows.
    pub fn constructor(&self, qualifier: SpaceQualifier) -> String {
        self.constructor_with(qualifier, "")
    }

    /// The constructor of [`KindProfile::constructor`] with the text `theory` after the
    /// qualifier: the empty text, or a theory argument with its comma (`reified_theory.rs`).
    pub fn constructor_with(&self, qualifier: SpaceQualifier, theory: &str) -> String {
        let qualifier = qualifier.as_str();
        let params = self.params();
        match params.is_empty() {
            true => format!("\"{qualifier}\"{theory}"),
            false => format!("\"{qualifier}\"{theory}; {params}"),
        }
    }

    /// The parts of the family program, in program order. A store of values gives the
    /// discipline part, the join and the store part. A store of units gives the store part alone.
    pub fn parts(&self) -> Vec<Part> {
        match self.store.payload {
            Payload::Values => vec![self.discipline.part, self.discipline.join, self.store.part],
            Payload::Unit => vec![self.store.part],
        }
    }

    /// The body of the family program: the texts of [`KindProfile::parts`] in parallel.
    pub fn body(&self) -> String {
        self.parts()
            .iter()
            .map(|part| part.source)
            .collect::<Vec<_>>()
            .join(" |\n")
    }

    /// The program of the family with the qualifier `qualifier`. A store of values gives the
    /// frame of [`space_program`], and a store of units the frame of [`unit_program`].
    pub fn program(&self, qualifier: SpaceQualifier) -> String {
        let constructor = self.constructor(qualifier);
        match self.store.payload {
            Payload::Values => space_program(self.urn(), &constructor, &self.body()),
            Payload::Unit => unit_program(self.urn(), &constructor, &self.body()),
        }
    }

    /// Added by decision 93 (decision 111): true when `labels`, in bytewise order, are the labels
    /// that the family program delivers in some interleaving. These are the certain labels of
    /// each part, with any subset of their optional labels.
    pub fn allows(&self, labels: &[String]) -> bool {
        let parts = self.parts();
        let certain: Vec<&str> = parts
            .iter()
            .flat_map(|part| part.certain.iter().copied())
            .collect();
        let optional: Vec<&str> = parts
            .iter()
            .flat_map(|part| part.optional.iter().copied())
            .collect();
        (0..1usize << optional.len()).any(|subset| {
            let mut expected = certain.clone();
            expected.extend(
                optional
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| subset >> index & 1 == 1)
                    .map(|(_, label)| *label),
            );
            expected.sort_unstable();
            labels.iter().map(String::as_str).eq(expected)
        })
    }

    /// The labels that the play checks look for in the deliveries of the family program. A
    /// program of values shows the take and the peek of its discipline, its join and the result
    /// of its store. A program of units shows the certain labels of its store part.
    pub fn wanted(&self) -> Vec<&'static str> {
        match self.store.payload {
            Payload::Values => {
                let mut wanted = Vec::with_capacity(3 + self.discipline.join.certain.len());
                wanted.extend(["take", "peek"]);
                wanted.extend(self.discipline.join.certain);
                wanted.push(self.store.result);
                wanted
            }
            Payload::Unit => self.store.part.certain.to_vec(),
        }
    }

    /// The stored family of the profile, with the `default` qualifier. The store row gives the
    /// state when it holds one, because that state exercises the layout of the store. Else the
    /// discipline row gives it. The label is the name of the row that gives the state. A
    /// profile without a stored state on both rows has no stored family. A family that keeps no
    /// values in a durable space has none either ([`KindProfile::durable`]), because the state
    /// holds values and outlives its deploy.
    pub fn stored(&self) -> Option<StoredFamily> {
        let (label, state, touch) = match (
            self.durable(),
            self.store.state.is_empty(),
            self.discipline.state.is_empty(),
        ) {
            (true, false, _) => (self.store.name, self.store.state, self.store.touch),
            (true, true, false) => (
                self.discipline.name,
                self.discipline.state,
                self.discipline.touch,
            ),
            (true, true, true) | (false, _, _) => return None,
        };
        Some(StoredFamily {
            label,
            urn: self.urn(),
            ctor: Cow::Owned(self.constructor(SpaceQualifier::Default)),
            state,
            touch,
        })
    }
}

// ─── Frames ────────────────────────────────────────────────────────────────────────────────────

/// A deploy that creates a space of the family `urn` with the constructor `ctor`, draws the
/// names `a` to `e` from it, and runs `body`. The values on `out` go to the public channel
/// [`OUT`].
pub fn space_program(urn: &str, ctor: &str, body: &str) -> String {
    format!(
        r#"new factory(`{urn}`), out in {{
  for (space <- factory!?({ctor})) {{
    for (a <- space!?("gensym")) {{
      for (b <- space!?("gensym")) {{
        for (c <- space!?("gensym")) {{
          for (d <- space!?("gensym")) {{
            for (e <- space!?("gensym")) {{
              {body}
            }}
          }}
        }}
      }}
    }}
  }} |
  for (@value <= out) {{ @"{OUT}"!(value) }}
}}"#
    )
}

/// Added by decision 146: a deploy that creates a space `S` of the family `urn` with the
/// constructor `ctor`. It draws the names `x` and `y` of `S`, and runs `body`
/// (`reified_hashset.rs`). It is the frame of a family whose store takes units only. The values
/// on `out` go to the public channel [`OUT`].
pub fn unit_program(urn: &str, ctor: &str, body: &str) -> String {
    format!(
        r#"new factory(`{urn}`), out in {{
  for (S <- factory!?({ctor})) {{
    for (x <- S!?("gensym"); y <- S!?("gensym")) {{
      {body}
    }}
  }} |
  for (@value <= out) {{ @"{OUT}"!(value) }}
}}"#
    )
}

/// A family whose state outlives its deploy (P7, design v3 W6). Block 1 creates a space of the
/// family, leaves records on `a` and a waiter on `b`, and stores the handle and both names on a
/// public channel. Block 2 calls the handle method `config` and touches the stored state: it
/// takes a record, fires the waiter, and stores a record. The values on `out` go to the public
/// channel [`OUT`] as pairs `[label, value]`.
pub struct StoredFamily {
    /// The label of the family in the outputs and the stash channel.
    pub label: &'static str,
    /// The factory URN.
    pub urn: &'static str,
    /// The constructor of the factory call: the literal of a suite, or the text that a profile
    /// composes ([`KindProfile::stored`]).
    pub ctor: Cow<'static, str>,
    /// The records and the waiter of block 1, over `space`, `a` and `b`.
    pub state: &'static str,
    /// The operations of block 2, over `space`, `a` and `b`. They deliver `take` and `fired`.
    pub touch: &'static str,
}

impl StoredFamily {
    /// The public channel that holds the handle and the names `a` and `b`.
    pub fn stash(&self) -> String { format!("rrs-p7-stored-{}", self.label) }

    /// Block 1: the creation of the space, its state, and the stash.
    pub fn creation(&self) -> String {
        format!(
            r#"new factory(`{urn}`), out in {{
  for (space <- factory!?({ctor})) {{
    for (a <- space!?("gensym")) {{
      for (b <- space!?("gensym")) {{
        @"{stash}"!(*space, *a, *b) | {state}
      }}
    }}
  }} |
  for (@value <= out) {{ @"{OUT}"!(["{label}", value]) }}
}}"#,
            urn = self.urn,
            ctor = self.ctor,
            stash = self.stash(),
            state = self.state,
            label = self.label,
        )
    }

    /// Block 2: the handle call `config` and the operations of [`StoredFamily::touch`] over the
    /// stored handle and names.
    pub fn touching(&self) -> String {
        self.with_stash(&format!("{} | {}", CONFIG_CALL, self.touch))
    }

    /// A deploy that runs `body` over the stored handle `space` and the names `a` and `b`, with
    /// the values on `out` forwarded to [`OUT`] under the label of the family.
    pub fn with_stash(&self, body: &str) -> String {
        format!(
            r#"new out in {{
  for (space, a, b <<- @"{stash}") {{
    {body}
  }} |
  for (@value <= out) {{ @"{OUT}"!(["{label}", value]) }}
}}"#,
            stash = self.stash(),
            label = self.label,
        )
    }
}

/// The handle call `config` of block 2, which delivers `config` with the config map.
pub const CONFIG_CALL: &str = r#"for (@config <- space!?("config")) { out!(["config", config]) }"#;

// ─── The reference agent (P9) ──────────────────────────────────────────────────────────────────

/// The reference agent: the example program of the repository.
pub const REFERENCE_AGENT: &str =
    include_str!("../../../examples/reified_rspaces/agent_hashmap_bag.rho");

/// The comment that starts the demo of the reference agent. The kit runs the definitions before
/// it, without the demo.
pub const DEMO_MARKER: &str = "  // Demo:";

/// The deploy that creates one instance of the reference agent and publishes it on
/// `@"kit-agent"`, as the conformance kit does (`reified_agent_conformance.rs`).
pub fn reference_agent_creation() -> String {
    let (definitions, _) = REFERENCE_AGENT
        .split_once(DEMO_MARKER)
        .expect("the reference agent marks its demo");
    format!(
        "{definitions}  for (space <- agentHashmapBag!?(\"default\")) {{ @\"kit-agent\"!(*space) }}\n}}\n"
    )
}

/// The deploy that draws the names `x` and `y` from the agent space and publishes them on
/// `@"kit-names"`, as the conformance kit does.
pub const KIT_NAMES: &str = r#"new names in {
  for (space <<- @"kit-agent") { use space { new x, y in { names!([*x, *y]) } } } |
  for (@ns <- names) { @"kit-names"!(ns) }
}"#;

/// `body` with the names of the agent space bound to `x` and `y`.
pub fn with_kit_names(body: &str) -> String {
    format!("for (@[x, y] <<- @\"kit-names\") {{\n{body}\n}}")
}

/// The six deploys of a run of the conformance kit: the creation of the agent, its names, a send,
/// a take, a parked peek and a send that wakes the peek. The values go to [`OUT`].
pub fn kit_deploys() -> Vec<String> {
    vec![
        reference_agent_creation(),
        KIT_NAMES.to_string(),
        with_kit_names("@x!(1, 2)"),
        with_kit_names(&format!("for (@a, @b <- @x) {{ @\"{OUT}\"!([a, b]) }}")),
        with_kit_names(&format!("for (@a <<- @y) {{ @\"{OUT}\"!(a) }}")),
        with_kit_names("@y!(3)"),
    ]
}
