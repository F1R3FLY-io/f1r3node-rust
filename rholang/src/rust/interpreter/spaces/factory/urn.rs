//! The space families that the runtime registers and their factory channels (P4 design A.5,
//! A9, and P5 design v3, A.7, A.8 and A.10).
//!
//! The factory of family `i` listens on the system channel `[0xE0, i]` with the body ref
//! `200 + i`. The urn map binds the URN of the family to the capability `bundle+{[0xE0, i]}`,
//! and `getSpaceAgent` replies with the same `Par`. A FIPS alias names the channel of its
//! family, so the urn map binds the alias to the same capability (plan decision 9.4).
//!
//! P4 registers `hashmap:queue` ([`REGISTERED_FAMILIES`]). P5 adds the rows of
//! [`P5_FAMILY_ROWS`] and [`P5_ALIAS_ROWS`], P6 adds the rows of [`P6_FAMILY_ROWS`] (the two
//! VectorDB families), and P7 adds the rows of [`P7_FAMILY_ROWS`] (the six HashSet families). A
//! family row of P5, P6 or P7 is registered exactly when the family dispatch wires its family
//! (`families::Family`), so no factory creates a space that no agent runs (F26).
//! An alias row is registered exactly when its family is registered. [`registered_families`] and
//! [`registered_aliases`] give the registration. A family or an alias without a registration has
//! no URN binding and no installed process, so it fails closed.
//!
//! Added by decision 145 (registry seams): a family of a registered kind brings its aliases
//! itself (`Family::aliased`), and [`registered_kind_aliases`] gives their registration. The two
//! FIPS aliases keep their rows.

use models::rhoapi::Par;
use models::rust::space_factory_urn::{SpaceFactoryUrn, SpaceInner, SpaceOuter};
use models::rust::utils::new_bundle_par;

use crate::rust::interpreter::reified::system_channels::{
    SystemChannel, ARRAY_BAG_FACTORY, ARRAY_CELL_FACTORY, ARRAY_PRIORITY_QUEUE_FACTORY,
    ARRAY_QUEUE_FACTORY, ARRAY_SET_FACTORY, ARRAY_STACK_FACTORY, HASHMAP_BAG_FACTORY,
    HASHMAP_BAG_SPACE_ALIAS, HASHMAP_CELL_FACTORY, HASHMAP_PRIORITY_QUEUE_FACTORY,
    HASHMAP_QUEUE_FACTORY, HASHMAP_SET_FACTORY, HASHMAP_STACK_FACTORY, HASHMAP_VECTORDB_FACTORY,
    HASHSET_BAG_FACTORY, HASHSET_CELL_FACTORY, HASHSET_PRIORITY_QUEUE_FACTORY,
    HASHSET_QUEUE_FACTORY, HASHSET_SET_FACTORY, HASHSET_STACK_FACTORY, PATHMAP_BAG_FACTORY,
    PATHMAP_CELL_FACTORY, PATHMAP_PRIORITY_QUEUE_FACTORY, PATHMAP_QUEUE_FACTORY,
    PATHMAP_SET_FACTORY, PATHMAP_SPACE_ALIAS, PATHMAP_STACK_FACTORY, VECTOR_BAG_FACTORY,
    VECTOR_CELL_FACTORY, VECTOR_PRIORITY_QUEUE_FACTORY, VECTOR_QUEUE_FACTORY, VECTOR_SET_FACTORY,
    VECTOR_STACK_FACTORY, VECTOR_VECTORDB_FACTORY,
};
use crate::rust::interpreter::spaces::families::{kind_families, Family};

/// The families that P4 registers, with their factory system channels.
pub const REGISTERED_FAMILIES: [(SpaceFactoryUrn, SystemChannel); 1] =
    [(SpaceFactoryUrn::HASHMAP_QUEUE, HASHMAP_QUEUE_FACTORY)];

/// The family `outer:inner`.
const fn family(outer: SpaceOuter, inner: SpaceInner) -> SpaceFactoryUrn {
    SpaceFactoryUrn { outer, inner }
}

