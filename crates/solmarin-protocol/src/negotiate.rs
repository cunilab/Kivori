//! Version + capability negotiation (data-model §3, FR-003). Pure functions over `solmarin-model`
//! value types.

use solmarin_model::Capabilities;

/// Negotiates the session's effective minor version and capability set from both peers.
///
/// The negotiated minor is the lower of the two minors; the negotiated capabilities are the
/// intersection (features both peers advertise), limited by the negotiated minor where required.
#[must_use]
pub fn negotiate(
    desktop_minor: u16,
    device_minor: u16,
    desktop_caps: Capabilities,
    device_caps: Capabilities,
) -> (u16, Capabilities) {
    let minor = if desktop_minor < device_minor {
        desktop_minor
    } else {
        device_minor
    };
    let common = desktop_caps.intersection(device_caps);
    let common = if minor < 7 {
        Capabilities::from_bits(common.bits() & !Capabilities::BOBBER_DISPLAYS_V1.bits())
    } else {
        common
    };
    #[cfg(feature = "usage-display")]
    let common = if minor < 8 {
        Capabilities::from_bits(common.bits() & !Capabilities::USAGE_SCREEN_V1.bits())
    } else {
        common
    };
    #[cfg(feature = "usage-display")]
    let common = if minor < 9 || !common.contains(Capabilities::BOBBER_DISPLAYS_V1) {
        Capabilities::from_bits(common.bits() & !Capabilities::USAGE_MEDIA_V1.bits())
    } else {
        common
    };
    #[cfg(feature = "usage-display")]
    let common = if minor < 10 || !common.contains(Capabilities::BOBBER_LINK_V1) {
        Capabilities::from_bits(common.bits() & !Capabilities::USAGE_TOKENS_V1.bits())
    } else {
        common
    };
    #[cfg(feature = "usage-display")]
    let common = if minor < 11 || !common.contains(Capabilities::USAGE_TOKENS_V1) {
        Capabilities::from_bits(common.bits() & !Capabilities::USAGE_LIMIT_STATUS_V1.bits())
    } else {
        common
    };
    #[cfg(feature = "usage-display")]
    let common = if minor < 12 || !common.contains(Capabilities::USAGE_SCREEN_V1) {
        Capabilities::from_bits(common.bits() & !Capabilities::USAGE_STEP_V1.bits())
    } else {
        common
    };
    (minor, common)
}
