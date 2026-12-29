pub mod boat;
pub mod minecart;
#[allow(clippy::module_inception)]
pub mod vehicle;

pub(crate) const DEFAULT_GRAVITY: f64 = 0.04;

/// Whether this is a boat, a raft or a minecart.
#[must_use]
pub fn is_vehicle(entity_type: &pumpkin_data::entity::EntityType) -> bool {
    minecart::is_minecart(entity_type)
        || entity_type.resource_name.ends_with("_boat")
        || entity_type.resource_name.ends_with("_raft")
}
