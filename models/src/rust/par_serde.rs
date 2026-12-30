use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, SeqAccess, Visitor};
use serde::ser::{SerializeTuple, SerializeTupleStruct};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::rhoapi::tagged_continuation::TaggedCont;
use crate::rhoapi::{
    Bundle, Connective, CostSignature, CostSignedTerm, CostStack, Expr, GUnforgeable, If,
    ListParWithRandom, Match, New, Par, QuerySpec, Receive, ReceiveBind, SealRecordProto, Send,
    SendParams, SpaceAnnotation, TaggedContinuation, UseBlock, Var,
};

const CONNECTIVE_USED: u8 = 1;
const PAR_EXTENSION: u8 = 2;
const USE_BLOCKS: u8 = 4;
const PARAMS_PRESENT: u8 = 2;
const REMAINDER_PRESENT: u8 = 1;
const BIND_EXTENSION: u8 = 2;
const QUERY_PRESENT: u8 = 4;
const GUARD_PRESENT: u8 = 1;
const SEAL_PRESENT: u8 = 2;
const DATUM_SEALED: u64 = 1 << 63;
const SPACE_TYPES_PRESENT: u64 = 1 << 63;

struct EmptyBytes;

impl Serialize for EmptyBytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&[])
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename = "Par")]
struct ParFields {
    sends: Vec<Send>,
    receives: Vec<Receive>,
    news: Vec<New>,
    exprs: Vec<Expr>,
    matches: Vec<Match>,
    unforgeables: Vec<GUnforgeable>,
    bundles: Vec<Bundle>,
    connectives: Vec<Connective>,
    conditionals: Vec<If>,
    #[serde(serialize_with = "crate::rust::serde_helpers::serialize_as_empty_bytes")]
    locally_free: Vec<u8>,
    connective_used: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cost_signed_terms: Vec<CostSignedTerm>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cost_stacks: Vec<CostStack>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    use_blocks: Vec<UseBlock>,
}

impl From<ParFields> for Par {
    fn from(f: ParFields) -> Self {
        Par {
            sends: f.sends,
            receives: f.receives,
            news: f.news,
            exprs: f.exprs,
            matches: f.matches,
            unforgeables: f.unforgeables,
            bundles: f.bundles,
            connectives: f.connectives,
            conditionals: f.conditionals,
            locally_free: f.locally_free,
            connective_used: f.connective_used,
            cost_signed_terms: f.cost_signed_terms,
            cost_stacks: f.cost_stacks,
            use_blocks: f.use_blocks,
        }
    }
}

impl Serialize for Par {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            return ParFields {
                sends: self.sends.clone(),
                receives: self.receives.clone(),
                news: self.news.clone(),
                exprs: self.exprs.clone(),
                matches: self.matches.clone(),
                unforgeables: self.unforgeables.clone(),
                bundles: self.bundles.clone(),
                connectives: self.connectives.clone(),
                conditionals: self.conditionals.clone(),
                locally_free: self.locally_free.clone(),
                connective_used: self.connective_used,
                cost_signed_terms: self.cost_signed_terms.clone(),
                cost_stacks: self.cost_stacks.clone(),
                use_blocks: self.use_blocks.clone(),
            }
            .serialize(serializer);
        }
        let extended = !self.cost_signed_terms.is_empty() || !self.cost_stacks.is_empty();
        let with_use_blocks = !self.use_blocks.is_empty();
        let mut flags = if self.connective_used {
            CONNECTIVE_USED
        } else {
            0
        };
        if extended {
            flags |= PAR_EXTENSION;
        }
        if with_use_blocks {
            flags |= USE_BLOCKS;
        }
        let len = 11 + if extended { 2 } else { 0 } + usize::from(with_use_blocks);
        // The name does not change the binary form. The check of the nesting counts it.
        let mut tuple = serializer.serialize_tuple_struct("Par", len)?;
        tuple.serialize_field(&self.sends)?;
        tuple.serialize_field(&self.receives)?;
        tuple.serialize_field(&self.news)?;
        tuple.serialize_field(&self.exprs)?;
        tuple.serialize_field(&self.matches)?;
        tuple.serialize_field(&self.unforgeables)?;
        tuple.serialize_field(&self.bundles)?;
        tuple.serialize_field(&self.connectives)?;
        tuple.serialize_field(&self.conditionals)?;
        tuple.serialize_field(&EmptyBytes)?;
        tuple.serialize_field(&flags)?;
        if extended {
            tuple.serialize_field(&self.cost_signed_terms)?;
            tuple.serialize_field(&self.cost_stacks)?;
        }
        if with_use_blocks {
            tuple.serialize_field(&self.use_blocks)?;
        }
        tuple.end()
    }
}

fn next<'de, A: SeqAccess<'de>, T: Deserialize<'de>>(
    seq: &mut A,
    index: usize,
) -> Result<T, A::Error> {
    seq.next_element()?
        .ok_or_else(|| de::Error::invalid_length(index, &"a complete binary term"))
}