/// The families that P5 registers once the family dispatch wires them, with their factory
/// system channels, in family-index order: `hashmap` bag, stack, set, cell and priority queue
/// (P5a, P5b), the six `pathmap` families (7 to 12) of P5e, then the six `array` families (13
/// to 18) and the six `vector` families (19 to 24) of P5d.
pub const P5_FAMILY_ROWS: [(SpaceFactoryUrn, SystemChannel); 23] = [
    (
        family(SpaceOuter::HashMap, SpaceInner::Bag),
        HASHMAP_BAG_FACTORY,
    ),
    (
        family(SpaceOuter::HashMap, SpaceInner::Stack),
        HASHMAP_STACK_FACTORY,
    ),
    (
        family(SpaceOuter::HashMap, SpaceInner::Set),
        HASHMAP_SET_FACTORY,
    ),
    (
        family(SpaceOuter::HashMap, SpaceInner::Cell),
        HASHMAP_CELL_FACTORY,
    ),
    (
        family(SpaceOuter::HashMap, SpaceInner::PriorityQueue),
        HASHMAP_PRIORITY_QUEUE_FACTORY,
    ),
    (
        family(SpaceOuter::PathMap, SpaceInner::Bag),
        PATHMAP_BAG_FACTORY,
    ),
    (
        family(SpaceOuter::PathMap, SpaceInner::Queue),
        PATHMAP_QUEUE_FACTORY,
    ),
    (
        family(SpaceOuter::PathMap, SpaceInner::Stack),
        PATHMAP_STACK_FACTORY,
    ),
    (
        family(SpaceOuter::PathMap, SpaceInner::Set),
        PATHMAP_SET_FACTORY,
    ),
    (
        family(SpaceOuter::PathMap, SpaceInner::Cell),
        PATHMAP_CELL_FACTORY,
    ),
    (
        family(SpaceOuter::PathMap, SpaceInner::PriorityQueue),
        PATHMAP_PRIORITY_QUEUE_FACTORY,
    ),
    (
        family(SpaceOuter::Array, SpaceInner::Bag),
        ARRAY_BAG_FACTORY,
    ),
    (
        family(SpaceOuter::Array, SpaceInner::Queue),
        ARRAY_QUEUE_FACTORY,
    ),
    (
        family(SpaceOuter::Array, SpaceInner::Stack),
        ARRAY_STACK_FACTORY,
    ),
    (
        family(SpaceOuter::Array, SpaceInner::Set),
        ARRAY_SET_FACTORY,
    ),
    (
        family(SpaceOuter::Array, SpaceInner::Cell),
        ARRAY_CELL_FACTORY,
    ),
    (
        family(SpaceOuter::Array, SpaceInner::PriorityQueue),
        ARRAY_PRIORITY_QUEUE_FACTORY,
    ),
    (
        family(SpaceOuter::Vector, SpaceInner::Bag),
        VECTOR_BAG_FACTORY,
    ),
    (
        family(SpaceOuter::Vector, SpaceInner::Queue),
        VECTOR_QUEUE_FACTORY,
    ),
    (
        family(SpaceOuter::Vector, SpaceInner::Stack),
        VECTOR_STACK_FACTORY,
    ),
    (
        family(SpaceOuter::Vector, SpaceInner::Set),
        VECTOR_SET_FACTORY,
    ),
    (
        family(SpaceOuter::Vector, SpaceInner::Cell),
        VECTOR_CELL_FACTORY,
    ),
    (
        family(SpaceOuter::Vector, SpaceInner::PriorityQueue),
        VECTOR_PRIORITY_QUEUE_FACTORY,
    ),
];

/// The families that P6 registers once the family dispatch wires them, with their factory
/// system channels, in family-index order: `hashmap:vectordb` (6) and `vector:vectordb` (25)
/// (design v3 4.2). They come after the rows of P5, so the registration of P5 keeps its order.
pub const P6_FAMILY_ROWS: [(SpaceFactoryUrn, SystemChannel); 2] = [
    (
        family(SpaceOuter::HashMap, SpaceInner::VectorDb),
        HASHMAP_VECTORDB_FACTORY,
    ),
    (
        family(SpaceOuter::Vector, SpaceInner::VectorDb),
        VECTOR_VECTORDB_FACTORY,
    ),
];

