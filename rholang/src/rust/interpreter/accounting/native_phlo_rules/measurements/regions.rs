// Added by G3 (DR-135, S7): the client's demand leaves out owner regions.
use std::collections::BTreeSet;

use models::rhoapi::CostRegion;
use prost::Message;
use thiserror::Error;

use super::{NativePhloMeasurement, NativePhloMeasurements};
// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 7): the kind
// of a COMM row.
use crate::rust::interpreter::accounting::authority::AuthorityByteEventKind;
use crate::rust::interpreter::accounting::authority::{canonical_cost_signature, AuthorityError};
// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 7): the
// data-only mask of a COMM row.
use crate::rust::interpreter::accounting::byte_receipts::{canonical_data_only, data_only_bit};
use crate::rust::interpreter::accounting::native_phlo_rules::NativePhloDimension;

mod purses;
pub use purses::{
    NativePhloLocatedDemand, NativePhloLocatedDemands, NativePhloPurse, NativePhloPurseError,
    NativePhloPurseLimits,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativePhloRegionLimits {
    pub regions: usize,
    pub encoded_authority_bytes: usize,
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum NativePhloRegionError {
    #[error(transparent)]
    Authority(#[from] AuthorityError),
    #[error("native measurement region limit exceeded")]
    RegionLimit,
    #[error("native measurement authority byte limit exceeded")]
    AuthorityByteLimit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativePhloRegionDemand<'a> {
    measurement: NativePhloMeasurement<'a>,
    region: &'a CostRegion,
}

impl<'a> NativePhloRegionDemand<'a> {
    pub fn measurement(&self) -> NativePhloMeasurement<'a> { self.measurement }
    pub fn region(&self) -> &'a CostRegion { self.region }
}

/// Added by G3 (DR-135, S7): whether the demand of the client keeps a
/// region. Owner funding keeps the client regions and leaves out the owner
/// regions, which their owners pay (R4, R10). It fails when the region is
/// malformed, as `OwnerFundingBinding::is_owner_region` does.
pub type NativePhloRegionFilter<'f> = &'f dyn Fn(&CostRegion) -> Result<bool, AuthorityError>;

#[derive(Debug)]
pub struct NativePhloRegionDemands<'a> {
    measurements: &'a NativePhloMeasurements<'a>,
    // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 7): both
    // iterators also skip the pairs of the data-only mask. The documentation was:
    // /// Added by G3 (DR-135, S7): the identities of the regions that the
    // /// filter of `region_demands_filtered` left out. `occurrences` and
    // /// `locate_purses` skip them. `indexed_occurrences`, which the meter
    // /// reads, keeps every region.
    /// Added by G3 (DR-135, S7): the identities of the regions that the
    /// filter of `region_demands_filtered` left out. `occurrences` and
    /// `locate_purses` skip them. `indexed_occurrences`, which the meter
    /// reads, keeps them. Both iterators skip the pairs that the data-only
    /// mask of a COMM row leaves out (`pays`).
    excluded: BTreeSet<[u8; 32]>,
}

impl NativePhloMeasurements<'_> {
    // Changed by G3 (DR-135, S7): `region_demands_filtered` with no filter,
    // so every existing caller keeps every region.
    // pub fn region_demands(
    //     &self,
    //     limits: NativePhloRegionLimits,
    // ) -> Result<NativePhloRegionDemands<'_>, NativePhloRegionError> {
    pub fn region_demands(
        &self,
        limits: NativePhloRegionLimits,
    ) -> Result<NativePhloRegionDemands<'_>, NativePhloRegionError> {
        self.region_demands_filtered(limits, None)
    }

    /// Added by G3 (DR-135, S7): `region_demands` with `filter`, which leaves
    /// a region out of the demand when it gives `false` (R10). The size and
    /// shape checks still count every region.
    pub fn region_demands_filtered(
        &self,
        limits: NativePhloRegionLimits,
        filter: Option<NativePhloRegionFilter<'_>>,
    ) -> Result<NativePhloRegionDemands<'_>, NativePhloRegionError> {
        let mut region_count = 0_usize;
        let mut byte_count = 0_usize;
        for row in self.observations.rows() {
            region_count = region_count
                .checked_add(row.authority.regions.len())
                .filter(|count| *count <= limits.regions)
                .ok_or(NativePhloRegionError::RegionLimit)?;
            for region in &row.authority.regions {
                if region.instance_id.len() != 32 {
                    return Err(AuthorityError::InvalidRegionIdentity.into());
                }
                if region.signature.is_none() {
                    return Err(AuthorityError::MissingSignature.into());
                }
            }
            let encoded_bytes = row.authority.encoded_len();
            byte_count = byte_count
                .checked_add(encoded_bytes)
                .filter(|count| *count <= limits.encoded_authority_bytes)
                .ok_or(NativePhloRegionError::AuthorityByteLimit)?;
            let mut previous: Option<&CostRegion> = None;
            for region in &row.authority.regions {
                if previous.is_some_and(|prior| prior.instance_id >= region.instance_id) {
                    return Err(AuthorityError::NonCanonicalAuthority.into());
                }
                canonical_cost_signature(
                    region
                        .signature
                        .as_ref()
                        .ok_or(AuthorityError::MissingSignature)?,
                )?;
                previous = Some(region);
            }
            // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): only a
            // COMM row has a data-only mask, and the mask is canonical for its regions.
            let masked = !row.data_only.is_empty();
            if (masked && row.kind != AuthorityByteEventKind::Comm)
                || !canonical_data_only(&row.data_only, row.authority.regions.len())
            {
                return Err(AuthorityError::NonCanonicalAuthority.into());
            }
        }
        if self
            .occurrences()
            .any(|part| part.observation().authority.regions.is_empty())
        {
            return Err(AuthorityError::MissingAuthority.into());
        }
        // Changed by G3 (DR-135, S7): the demand records the regions that the
        // filter leaves out.
        // Ok(NativePhloRegionDemands { measurements: self })
        let mut excluded = BTreeSet::new();
        if let Some(filter) = filter {
            for row in self.observations.rows() {
                for region in &row.authority.regions {
                    if !filter(region)? {
                        let identity: [u8; 32] = region
                            .instance_id
                            .as_slice()
                            .try_into()
                            .map_err(|_| AuthorityError::InvalidRegionIdentity)?;
                        excluded.insert(identity);
                    }
                }
            }
        }
        Ok(NativePhloRegionDemands {
            measurements: self,
            excluded,
        })
    }
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 7): whether
/// the region at `position` of the authority of the row of `measurement` pays `measurement`. Each
/// region pays its cell, the Compute quantity of a COMM, and a region whose data-only bit is set
/// pays nothing else (F:264, F:265). `occurrences` and `indexed_occurrences` both filter through
/// this helper, so the native total, the client part and the owner part sum the same pairs.
fn pays(measurement: NativePhloMeasurement<'_>, position: usize) -> bool {
    match measurement.dimension() {
        NativePhloDimension::Compute => true,
        _ => !data_only_bit(&measurement.observation().data_only, position),
    }
}