struct BinaryPar;

impl<'de> Visitor<'de> for BinaryPar {
    type Value = Par;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("a binary Par") }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Par, A::Error> {
        let mut par = Par {
            sends: next(&mut seq, 0)?,
            receives: next(&mut seq, 1)?,
            news: next(&mut seq, 2)?,
            exprs: next(&mut seq, 3)?,
            matches: next(&mut seq, 4)?,
            unforgeables: next(&mut seq, 5)?,
            bundles: next(&mut seq, 6)?,
            connectives: next(&mut seq, 7)?,
            conditionals: next(&mut seq, 8)?,
            locally_free: next(&mut seq, 9)?,
            ..Par::default()
        };
        let flags: u8 = next(&mut seq, 10)?;
        if flags & !(CONNECTIVE_USED | PAR_EXTENSION | USE_BLOCKS) != 0 {
            return Err(de::Error::custom(format!("unknown Par flags {flags:#x}")));
        }
        par.connective_used = flags & CONNECTIVE_USED != 0;
        let mut index = 11;
        if flags & PAR_EXTENSION != 0 {
            par.cost_signed_terms = next(&mut seq, 11)?;
            par.cost_stacks = next(&mut seq, 12)?;
            if par.cost_signed_terms.is_empty() && par.cost_stacks.is_empty() {
                return Err(de::Error::custom("a Par extension with no cost terms"));
            }
            index = 13;
        }
        if flags & USE_BLOCKS != 0 {
            par.use_blocks = next(&mut seq, index)?;
            if par.use_blocks.is_empty() {
                return Err(de::Error::custom("a Par use-block flag with no use blocks"));
            }
        }
        Ok(par)
    }
}

impl<'de> Deserialize<'de> for Par {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if deserializer.is_human_readable() {
            ParFields::deserialize(deserializer).map(Par::from)
        } else {
            deserializer.deserialize_tuple(14, BinaryPar)
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename = "ReceiveBind")]
struct ReceiveBindFields {
    patterns: Vec<Par>,
    source: Option<Par>,
    remainder: Option<Var>,
    free_count: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cost_signature: Option<CostSignature>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    query_spec: Option<QuerySpec>,
}

impl Serialize for ReceiveBind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            return ReceiveBindFields {
                patterns: self.patterns.clone(),
                source: self.source.clone(),
                remainder: self.remainder.clone(),
                free_count: self.free_count,
                cost_signature: self.cost_signature.clone(),
                query_spec: self.query_spec.clone(),
            }
            .serialize(serializer);
        }
        let mut tag = 0;
        if self.remainder.is_some() {
            tag |= REMAINDER_PRESENT;
        }
        if self.cost_signature.is_some() {
            tag |= BIND_EXTENSION;
        }
        if self.query_spec.is_some() {
            tag |= QUERY_PRESENT;
        }
        let mut tuple = serializer.serialize_tuple(7)?;
        tuple.serialize_element(&self.patterns)?;
        tuple.serialize_element(&self.source)?;
        tuple.serialize_element(&tag)?;
        if let Some(remainder) = &self.remainder {
            tuple.serialize_element(remainder)?;
        }
        tuple.serialize_element(&self.free_count)?;
        if let Some(signature) = &self.cost_signature {
            tuple.serialize_element(signature)?;
        }
        if let Some(query) = &self.query_spec {
            tuple.serialize_element(query)?;
        }
        tuple.end()
    }
}

struct BinaryReceiveBind;

impl<'de> Visitor<'de> for BinaryReceiveBind {
    type Value = ReceiveBind;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a binary ReceiveBind")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<ReceiveBind, A::Error> {
        let patterns = next(&mut seq, 0)?;
        let source = next(&mut seq, 1)?;
        let tag: u8 = next(&mut seq, 2)?;
        if tag & !(REMAINDER_PRESENT | BIND_EXTENSION | QUERY_PRESENT) != 0 {
            return Err(de::Error::custom(format!(
                "unknown ReceiveBind tag {tag:#x}"
            )));
        }
        let remainder = if tag & REMAINDER_PRESENT != 0 {
            Some(next(&mut seq, 3)?)
        } else {
            None
        };
        let free_count = next(&mut seq, 4)?;
        let cost_signature = if tag & BIND_EXTENSION != 0 {
            Some(next(&mut seq, 5)?)
        } else {
            None
        };
        let query_spec = if tag & QUERY_PRESENT != 0 {
            let query: QuerySpec = next(&mut seq, 6)?;
            if query.payload.is_empty() && query.named.is_empty() {
                return Err(de::Error::custom(
                    "a ReceiveBind query flag with an empty query",
                ));
            }
            Some(query)
        } else {
            None
        };
        Ok(ReceiveBind {
            patterns,
            source,
            remainder,
            free_count,
            cost_signature,
            query_spec,
        })
    }
}