/// The families that P7 registers once the family dispatch wires them, with their factory
/// system channels, in family-index order: the six `hashset` families (26 to 31) (design v3
/// HS-7). They come after the rows of P6, so the registration of P5 and P6 keeps its order.
pub const P7_FAMILY_ROWS: [(SpaceFactoryUrn, SystemChannel); 6] = [
    (
        family(SpaceOuter::HashSet, SpaceInner::Bag),
        HASHSET_BAG_FACTORY,
    ),
    (
        family(SpaceOuter::HashSet, SpaceInner::Queue),
        HASHSET_QUEUE_FACTORY,
    ),
    (
        family(SpaceOuter::HashSet, SpaceInner::Stack),
        HASHSET_STACK_FACTORY,
    ),
    (
        family(SpaceOuter::HashSet, SpaceInner::Set),
        HASHSET_SET_FACTORY,
    ),
    (
        family(SpaceOuter::HashSet, SpaceInner::Cell),
        HASHSET_CELL_FACTORY,
    ),
    (
        family(SpaceOuter::HashSet, SpaceInner::PriorityQueue),
        HASHSET_PRIORITY_QUEUE_FACTORY,
    ),
];

/// The FIPS aliases that P5 registers once their family is registered: the system channel of
/// each alias, with the family that the alias names.
pub const P5_ALIAS_ROWS: [(SystemChannel, SpaceFactoryUrn); 2] = [
    (
        HASHMAP_BAG_SPACE_ALIAS,
        family(SpaceOuter::HashMap, SpaceInner::Bag),
    ),
    (
        PATHMAP_SPACE_ALIAS,
        family(SpaceOuter::PathMap, SpaceInner::Bag),
    ),
];

/// True when the family dispatch wires `family`, so an agent runs the spaces of the family.
pub fn is_wired(family: SpaceFactoryUrn) -> bool { Family::of_urn(family).is_some() }

/// The registered families of P5: the rows of [`P5_FAMILY_ROWS`] whose family is wired, in row
/// order.
pub fn registered_p5_families() -> impl Iterator<Item = (SpaceFactoryUrn, SystemChannel)> {
    P5_FAMILY_ROWS
        .into_iter()
        .filter(|(family, _)| is_wired(*family))
}

/// The registered families of P6: the rows of [`P6_FAMILY_ROWS`] whose family is wired, in row
/// order.
pub fn registered_p6_families() -> impl Iterator<Item = (SpaceFactoryUrn, SystemChannel)> {
    P6_FAMILY_ROWS
        .into_iter()
        .filter(|(family, _)| is_wired(*family))
}

/// The registered families of P7: the rows of [`P7_FAMILY_ROWS`] whose family is wired, in row
/// order.
pub fn registered_p7_families() -> impl Iterator<Item = (SpaceFactoryUrn, SystemChannel)> {
    P7_FAMILY_ROWS
        .into_iter()
        .filter(|(family, _)| is_wired(*family))
}

/// Added by decision 127 (kind registry): the families of the registered kinds with their
/// factory system channels, in op order. The built-in families are not among them (ruling D3).
pub fn registered_kind_families() -> impl Iterator<Item = (SpaceFactoryUrn, SystemChannel)> {
    let mut rows: Vec<(SpaceFactoryUrn, SystemChannel)> = kind_families()
        .map(|family| (family.urn(), family.factory()))
        .collect();
    rows.sort_by_key(|(_, channel)| channel.op);
    rows.into_iter()
}

