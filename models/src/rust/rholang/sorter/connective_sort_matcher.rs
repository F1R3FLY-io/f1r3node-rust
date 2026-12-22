// See models/src/main/scala/coop/rchain/models/rholang/sorter/ConnectiveSortMatcher.scala

use super::par_sort_matcher::ParSortMatcher;
use super::score_tree::{Score, ScoreAtom, ScoredTerm, Tree};
use super::sortable::Sortable;
use crate::rhoapi::connective::ConnectiveInstance;
use crate::rhoapi::{Connective, Par};

pub struct ConnectiveSortMatcher;

impl Sortable<Connective> for ConnectiveSortMatcher {
    fn sort_match(c: &Connective) -> ScoredTerm<Connective> {
        match &c.connective_instance {
            Some(ConnectiveInstance::ConnAndBody(cb)) => {
                let (terms, scores): (Vec<Par>, Vec<Tree<ScoreAtom>>) = cb
                    .ps
                    .iter()
                    .map(|p| {
                        let s = ParSortMatcher::sort_match(p);
                        (s.term, s.score)
                    })
                    .unzip();

                ScoredTerm {
                    term: Connective {
                        connective_instance: Some(ConnectiveInstance::ConnAndBody(
                            crate::rhoapi::ConnectiveBody { ps: terms },
                        )),
                    },
                    score: Tree::<ScoreAtom>::create_node_from_i32(Score::CONNECTIVE_AND, scores),
                }
            }

            Some(ConnectiveInstance::ConnOrBody(cb)) => {
                let (terms, scores): (Vec<Par>, Vec<Tree<ScoreAtom>>) = cb
                    .ps
                    .iter()
                    .map(|p| {
                        let s = ParSortMatcher::sort_match(p);
                        (s.term, s.score)
                    })
                    .unzip();

                ScoredTerm {
                    term: Connective {
                        connective_instance: Some(ConnectiveInstance::ConnOrBody(
                            crate::rhoapi::ConnectiveBody { ps: terms },
                        )),
                    },
                    score: Tree::<ScoreAtom>::create_node_from_i32(Score::CONNECTIVE_OR, scores),
                }
            }

            Some(ConnectiveInstance::ConnNotBody(p)) => {
                let scored_par = ParSortMatcher::sort_match(p);
                ScoredTerm {
                    term: Connective {
                        connective_instance: Some(ConnectiveInstance::ConnNotBody(scored_par.term)),
                    },
                    score: Tree::<ScoreAtom>::create_node_from_i32(Score::CONNECTIVE_NOT, vec![
                        scored_par.score,
                    ]),
                }
            }

            Some(ConnectiveInstance::VarRefBody(v)) => ScoredTerm {
                term: Connective {
                    connective_instance: Some(ConnectiveInstance::VarRefBody(v.clone())),
                },
                score: Tree::<ScoreAtom>::create_node_from_i64s(vec![
                    Score::CONNECTIVE_VARREF as i64,
                    v.index as i64,
                    v.depth as i64,
                ]),
            },

            Some(ConnectiveInstance::ConnBool(b)) => ScoredTerm {
                term: Connective {
                    connective_instance: Some(ConnectiveInstance::ConnBool(b.clone())),
                },
                score: Tree::<ScoreAtom>::create_node_from_i64s(vec![
                    Score::CONNECTIVE_BOOL as i64,
                    {
                        if *b {
                            1
                        } else {
                            0
                        }
                    },
                ]),
            },

            Some(ConnectiveInstance::ConnInt(b)) => ScoredTerm {
                term: Connective {
                    connective_instance: Some(ConnectiveInstance::ConnInt(b.clone())),
                },
                score: Tree::<ScoreAtom>::create_node_from_i64s(vec![
                    Score::CONNECTIVE_INT as i64,
                    {
                        if *b {
                            1
                        } else {
                            0
                        }
                    },
                ]),
            },

            Some(ConnectiveInstance::ConnString(b)) => ScoredTerm {
                term: Connective {
                    connective_instance: Some(ConnectiveInstance::ConnString(b.clone())),
                },
                score: Tree::<ScoreAtom>::create_node_from_i64s(vec![
                    Score::CONNECTIVE_STRING as i64,
                    {
                        if *b {
                            1
                        } else {
                            0
                        }
                    },
                ]),
            },

            Some(ConnectiveInstance::ConnUri(b)) => ScoredTerm {
                term: Connective {
                    connective_instance: Some(ConnectiveInstance::ConnUri(b.clone())),
                },
                score: Tree::<ScoreAtom>::create_node_from_i64s(vec![
                    Score::CONNECTIVE_URI as i64,
                    {
                        if *b {
                            1
                        } else {
                            0
                        }
                    },
                ]),
            },

            Some(ConnectiveInstance::ConnByteArray(b)) => ScoredTerm {
                term: Connective {
                    connective_instance: Some(ConnectiveInstance::ConnByteArray(b.clone())),
                },
                score: Tree::<ScoreAtom>::create_node_from_i64s(vec![
                    Score::CONNECTIVE_BYTEARRAY as i64,
                    {
                        if *b {
                            1
                        } else {
                            0
                        }
                    },
                ]),
            },

            Some(ConnectiveInstance::ConnInt32(b)) => {
                scored_simple(Score::CONNECTIVE_INT32, *b, ConnectiveInstance::ConnInt32)
            }
            Some(ConnectiveInstance::ConnUint64(b)) => {
                scored_simple(Score::CONNECTIVE_UINT64, *b, ConnectiveInstance::ConnUint64)
            }
            Some(ConnectiveInstance::ConnUint32(b)) => {
                scored_simple(Score::CONNECTIVE_UINT32, *b, ConnectiveInstance::ConnUint32)
            }
            Some(ConnectiveInstance::ConnUint16(b)) => {
                scored_simple(Score::CONNECTIVE_UINT16, *b, ConnectiveInstance::ConnUint16)
            }
            Some(ConnectiveInstance::ConnUint8(b)) => {
                scored_simple(Score::CONNECTIVE_UINT8, *b, ConnectiveInstance::ConnUint8)
            }
            Some(ConnectiveInstance::ConnFloat64(b)) => scored_simple(
                Score::CONNECTIVE_FLOAT64,
                *b,
                ConnectiveInstance::ConnFloat64,
            ),
            Some(ConnectiveInstance::ConnFloat32(b)) => scored_simple(
                Score::CONNECTIVE_FLOAT32,
                *b,
                ConnectiveInstance::ConnFloat32,
            ),
            Some(ConnectiveInstance::ConnBigInt(b)) => scored_simple(
                Score::CONNECTIVE_BIG_INT,
                *b,
                ConnectiveInstance::ConnBigInt,
            ),
            Some(ConnectiveInstance::ConnBigRat(b)) => scored_simple(
                Score::CONNECTIVE_BIG_RAT,
                *b,
                ConnectiveInstance::ConnBigRat,
            ),

            Some(ConnectiveInstance::ConnFixedPointBody(body)) => {
                let default_par = Par::default();
                let scale_in = body.scale.as_ref().unwrap_or(&default_par);
                let scored_scale = ParSortMatcher::sort_match(scale_in);
                ScoredTerm {
                    term: Connective {
                        connective_instance: Some(ConnectiveInstance::ConnFixedPointBody(
                            crate::rhoapi::ConnFixedPointBody {
                                scale: Some(scored_scale.term),
                            },
                        )),
                    },
                    score: Tree::<ScoreAtom>::create_node_from_i32(
                        Score::CONNECTIVE_FIXED_POINT,
                        vec![scored_scale.score],
                    ),
                }
            }

            Some(ConnectiveInstance::ConnType(b)) => {
                scored_simple(Score::CONNECTIVE_TYPE, *b, ConnectiveInstance::ConnType)
            }

            None => ScoredTerm {
                term: Connective::default(),
                score: Tree::<ScoreAtom>::create_leaf_from_i64(Score::ABSENT as i64),
            },
        }
    }
}

fn scored_simple(
    score: i32,
    bit: bool,
    build: fn(bool) -> ConnectiveInstance,
) -> ScoredTerm<Connective> {
    ScoredTerm {
        term: Connective {
            connective_instance: Some(build(bit)),
        },
        score: Tree::<ScoreAtom>::create_node_from_i64s(vec![
            score as i64,
            if bit { 1 } else { 0 },
        ]),
    }
}