impl<'de> Deserialize<'de> for ReceiveBind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if deserializer.is_human_readable() {
            let f = ReceiveBindFields::deserialize(deserializer)?;
            Ok(ReceiveBind {
                patterns: f.patterns,
                source: f.source,
                remainder: f.remainder,
                free_count: f.free_count,
                cost_signature: f.cost_signature,
                query_spec: f.query_spec,
            })
        } else {
            deserializer.deserialize_tuple(7, BinaryReceiveBind)
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename = "Send")]
struct SendFields {
    chan: Option<Par>,
    data: Vec<Par>,
    persistent: bool,
    #[serde(serialize_with = "crate::rust::serde_helpers::serialize_as_empty_bytes")]
    locally_free: Vec<u8>,
    connective_used: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    params: Option<SendParams>,
}

impl Serialize for Send {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            return SendFields {
                chan: self.chan.clone(),
                data: self.data.clone(),
                persistent: self.persistent,
                locally_free: self.locally_free.clone(),
                connective_used: self.connective_used,
                params: self.params.clone(),
            }
            .serialize(serializer);
        }
        let mut flags = if self.connective_used {
            CONNECTIVE_USED
        } else {
            0
        };
        if self.params.is_some() {
            flags |= PARAMS_PRESENT;
        }
        let mut tuple = serializer.serialize_tuple(6)?;
        tuple.serialize_element(&self.chan)?;
        tuple.serialize_element(&self.data)?;
        tuple.serialize_element(&self.persistent)?;
        tuple.serialize_element(&EmptyBytes)?;
        tuple.serialize_element(&flags)?;
        if let Some(params) = &self.params {
            tuple.serialize_element(params)?;
        }
        tuple.end()
    }
}

struct BinarySend;

impl<'de> Visitor<'de> for BinarySend {
    type Value = Send;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("a binary Send") }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Send, A::Error> {
        let chan = next(&mut seq, 0)?;
        let data = next(&mut seq, 1)?;
        let persistent = next(&mut seq, 2)?;
        let locally_free = next(&mut seq, 3)?;
        let flags: u8 = next(&mut seq, 4)?;
        if flags & !(CONNECTIVE_USED | PARAMS_PRESENT) != 0 {
            return Err(de::Error::custom(format!("unknown Send flags {flags:#x}")));
        }
        let params = if flags & PARAMS_PRESENT != 0 {
            let params: SendParams = next(&mut seq, 5)?;
            if params.positional.is_empty() && params.named.is_empty() {
                return Err(de::Error::custom("a Send params flag with no params"));
            }
            Some(params)
        } else {
            None
        };
        Ok(Send {
            chan,
            data,
            persistent,
            locally_free,
            connective_used: flags & CONNECTIVE_USED != 0,
            params,
        })
    }
}

impl<'de> Deserialize<'de> for Send {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if deserializer.is_human_readable() {
            let f = SendFields::deserialize(deserializer)?;
            Ok(Send {
                chan: f.chan,
                data: f.data,
                persistent: f.persistent,
                locally_free: f.locally_free,
                connective_used: f.connective_used,
                params: f.params,
            })
        } else {
            deserializer.deserialize_tuple(6, BinarySend)
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename = "New")]
struct NewFields {
    bind_count: i32,
    p: Option<Par>,
    uri: Vec<String>,
    injections: BTreeMap<String, Par>,
    #[serde(serialize_with = "crate::rust::serde_helpers::serialize_as_empty_bytes")]
    locally_free: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    space_types: Vec<SpaceAnnotation>,
}

impl Serialize for New {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            return NewFields {
                bind_count: self.bind_count,
                p: self.p.clone(),
                uri: self.uri.clone(),
                injections: self.injections.clone(),
                locally_free: self.locally_free.clone(),
                space_types: self.space_types.clone(),
            }
            .serialize(serializer);
        }
        let with_space_types = !self.space_types.is_empty();
        let header: u64 = if with_space_types {
            SPACE_TYPES_PRESENT
        } else {
            0
        };
        let mut tuple = serializer.serialize_tuple(5 + usize::from(with_space_types))?;
        tuple.serialize_element(&self.bind_count)?;
        tuple.serialize_element(&self.p)?;
        tuple.serialize_element(&self.uri)?;
        tuple.serialize_element(&self.injections)?;
        tuple.serialize_element(&header)?;
        if with_space_types {
            tuple.serialize_element(&self.space_types)?;
        }
        tuple.end()
    }
}

struct BinaryNew;