/// Added by decision 145 (registry seams): the aliases of the families of the registered kinds.
/// Each item is the system channel of an alias, with the family that the alias names. An alias
/// channel has the alias text as its URN, and the op and the arity of the factory of its family.
/// So the urn map binds the alias to the capability of its family, as it does for a FIPS alias.
/// The families are in op order, and the aliases of one family are in their declared order.
pub fn registered_kind_aliases() -> impl Iterator<Item = (SystemChannel, SpaceFactoryUrn)> {
    let mut families: Vec<&'static Family> = kind_families().collect();
    families.sort_by_key(|family| family.factory().op);
    families.into_iter().flat_map(|family| {
        let factory = family.factory();
        family.aliases().iter().map(move |alias| {
            let channel = SystemChannel {
                urn: *alias,
                op: factory.op,
                arity: factory.arity,
            };
            (channel, family.urn())
        })
    })
}

/// Every registered family with its factory system channel: the families of P4, then the
/// registered families of P5, P6 and P7.
/// Added by decision 127 (kind registry): then the families of the registered kinds.
pub fn registered_families() -> impl Iterator<Item = (SpaceFactoryUrn, SystemChannel)> {
    REGISTERED_FAMILIES
        .into_iter()
        .chain(registered_p5_families())
        .chain(registered_p6_families())
        .chain(registered_p7_families())
        .chain(registered_kind_families())
}

/// The registered aliases: the rows of [`P5_ALIAS_ROWS`] whose family is registered, in row
/// order.
pub fn registered_aliases() -> impl Iterator<Item = (SystemChannel, SpaceFactoryUrn)> {
    P5_ALIAS_ROWS
        .into_iter()
        .filter(|(_, family)| registered_channel(*family).is_some())
}

/// The factory system channel of `family`, if the family is registered.
pub fn registered_channel(family: SpaceFactoryUrn) -> Option<SystemChannel> {
    registered_families()
        .find(|(registered, _)| *registered == family)
        .map(|(_, channel)| channel)
}

/// The factory channel `[0xE0, i]` of a family with the index `i`.
pub fn factory_channel(family: SpaceFactoryUrn) -> Option<Par> {
    Family::of_urn(family).map(|family| family.factory().channel())
}

/// The factory capability of a family: `bundle+{[0xE0, i]}`. It equals the urn map value of
/// the URN of the family (`Definition::to_urn_map`).
pub fn factory_capability(family: SpaceFactoryUrn) -> Option<Par> {
    factory_channel(family).map(|channel| new_bundle_par(channel, true, false))
}

#[cfg(test)]
mod tests {
    use models::rhoapi::Bundle;

    use super::*;
    use crate::rust::interpreter::reified::system_channels::{
        is_factory_op, op_of, P5_SYSTEM_CHANNELS, P6_SYSTEM_CHANNELS, P7_SYSTEM_CHANNELS,
    };
    use crate::rust::interpreter::spaces::factory::defaults::constructor_schema;

    /// The row of `family` in the tables of P4 to P7, registered or not.
    fn row_of(family: SpaceFactoryUrn) -> Option<SystemChannel> {
        REGISTERED_FAMILIES
            .iter()
            .chain(P5_FAMILY_ROWS.iter())
            .chain(P6_FAMILY_ROWS.iter())
            .chain(P7_FAMILY_ROWS.iter())
            .find(|(candidate, _)| *candidate == family)
            .map(|(_, channel)| *channel)
    }