impl NativePhloRegionDemands<'_> {
    /// Added by G3 (DR-135, S7): whether the filter left `region` out of the
    /// demand.
    pub(super) fn excludes(&self, region: &CostRegion) -> bool {
        <[u8; 32]>::try_from(region.instance_id.as_slice())
            .is_ok_and(|identity| self.excluded.contains(&identity))
    }

    // Changed by G3 (DR-135, S7): the occurrences skip the regions that the
    // filter left out.
    // pub fn occurrences(&self) -> impl Iterator<Item = NativePhloRegionDemand<'_>> {
    //     self.measurements.occurrences().flat_map(|measurement| {
    //         measurement
    //             .observation()
    //             .authority
    //             .regions
    //             .iter()
    //             .map(move |region| NativePhloRegionDemand {
    //                 measurement,
    //                 region,
    //             })
    //     })
    // }
    // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 7): the
    // occurrences also skip the pairs that `pays` leaves out. It was:
    // pub fn occurrences(&self) -> impl Iterator<Item = NativePhloRegionDemand<'_>> {
    //     self.measurements
    //         .occurrences()
    //         .flat_map(move |measurement| {
    //             measurement
    //                 .observation()
    //                 .authority
    //                 .regions
    //                 .iter()
    //                 .filter(move |region| !self.excludes(region))
    //                 .map(move |region| NativePhloRegionDemand {
    //                     measurement,
    //                     region,
    //                 })
    //         })
    // }
    pub fn occurrences(&self) -> impl Iterator<Item = NativePhloRegionDemand<'_>> {
        self.measurements
            .occurrences()
            .flat_map(move |measurement| {
                measurement
                    .observation()
                    .authority
                    .regions
                    .iter()
                    .enumerate()
                    .filter(move |(position, region)| {
                        !self.excludes(region) && pays(measurement, *position)
                    })
                    .map(move |(_, region)| NativePhloRegionDemand {
                        measurement,
                        region,
                    })
            })
    }

    /// Added by G3 (DR-135): the occurrences of `occurrences`, each with the
    /// position of its region in the authority of its observation. The owner
    /// shares of a charge (R4) sum the usage of each region position.
    // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 7): the
    // indexed occurrences skip the pairs that `pays` leaves out, as `occurrences` does. It was:
    // pub fn indexed_occurrences(&self) -> impl Iterator<Item = (usize, NativePhloRegionDemand<'_>)> {
    //     self.measurements.occurrences().flat_map(|measurement| {
    //         measurement
    //             .observation()
    //             .authority
    //             .regions
    //             .iter()
    //             .enumerate()
    //             .map(move |(index, region)| {
    //                 (index, NativePhloRegionDemand {
    //                     measurement,
    //                     region,
    //                 })
    //             })
    //     })
    // }
    pub fn indexed_occurrences(&self) -> impl Iterator<Item = (usize, NativePhloRegionDemand<'_>)> {
        self.measurements.occurrences().flat_map(|measurement| {
            measurement
                .observation()
                .authority
                .regions
                .iter()
                .enumerate()
                .filter(move |(index, _)| pays(measurement, *index))
                .map(move |(index, region)| {
                    (index, NativePhloRegionDemand {
                        measurement,
                        region,
                    })
                })
        })
    }
}

#[cfg(test)]
mod tests;