impl<'de> Visitor<'de> for BinaryNew {
    type Value = New;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("a binary New") }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<New, A::Error> {
        let bind_count = next(&mut seq, 0)?;
        let p = next(&mut seq, 1)?;
        let uri = next(&mut seq, 2)?;
        let injections = next(&mut seq, 3)?;
        let header: u64 = next(&mut seq, 4)?;
        let len = header & !SPACE_TYPES_PRESENT;
        let mut locally_free = Vec::with_capacity(len.min(1024) as usize);
        for i in 0..len {
            locally_free.push(next(&mut seq, 5 + i as usize)?);
        }
        let space_types = if header & SPACE_TYPES_PRESENT != 0 {
            let space_types: Vec<SpaceAnnotation> = next(&mut seq, 5 + len as usize)?;
            if space_types.is_empty() {
                return Err(de::Error::custom(
                    "a New space-types flag with no space types",
                ));
            }
            space_types
        } else {
            Vec::new()
        };
        Ok(New {
            bind_count,
            p,
            uri,
            injections,
            locally_free,
            space_types,
        })
    }
}

impl<'de> Deserialize<'de> for New {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if deserializer.is_human_readable() {
            let f = NewFields::deserialize(deserializer)?;
            Ok(New {
                bind_count: f.bind_count,
                p: f.p,
                uri: f.uri,
                injections: f.injections,
                locally_free: f.locally_free,
                space_types: f.space_types,
            })
        } else {
            deserializer.deserialize_tuple(usize::MAX, BinaryNew)
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename = "TaggedContinuation")]
struct TaggedContinuationFields {
    guard: Option<Par>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seal: Option<SealRecordProto>,
    tagged_cont: Option<TaggedCont>,
}

impl Serialize for TaggedContinuation {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            return TaggedContinuationFields {
                guard: self.guard.clone(),
                seal: self.seal.clone(),
                tagged_cont: self.tagged_cont.clone(),
            }
            .serialize(serializer);
        }
        let mut tag = 0;
        if self.guard.is_some() {
            tag |= GUARD_PRESENT;
        }
        if self.seal.is_some() {
            tag |= SEAL_PRESENT;
        }
        let mut tuple = serializer.serialize_tuple(4)?;
        tuple.serialize_element(&tag)?;
        if let Some(guard) = &self.guard {
            tuple.serialize_element(guard)?;
        }
        if let Some(seal) = &self.seal {
            tuple.serialize_element(seal)?;
        }
        tuple.serialize_element(&self.tagged_cont)?;
        tuple.end()
    }
}

struct BinaryTaggedContinuation;

impl<'de> Visitor<'de> for BinaryTaggedContinuation {
    type Value = TaggedContinuation;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a binary TaggedContinuation")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<TaggedContinuation, A::Error> {
        let tag: u8 = next(&mut seq, 0)?;
        if tag & !(GUARD_PRESENT | SEAL_PRESENT) != 0 {
            return Err(de::Error::custom(format!(
                "unknown TaggedContinuation tag {tag:#x}"
            )));
        }
        let guard = if tag & GUARD_PRESENT != 0 {
            Some(next(&mut seq, 1)?)
        } else {
            None
        };
        let seal = if tag & SEAL_PRESENT != 0 {
            Some(next(&mut seq, 2)?)
        } else {
            None
        };
        let tagged_cont = next(&mut seq, 3)?;
        Ok(TaggedContinuation {
            tagged_cont,
            guard,
            seal,
        })
    }
}

impl<'de> Deserialize<'de> for TaggedContinuation {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if deserializer.is_human_readable() {
            let f = TaggedContinuationFields::deserialize(deserializer)?;
            Ok(TaggedContinuation {
                tagged_cont: f.tagged_cont,
                guard: f.guard,
                seal: f.seal,
            })
        } else {
            deserializer.deserialize_tuple(4, BinaryTaggedContinuation)
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename = "ListParWithRandom")]
struct ListParWithRandomFields {
    pars: Vec<Par>,
    random_state: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seal: Option<SealRecordProto>,
}

impl Serialize for ListParWithRandom {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            return ListParWithRandomFields {
                pars: self.pars.clone(),
                random_state: self.random_state.clone(),
                seal: self.seal.clone(),
            }
            .serialize(serializer);
        }
        let mut header = self.random_state.len() as u64;
        if header & DATUM_SEALED != 0 {
            return Err(serde::ser::Error::custom(
                "a random state too long to encode",
            ));
        }
        if self.seal.is_some() {
            header |= DATUM_SEALED;
        }
        let mut tuple = serializer.serialize_tuple(3 + self.random_state.len())?;
        tuple.serialize_element(&self.pars)?;
        tuple.serialize_element(&header)?;
        for byte in &self.random_state {
            tuple.serialize_element(byte)?;
        }
        if let Some(seal) = &self.seal {
            tuple.serialize_element(seal)?;
        }
        tuple.end()
    }
}

struct BinaryListParWithRandom;