    #[test]
    fn space_urn_factory_registered_families_match_their_system_channels() {
        for (family, channel) in REGISTERED_FAMILIES
            .into_iter()
            .chain(P5_FAMILY_ROWS)
            .chain(P6_FAMILY_ROWS)
            .chain(P7_FAMILY_ROWS)
        {
            assert_eq!(channel.urn, family.to_string());
            assert_eq!(Some(channel.op), family.family_index());
            assert_eq!(channel.arity, 2);
            assert_eq!(factory_channel(family), Some(channel.channel()));
            assert!(is_factory_op(channel.op));
            assert!(constructor_schema(family).is_some(), "{family}");
        }
        for family in SpaceFactoryUrn::all() {
            let row = row_of(family);
            assert_eq!(
                row.is_some(),
                constructor_schema(family).is_some(),
                "{family}: a family has a row exactly when it has a schema"
            );
            assert_eq!(
                registered_channel(family),
                row.filter(|_| is_wired(family)),
                "{family}: a row is registered exactly when its family is wired"
            );
        }
        assert!(is_wired(SpaceFactoryUrn::HASHMAP_QUEUE));
        assert_eq!(
            registered_channel(SpaceFactoryUrn::HASHMAP_QUEUE),
            Some(HASHMAP_QUEUE_FACTORY)
        );
        assert_eq!(
            P5_FAMILY_ROWS.map(|(_, channel)| channel),
            P5_SYSTEM_CHANNELS[..P5_FAMILY_ROWS.len()],
            "the rows follow the order of the system channels"
        );
        assert_eq!(
            P6_FAMILY_ROWS.map(|(_, channel)| channel),
            P6_SYSTEM_CHANNELS,
            "the rows of P6 follow the order of their system channels"
        );
        assert!(P6_FAMILY_ROWS.iter().all(|(family, _)| is_wired(*family)));
        assert_eq!(
            P7_FAMILY_ROWS.map(|(_, channel)| channel),
            P7_SYSTEM_CHANNELS,
            "the rows of P7 follow the order of their system channels"
        );
        assert!(P7_FAMILY_ROWS.iter().all(|(family, _)| is_wired(*family)));
        assert_eq!(
            registered_families().count(),
            SpaceFactoryUrn::all().count(),
            "every family is registered"
        );
        let families: Vec<SpaceFactoryUrn> =
            registered_families().map(|(family, _)| family).collect();
        let distinct: std::collections::BTreeSet<SpaceFactoryUrn> =
            families.iter().copied().collect();
        assert_eq!(distinct.len(), families.len(), "no family registers twice");
        assert_eq!(families.first(), Some(&SpaceFactoryUrn::HASHMAP_QUEUE));
    }

    #[test]
    fn space_urn_factory_aliases_name_the_channel_of_their_family() {
        assert_eq!(
            P5_ALIAS_ROWS.map(|(channel, _)| channel),
            P5_SYSTEM_CHANNELS[P5_FAMILY_ROWS.len()..]
        );
        for (channel, family) in P5_ALIAS_ROWS {
            assert_eq!(SpaceFactoryUrn::parse(channel.urn), Ok(family));
            assert_ne!(channel.urn, family.to_string());
            assert_eq!(Some(channel.op), family.family_index());
            assert_eq!(channel.arity, 2);
            assert_eq!(Some(channel.channel()), factory_channel(family));
            assert_eq!(
                factory_capability(family),
                Some(new_bundle_par(channel.channel(), true, false)),
                "the alias binds the capability of its family"
            );
            assert_eq!(
                registered_aliases().any(|(registered, _)| registered == channel),
                registered_channel(family).is_some(),
                "an alias is registered exactly when its family is registered"
            );
        }
    }

    #[test]
    fn space_urn_factory_capability_is_the_write_bundle_of_the_factory_channel() {
        for family in SpaceFactoryUrn::all() {
            let index = family.family_index().expect("a supported family");
            let channel = factory_channel(family).expect("a factory channel");
            assert_eq!(op_of(&channel), Some(index));
            assert_eq!(
                factory_capability(family),
                Some(Par::default().with_bundles(vec![Bundle {
                    body: Some(channel),
                    write_flag: true,
                    read_flag: false,
                }]))
            );
        }
        let capabilities: std::collections::BTreeSet<Vec<u8>> = SpaceFactoryUrn::all()
            .map(|family| {
                prost::Message::encode_to_vec(&factory_capability(family).expect("a capability"))
            })
            .collect();
        assert_eq!(capabilities.len(), SpaceFactoryUrn::all().count());
    }

    /// Added by decision 127 (kind registry): without a registered kind, the registered rows are
    /// the 32 built-in families, and the registry gives each row its factory.
    #[test]
    fn space_factory_rows_are_the_registered_factories() {
        assert_eq!(registered_kind_families().count(), 0);
        assert_eq!(registered_families().count(), 32);
        for (family, channel) in registered_families() {
            assert_eq!(
                Family::of_urn(family).map(Family::factory),
                Some(channel),
                "{family}"
            );
        }
    }
}