impl<'de> Visitor<'de> for BinaryListParWithRandom {
    type Value = ListParWithRandom;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a binary ListParWithRandom")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<ListParWithRandom, A::Error> {
        let pars = next(&mut seq, 0)?;
        let header: u64 = next(&mut seq, 1)?;
        let len = header & !DATUM_SEALED;
        let mut random_state = Vec::with_capacity(len.min(1024) as usize);
        for i in 0..len {
            random_state.push(next(&mut seq, 2 + i as usize)?);
        }
        let seal = if header & DATUM_SEALED != 0 {
            Some(next(&mut seq, 2 + len as usize)?)
        } else {
            None
        };
        Ok(ListParWithRandom {
            pars,
            random_state,
            seal,
        })
    }
}

impl<'de> Deserialize<'de> for ListParWithRandom {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if deserializer.is_human_readable() {
            let f = ListParWithRandomFields::deserialize(deserializer)?;
            Ok(ListParWithRandom {
                pars: f.pars,
                random_state: f.random_state,
                seal: f.seal,
            })
        } else {
            deserializer.deserialize_tuple(usize::MAX, BinaryListParWithRandom)
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::rhoapi::cost_signature::Value;
    use crate::rust::test_utils::test_utils::generate_par;

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct LegacyPar {
        sends: Vec<Send>,
        receives: Vec<Receive>,
        news: Vec<New>,
        exprs: Vec<Expr>,
        matches: Vec<Match>,
        unforgeables: Vec<GUnforgeable>,
        bundles: Vec<Bundle>,
        connectives: Vec<Connective>,
        conditionals: Vec<If>,
        #[serde(serialize_with = "crate::rust::serde_helpers::serialize_as_empty_bytes")]
        locally_free: Vec<u8>,
        connective_used: bool,
    }

    #[derive(Serialize)]
    struct LegacyTaggedContinuation {
        guard: Option<Par>,
        tagged_cont: Option<TaggedCont>,
    }

    fn small(n: i64) -> Par {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(crate::rhoapi::expr::ExprInstance::GInt(n)),
        }])
    }

    fn continuation(guard: Option<Par>, seal: Option<SealRecordProto>) -> TaggedContinuation {
        TaggedContinuation {
            tagged_cont: Some(TaggedCont::ParBody(crate::rhoapi::ParWithRandom {
                body: Some(small(1)),
                random_state: vec![3; 8],
            })),
            guard,
            seal,
        }
    }

    #[test]
    fn a_continuation_without_a_seal_keeps_the_legacy_bytes() {
        for guard in [None, Some(small(2))] {
            let c = continuation(guard.clone(), None);
            let legacy = LegacyTaggedContinuation {
                tagged_cont: c.tagged_cont.clone(),
                guard,
            };
            assert_eq!(
                bincode::serialize(&c).unwrap(),
                bincode::serialize(&legacy).unwrap()
            );
            let back: TaggedContinuation =
                bincode::deserialize(&bincode::serialize(&c).unwrap()).unwrap();
            assert_eq!(back, c);
        }
    }

    #[test]
    fn a_sealed_continuation_round_trips_and_differs_from_the_unsealed_one() {
        let seal = SealRecordProto {
            owner: vec![2; 33],
            kind: 1,
            origin: Some(crate::rhoapi::SealOrigin {
                envelope: vec![9; 64],
                signers: vec![vec![1; 33], vec![2; 33]],
                phlo_price: 7,
                phlo_limit: 0,
            }),
        };
        for guard in [None, Some(small(2))] {
            let sealed = continuation(guard.clone(), Some(seal.clone()));
            let bytes = bincode::serialize(&sealed).unwrap();
            let back: TaggedContinuation = bincode::deserialize(&bytes).unwrap();
            assert_eq!(back, sealed);
            assert_ne!(sealed, continuation(guard.clone(), None));
            assert_ne!(
                bytes,
                bincode::serialize(&continuation(guard, None)).unwrap()
            );
        }
        let mut bytes = bincode::serialize(&continuation(None, None)).unwrap();
        bytes[0] = 4;
        assert!(bincode::deserialize::<TaggedContinuation>(&bytes).is_err());
    }

    #[derive(Serialize)]
    struct LegacyListParWithRandom {
        pars: Vec<Par>,
        random_state: Vec<u8>,
    }

    fn datum(seal: Option<SealRecordProto>) -> ListParWithRandom {
        ListParWithRandom {
            pars: vec![small(1), small(2)],
            random_state: vec![5; 128],
            seal,
        }
    }

    fn a_seal() -> SealRecordProto {
        SealRecordProto {
            owner: vec![2; 33],
            kind: 1,
            origin: Some(crate::rhoapi::SealOrigin {
                envelope: vec![9; 64],
                signers: vec![vec![1; 33]],
                phlo_price: 7,
                phlo_limit: 0,
            }),
        }
    }

    #[test]
    fn a_datum_without_a_seal_keeps_the_legacy_bytes() {
        use bincode::Options;
        let d = datum(None);
        let legacy = LegacyListParWithRandom {
            pars: d.pars.clone(),
            random_state: d.random_state.clone(),
        };
        assert_eq!(
            bincode::serialize(&d).unwrap(),
            bincode::serialize(&legacy).unwrap()
        );
        let varint = bincode::DefaultOptions::new();
        assert_eq!(
            varint.serialize(&d).unwrap(),
            varint.serialize(&legacy).unwrap()
        );
        let followed = (d.clone(), 7u32);
        let back: (ListParWithRandom, u32) =
            bincode::deserialize(&bincode::serialize(&followed).unwrap()).unwrap();
        assert_eq!(back, followed);
        let back: (ListParWithRandom, u32) = varint
            .deserialize(&varint.serialize(&followed).unwrap())
            .unwrap();
        assert_eq!(back, followed);
    }

    #[test]
    fn a_sealed_datum_round_trips_and_differs_from_the_unsealed_one() {
        use bincode::Options;
        let sealed = datum(Some(a_seal()));
        let followed = (sealed.clone(), 7u32);
        let back: (ListParWithRandom, u32) =
            bincode::deserialize(&bincode::serialize(&followed).unwrap()).unwrap();
        assert_eq!(back, followed);
        let varint = bincode::DefaultOptions::new();
        let back: (ListParWithRandom, u32) = varint
            .deserialize(&varint.serialize(&followed).unwrap())
            .unwrap();
        assert_eq!(back, followed);
        assert_ne!(sealed, datum(None));
        assert_ne!(
            bincode::serialize(&sealed).unwrap(),
            bincode::serialize(&datum(None)).unwrap()
        );
        let json: ListParWithRandom =
            serde_json::from_str(&serde_json::to_string(&sealed).unwrap()).unwrap();
        assert_eq!(json, sealed);
        let json = serde_json::to_string(&datum(None)).unwrap();
        assert!(!json.contains("seal"));
    }

    #[derive(Serialize)]
    struct LegacyReceiveBind {
        patterns: Vec<Par>,
        source: Option<Par>,
        remainder: Option<Var>,
        free_count: i32,
    }

    fn legacy(par: &Par) -> LegacyPar {
        LegacyPar {
            sends: par.sends.clone(),
            receives: par.receives.clone(),
            news: par.news.clone(),
            exprs: par.exprs.clone(),
            matches: par.matches.clone(),
            unforgeables: par.unforgeables.clone(),
            bundles: par.bundles.clone(),
            connectives: par.connectives.clone(),
            conditionals: par.conditionals.clone(),
            locally_free: par.locally_free.clone(),
            connective_used: par.connective_used,
        }
    }

    fn ground(b: u8) -> CostSignature {
        CostSignature {
            value: Some(Value::Ground(vec![b])),
        }
    }

    fn without_locally_free(mut par: Par) -> Par {
        par.locally_free.clear();
        par
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn a_par_without_cost_terms_encodes_as_before(par in generate_par(3)) {
            let new = bincode::serialize(&par).unwrap();
            prop_assert_eq!(&new, &bincode::serialize(&legacy(&par)).unwrap());
            let back: Par = bincode::deserialize(&new).unwrap();
            prop_assert_eq!(back, without_locally_free(par.clone()));
            let json: Par = serde_json::from_str(&serde_json::to_string(&par).unwrap()).unwrap();
            prop_assert_eq!(json, without_locally_free(par));
        }
    }

    #[test]
    fn a_receive_bind_without_a_signature_encodes_as_before() {
        for remainder in [None, Some(Var::default())] {
            let bind = ReceiveBind {
                patterns: vec![Par::default()],
                source: Some(Par::default()),
                remainder: remainder.clone(),
                free_count: 3,
                cost_signature: None,
                query_spec: None,
            };
            let legacy = LegacyReceiveBind {
                patterns: vec![Par::default()],
                source: Some(Par::default()),
                remainder,
                free_count: 3,
            };
            let bytes = bincode::serialize(&bind).unwrap();
            assert_eq!(bytes, bincode::serialize(&legacy).unwrap());
            assert_eq!(bincode::deserialize::<ReceiveBind>(&bytes).unwrap(), bind);
        }
    }

    #[test]
    fn cost_terms_round_trip_and_change_the_encoding() {
        let par = Par {
            cost_signed_terms: vec![CostSignedTerm {
                body: Some(Par::default()),
                signature: Some(ground(1)),
                seal: None,
            }],
            cost_stacks: vec![CostStack {
                cells: vec![ground(2), ground(3)],
            }],
            connective_used: true,
            ..Par::default()
        };
        let bytes = bincode::serialize(&par).unwrap();
        assert_ne!(bytes, bincode::serialize(&legacy(&par)).unwrap());
        assert_eq!(bincode::deserialize::<Par>(&bytes).unwrap(), par);
        let json = serde_json::to_string(&par).unwrap();
        assert_eq!(serde_json::from_str::<Par>(&json).unwrap(), par);

        let bind = ReceiveBind {
            patterns: vec![par.clone()],
            source: Some(Par::default()),
            remainder: Some(Var::default()),
            free_count: 1,
            cost_signature: Some(ground(4)),
            query_spec: None,
        };
        let bytes = bincode::serialize(&bind).unwrap();
        assert_eq!(bincode::deserialize::<ReceiveBind>(&bytes).unwrap(), bind);
    }

    #[test]
    fn an_empty_extension_and_unknown_flags_are_rejected() {
        let mut bytes = bincode::serialize(&Par::default()).unwrap();
        let flags = bytes.len() - 1;
        bytes[flags] = PAR_EXTENSION;
        bytes.extend(bincode::serialize(&Vec::<CostSignedTerm>::new()).unwrap());
        bytes.extend(bincode::serialize(&Vec::<CostStack>::new()).unwrap());
        assert!(bincode::deserialize::<Par>(&bytes).is_err());

        let mut bytes = bincode::serialize(&Par::default()).unwrap();
        bytes[flags] = 8;
        assert!(bincode::deserialize::<Par>(&bytes).is_err());
    }

    #[test]
    fn use_blocks_round_trip_and_an_empty_use_block_flag_is_rejected() {
        use bincode::Options;
        let varint = bincode::DefaultOptions::new();
        let block = UseBlock {
            space: Some(small(1)),
            body: Some(small(2)),
        };
        for cost_stacks in [Vec::new(), vec![CostStack {
            cells: vec![ground(2)],
        }]] {
            let par = Par {
                use_blocks: vec![block.clone()],
                cost_stacks,
                ..Par::default()
            };
            let bytes = bincode::serialize(&par).unwrap();
            assert_ne!(bytes, bincode::serialize(&legacy(&par)).unwrap());
            assert_eq!(bincode::deserialize::<Par>(&bytes).unwrap(), par);
            let followed = (par.clone(), 7u32);
            let back: (Par, u32) = varint
                .deserialize(&varint.serialize(&followed).unwrap())
                .unwrap();
            assert_eq!(back, followed);
            let json = serde_json::to_string(&par).unwrap();
            assert_eq!(serde_json::from_str::<Par>(&json).unwrap(), par);
        }
        assert!(!serde_json::to_string(&Par::default())
            .unwrap()
            .contains("use_blocks"));

        let mut bytes = bincode::serialize(&Par::default()).unwrap();
        let flags = bytes.len() - 1;
        bytes[flags] = USE_BLOCKS;
        bytes.extend(bincode::serialize(&Vec::<UseBlock>::new()).unwrap());
        assert!(bincode::deserialize::<Par>(&bytes).is_err());
    }

    #[derive(Serialize)]
    struct LegacySend {
        chan: Option<Par>,
        data: Vec<Par>,
        persistent: bool,
        #[serde(serialize_with = "crate::rust::serde_helpers::serialize_as_empty_bytes")]
        locally_free: Vec<u8>,
        connective_used: bool,
    }

    fn a_send(params: Option<SendParams>, connective_used: bool) -> Send {
        Send {
            chan: Some(small(1)),
            data: vec![small(2), small(3)],
            persistent: true,
            locally_free: Vec::new(),
            connective_used,
            params,
        }
    }

    fn some_params() -> SendParams {
        SendParams {
            positional: vec![small(4)],
            named: BTreeMap::from([("k".to_string(), small(5))]),
        }
    }

    #[test]
    fn a_send_without_params_keeps_the_legacy_bytes() {
        use bincode::Options;
        let varint = bincode::DefaultOptions::new();
        for connective_used in [false, true] {
            let send = a_send(None, connective_used);
            let legacy = LegacySend {
                chan: send.chan.clone(),
                data: send.data.clone(),
                persistent: send.persistent,
                locally_free: Vec::new(),
                connective_used,
            };
            let bytes = bincode::serialize(&send).unwrap();
            assert_eq!(bytes, bincode::serialize(&legacy).unwrap());
            assert_eq!(
                varint.serialize(&send).unwrap(),
                varint.serialize(&legacy).unwrap()
            );
            assert_eq!(bincode::deserialize::<Send>(&bytes).unwrap(), send);
        }
    }

    #[test]
    fn send_params_round_trip_and_an_empty_params_flag_is_rejected() {
        use bincode::Options;
        let varint = bincode::DefaultOptions::new();
        let send = a_send(Some(some_params()), true);
        let bytes = bincode::serialize(&send).unwrap();
        assert_ne!(bytes, bincode::serialize(&a_send(None, true)).unwrap());
        assert_eq!(bincode::deserialize::<Send>(&bytes).unwrap(), send);
        let followed = (send.clone(), 7u32);
        let back: (Send, u32) = varint
            .deserialize(&varint.serialize(&followed).unwrap())
            .unwrap();
        assert_eq!(back, followed);
        let json = serde_json::to_string(&send).unwrap();
        assert_eq!(serde_json::from_str::<Send>(&json).unwrap(), send);
        assert!(!serde_json::to_string(&a_send(None, true))
            .unwrap()
            .contains("params"));

        let empty = a_send(Some(SendParams::default()), false);
        assert!(bincode::deserialize::<Send>(&bincode::serialize(&empty).unwrap()).is_err());

        let mut bytes = bincode::serialize(&a_send(None, false)).unwrap();
        let flags = bytes.len() - 1;
        bytes[flags] = 4;
        assert!(bincode::deserialize::<Send>(&bytes).is_err());
    }

    #[test]
    fn a_bind_query_round_trips_and_an_empty_query_flag_is_rejected() {
        let query = QuerySpec {
            payload: vec![small(1)],
            named: BTreeMap::from([("k".to_string(), small(2))]),
        };
        for remainder in [None, Some(Var::default())] {
            for cost_signature in [None, Some(ground(4))] {
                let bind = ReceiveBind {
                    patterns: vec![small(3)],
                    source: Some(Par::default()),
                    remainder: remainder.clone(),
                    free_count: 1,
                    cost_signature,
                    query_spec: Some(query.clone()),
                };
                let bytes = bincode::serialize(&bind).unwrap();
                assert_eq!(bincode::deserialize::<ReceiveBind>(&bytes).unwrap(), bind);
                let json = serde_json::to_string(&bind).unwrap();
                assert_eq!(serde_json::from_str::<ReceiveBind>(&json).unwrap(), bind);
            }
        }
        let empty = ReceiveBind {
            patterns: vec![small(3)],
            source: Some(Par::default()),
            remainder: None,
            free_count: 1,
            cost_signature: None,
            query_spec: Some(QuerySpec::default()),
        };
        assert!(bincode::deserialize::<ReceiveBind>(&bincode::serialize(&empty).unwrap()).is_err());
    }

    #[derive(Serialize)]
    struct LegacyNew {
        bind_count: i32,
        p: Option<Par>,
        uri: Vec<String>,
        injections: BTreeMap<String, Par>,
        #[serde(serialize_with = "crate::rust::serde_helpers::serialize_as_empty_bytes")]
        locally_free: Vec<u8>,
    }

    fn a_new(space_types: Vec<SpaceAnnotation>) -> New {
        New {
            bind_count: 2,
            p: Some(small(1)),
            uri: vec!["rho:io:stdout".to_string()],
            injections: BTreeMap::from([("rho:io:stdout".to_string(), small(2))]),
            locally_free: Vec::new(),
            space_types,
        }
    }

    #[test]
    fn a_new_without_space_types_keeps_the_legacy_bytes() {
        use bincode::Options;
        let varint = bincode::DefaultOptions::new();
        let new = a_new(Vec::new());
        let legacy = LegacyNew {
            bind_count: new.bind_count,
            p: new.p.clone(),
            uri: new.uri.clone(),
            injections: new.injections.clone(),
            locally_free: Vec::new(),
        };
        assert_eq!(
            bincode::serialize(&new).unwrap(),
            bincode::serialize(&legacy).unwrap()
        );
        assert_eq!(
            varint.serialize(&new).unwrap(),
            varint.serialize(&legacy).unwrap()
        );
        let followed = (new.clone(), 7u32);
        let back: (New, u32) =
            bincode::deserialize(&bincode::serialize(&followed).unwrap()).unwrap();
        assert_eq!(back, followed);
        let back: (New, u32) = varint
            .deserialize(&varint.serialize(&followed).unwrap())
            .unwrap();
        assert_eq!(back, followed);
    }

    #[test]
    fn space_types_round_trip_and_an_empty_space_type_flag_is_rejected() {
        use bincode::Options;
        let varint = bincode::DefaultOptions::new();
        let new = a_new(vec![
            SpaceAnnotation {
                space: Some(small(3)),
            },
            SpaceAnnotation { space: None },
        ]);
        assert_ne!(
            bincode::serialize(&new).unwrap(),
            bincode::serialize(&a_new(Vec::new())).unwrap()
        );
        let followed = (new.clone(), 7u32);
        let back: (New, u32) =
            bincode::deserialize(&bincode::serialize(&followed).unwrap()).unwrap();
        assert_eq!(back, followed);
        let back: (New, u32) = varint
            .deserialize(&varint.serialize(&followed).unwrap())
            .unwrap();
        assert_eq!(back, followed);
        let json = serde_json::to_string(&new).unwrap();
        assert_eq!(serde_json::from_str::<New>(&json).unwrap(), new);
        assert!(!serde_json::to_string(&a_new(Vec::new()))
            .unwrap()
            .contains("space_types"));

        let mut bytes = bincode::serialize(&a_new(Vec::new())).unwrap();
        let last = bytes.len() - 1;
        bytes[last] = 0x80;
        bytes.extend(bincode::serialize(&Vec::<SpaceAnnotation>::new()).unwrap());
        assert!(bincode::deserialize::<New>(&bytes).is_err());
    }
}
